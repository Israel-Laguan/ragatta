//! Sessions (F-021): a session is a scene manifest (`<name>.json`) in a sessions directory. It is not a new kind of state:
//! `AppState` stays the only truth, and opening a session is one `Diff::LoadScene` through the bus (done by the callers).

pub mod watch;

use fs2::FileExt;
use ragatta_core::{LoadError, SceneDoc};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Where sessions live unless `--sessions-dir` says otherwise.
pub const DEFAULT_DIR: &str = ".ragatta/sessions";
const MAX_NAME: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("invalid session name `{0}`: use 1-64 characters from A-Z a-z 0-9 _ -")]
    InvalidName(String),
    #[error("no session named `{0}`")]
    NotFound(String),
    #[error("a session named `{0}` already exists")]
    Exists(String),
    #[error("stale revision for session `{name}`: expected {expected}, found {actual}", actual = .actual.as_deref().unwrap_or("missing"))]
    RevisionConflict { name: String, expected: String, actual: Option<String> },
    #[error("{0}")]
    Load(#[from] LoadError),
    #[error("{path}: {source}")]
    Io { path: String, source: std::io::Error },
}

#[derive(Debug, Clone)]
pub struct SessionStore {
    dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct SessionSnapshot {
    pub scene: SceneDoc,
    pub stamp: Option<SystemTime>,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionWrite {
    pub stamp: SystemTime,
    pub revision: String,
}

impl SessionStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file of a session. The name is the only part of the path a client chooses, so it is validated here, once.
    pub fn path(&self, name: &str) -> Result<PathBuf, SessionError> {
        let ok = (1..=MAX_NAME).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !ok {
            return Err(SessionError::InvalidName(name.into()));
        }
        Ok(self.dir.join(format!("{name}.json")))
    }

    /// Session names, sorted. A missing directory is an empty list; dot-files (atomic-write temps), conflict copies and
    /// directories never count, and an unreadable entry is an error, not a silently shorter list.
    pub fn list(&self) -> Result<Vec<String>, SessionError> {
        let dir_err = |source| SessionError::Io { path: self.dir.display().to_string(), source };
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(dir_err(e)),
        };
        let mut names = vec![];
        for entry in entries {
            let entry = entry.map_err(dir_err)?;
            let name = entry.file_name().into_string().ok().and_then(|n| n.strip_suffix(".json").map(str::to_owned));
            let Some(name) = name.filter(|n| self.path(n).is_ok()) else { continue };
            match std::fs::metadata(entry.path()) {
                Ok(m) if m.is_file() => names.push(name),
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {} // removed while listing (or a dangling link)
                Err(e) => return Err(SessionError::Io { path: entry.path().display().to_string(), source: e }),
            }
        }
        names.sort();
        Ok(names)
    }

    /// Loads the scene and revision from one byte snapshot. The mtime is sampled before the read so an outside write
    /// after the stat is still seen as a later watcher change.
    pub fn load_snapshot(&self, name: &str) -> Result<SessionSnapshot, SessionError> {
        let path = self.path(name)?;
        let _lock = self.lock(name, false)?;
        let metadata = match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => metadata,
            Ok(_) => return Err(SessionError::NotFound(name.into())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(SessionError::NotFound(name.into())),
            Err(source) => return Err(Self::io(&path, source)),
        };
        let stamp = metadata.modified().ok();
        let bytes = fs::read(&path).map_err(|source| Self::io(&path, source))?;
        let scene = serde_json::from_slice(&bytes).map_err(|source| SessionError::Load(LoadError::Json { path: path.display().to_string(), source }))?;
        Ok(SessionSnapshot { scene, stamp, revision: Self::hash_revision(&bytes) })
    }

    pub fn load_stamped(&self, name: &str) -> Result<(SceneDoc, Option<std::time::SystemTime>), SessionError> {
        let snapshot = self.load_snapshot(name)?;
        Ok((snapshot.scene, snapshot.stamp))
    }

    pub fn load(&self, name: &str) -> Result<SceneDoc, SessionError> {
        Ok(self.load_snapshot(name)?.scene)
    }

    /// Writes (or replaces) the session atomically, creating the directory on first use.
    /// Returns the mtime of the file written.
    pub fn save(&self, name: &str, scene: &SceneDoc) -> Result<std::time::SystemTime, SessionError> {
        self.save_with_revision_snapshot(name, scene, None).map(|written| written.stamp)
    }

    /// Content hash used for optimistic concurrency on explicit saves.
    pub fn revision(&self, name: &str) -> Result<Option<String>, SessionError> {
        let path = self.path(name)?;
        let _lock = self.lock(name, false)?;
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(Self::hash_revision(&bytes))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(Self::io(&path, source)),
        }
    }

    pub fn check_revision(&self, name: &str, expected: Option<&str>) -> Result<(), SessionError> {
        if let Some(expected) = expected {
            let actual = self.revision(name)?;
            if actual.as_deref() != Some(expected) {
                return Err(SessionError::RevisionConflict { name: name.into(), expected: expected.into(), actual });
            }
        }
        Ok(())
    }

    /// Atomically replaces a session only if its current content still has the supplied revision.
    pub fn save_with_revision(&self, name: &str, scene: &SceneDoc, expected: Option<&str>) -> Result<std::time::SystemTime, SessionError> {
        self.save_with_revision_snapshot(name, scene, expected).map(|written| written.stamp)
    }

    /// Compares the expected revision and atomically writes the replacement under one cross-process lock.
    pub fn save_with_revision_snapshot(&self, name: &str, scene: &SceneDoc, expected: Option<&str>) -> Result<SessionWrite, SessionError> {
        let path = self.path(name)?;
        let _lock = self.lock(name, true)?;
        let actual = self.current_revision(&path)?;
        if let Some(expected) = expected
            && actual.as_deref() != Some(expected)
        {
            return Err(SessionError::RevisionConflict { name: name.into(), expected: expected.into(), actual });
        }
        self.write_scene(&path, scene)
    }

    /// Like `save`, but never replaces an existing session, even when two callers race: the name is claimed with an
    /// exclusive create first (it exists, empty, until the atomic write replaces it a moment later).
    pub fn create(&self, name: &str, scene: &SceneDoc) -> Result<std::time::SystemTime, SessionError> {
        self.create_snapshot(name, scene).map(|written| written.stamp)
    }

    /// Creates a session and returns the revision of the exact bytes written.
    pub fn create_snapshot(&self, name: &str, scene: &SceneDoc) -> Result<SessionWrite, SessionError> {
        let path = self.path(name)?;
        let _lock = self.lock(name, true)?;
        match File::create_new(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(SessionError::Exists(name.into())),
            Err(source) => return Err(Self::io(&path, source)),
        }
        self.write_scene(&path, scene).inspect_err(|_| {
            let _ = fs::remove_file(&path); // never leave the empty claim behind
        })
    }

    fn write_scene(&self, path: &Path, scene: &SceneDoc) -> Result<SessionWrite, SessionError> {
        let json = serde_json::to_string_pretty(scene).expect("a SceneDoc always serializes");
        let bytes = (json + "\n").into_bytes();
        let stamp = ragatta_sysmon::checkpoint::write_atomic_stamped(path, &bytes).map_err(|source| Self::io(path, source))?;
        Ok(SessionWrite { stamp, revision: Self::hash_revision(&bytes) })
    }

    fn current_revision(&self, path: &Path) -> Result<Option<String>, SessionError> {
        match fs::read(path) {
            Ok(bytes) => Ok(Some(Self::hash_revision(&bytes))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(Self::io(path, source)),
        }
    }

    fn lock(&self, name: &str, exclusive: bool) -> Result<File, SessionError> {
        fs::create_dir_all(&self.dir).map_err(|source| Self::io(&self.dir, source))?;
        let path = self.dir.join(format!(".{name}.lock"));
        let file = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&path).map_err(|source| Self::io(&path, source))?;
        let result = if exclusive { FileExt::lock_exclusive(&file) } else { FileExt::lock_shared(&file) };
        result.map_err(|source| Self::io(&path, source))?;
        Ok(file)
    }

    fn io(path: &Path, source: std::io::Error) -> SessionError {
        SessionError::Io { path: path.display().to_string(), source }
    }

    fn hash_revision(bytes: &[u8]) -> String {
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn duplicate(&self, from: &str, to: &str) -> Result<(), SessionError> {
        let scene = self.load(from)?;
        self.create(to, &scene).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(id: &str) -> SceneDoc {
        serde_json::from_value(serde_json::json!({ "schemaVersion": 1, "id": id, "name": id })).unwrap()
    }

    fn store() -> (SessionStore, tempfile::TempDir) {
        let d = tempfile::tempdir().unwrap();
        (SessionStore::new(d.path().join("sessions")), d)
    }

    #[test]
    fn names_that_could_leave_the_directory_are_refused() {
        let (s, _d) = store();
        for bad in ["", "..", "a/b", "a\\b", ".hidden", "a.json", "a b", &"x".repeat(65)] {
            assert!(matches!(s.save(bad, &scene("S")), Err(SessionError::InvalidName(_))), "{bad:?}");
            assert!(matches!(s.load(bad), Err(SessionError::InvalidName(_))), "{bad:?}");
        }
        assert!(s.save("Class_1-a", &scene("S")).is_ok());
    }

    #[test]
    fn save_then_load_round_trips_and_leaves_no_temp_file() {
        let (s, _d) = store();
        s.save("one", &scene("S1")).unwrap();
        s.save("one", &scene("S2")).unwrap(); // save replaces
        assert_eq!(s.load("one").unwrap(), scene("S2"), "every field survives, not just the id");
        assert_eq!(std::fs::read_dir(s.dir()).unwrap().filter_map(Result::ok).filter(|e| e.path().extension().is_some_and(|ext| ext == "json")).count(), 1);
    }

    /// Sessions written before cut-anchor clip samples (F-029) reopen unchanged and save back the same bytes.
    #[test]
    fn sessions_without_anchor_samples_round_trip_byte_for_byte() {
        let (s, _d) = store();
        let old: SceneDoc = serde_json::from_str(include_str!("../../../docs/schemas/scene-manifest.example.json")).unwrap();
        assert!(old.cuts.iter().any(|c| !c.start.placements.is_empty()), "the fixture has anchor overrides");
        s.save("old", &old).unwrap();
        let first = std::fs::read(s.path("old").unwrap()).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&first).unwrap();
        assert!(!saved["cuts"].to_string().contains("animTimeSec"), "no sample key is added to old cut anchors");
        s.save("old", &s.load("old").unwrap()).unwrap();
        assert_eq!(std::fs::read(s.path("old").unwrap()).unwrap(), first);
    }

    #[test]
    fn explicit_save_rejects_a_stale_revision_without_replacing_the_file() {
        let (s, _d) = store();
        s.save("one", &scene("S1")).unwrap();
        let old = s.revision("one").unwrap().unwrap();
        s.save("one", &scene("S2")).unwrap();
        let current = s.revision("one").unwrap().unwrap();
        assert_ne!(old, current);
        assert!(matches!(s.save_with_revision("one", &scene("S3"), Some(&old)), Err(SessionError::RevisionConflict { .. })));
        assert_eq!(s.load("one").unwrap(), scene("S2"));
        assert!(s.save_with_revision("one", &scene("S3"), Some(&current)).is_ok());
    }

    #[test]
    fn concurrent_revision_saves_across_store_instances_have_one_winner() {
        let (store, _d) = store();
        store.save("one", &scene("S0")).unwrap();
        let revision = store.revision("one").unwrap().unwrap();
        let other = SessionStore::new(store.dir().to_owned());
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(3));
        let results = std::thread::scope(|threads| {
            let a = threads.spawn({
                let barrier = barrier.clone();
                let store = store.clone();
                let revision = revision.clone();
                move || {
                    barrier.wait();
                    store.save_with_revision_snapshot("one", &scene("A"), Some(&revision))
                }
            });
            let b = threads.spawn({
                let barrier = barrier.clone();
                move || {
                    barrier.wait();
                    other.save_with_revision_snapshot("one", &scene("B"), Some(&revision))
                }
            });
            barrier.wait();
            [a.join().unwrap(), b.join().unwrap()]
        });
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert_eq!(results.iter().filter(|result| matches!(result, Err(SessionError::RevisionConflict { .. }))).count(), 1);
    }

    #[test]
    fn snapshot_and_write_revisions_match_the_exact_bytes() {
        let (store, _d) = store();
        let created = store.create_snapshot("one", &scene("S1")).unwrap();
        let bytes = fs::read(store.path("one").unwrap()).unwrap();
        assert_eq!(created.revision, SessionStore::hash_revision(&bytes));
        let snapshot = store.load_snapshot("one").unwrap();
        assert_eq!(snapshot.scene, scene("S1"));
        assert_eq!(snapshot.revision, SessionStore::hash_revision(&bytes));
        let written = store.save_with_revision_snapshot("one", &scene("S2"), Some(&snapshot.revision)).unwrap();
        assert_eq!(written.revision, SessionStore::hash_revision(&fs::read(store.path("one").unwrap()).unwrap()));
    }

    #[test]
    fn list_is_sorted_and_skips_dotfiles_and_other_files() {
        let (s, _d) = store();
        assert!(s.list().unwrap().is_empty(), "a missing directory is an empty list");
        s.save("b", &scene("B")).unwrap();
        s.save("a", &scene("A")).unwrap();
        for f in [".c.json.tmp-1", "notes.txt", "d.conflict-1.json"] {
            std::fs::write(s.dir().join(f), "x").unwrap();
        }
        assert_eq!(s.list().unwrap(), ["a", "b"]);
        std::fs::create_dir(s.dir().join("dir.json")).unwrap();
        assert_eq!(s.list().unwrap(), ["a", "b"], "a directory named x.json is not a session");
    }

    #[test]
    fn racing_creators_get_exactly_one_winner() {
        let (s, _d) = store();
        let wins = std::thread::scope(|t| {
            let all: Vec<_> = (0..8)
                .map(|i| {
                    t.spawn({
                        let s = &s;
                        move || s.create("race", &scene(&format!("S{i}"))).is_ok()
                    })
                })
                .collect();
            all.into_iter().map(|h| h.join().unwrap()).filter(|ok| *ok).count()
        });
        assert_eq!(wins, 1);
        assert!(s.load("race").is_ok(), "the winner's file is complete");
    }

    #[test]
    fn load_reports_missing_and_malformed_sessions() {
        let (s, _d) = store();
        assert!(matches!(s.load("nope"), Err(SessionError::NotFound(_))));
        std::fs::create_dir_all(s.dir()).unwrap();
        std::fs::write(s.dir().join("bad.json"), "{").unwrap();
        assert!(matches!(s.load("bad"), Err(SessionError::Load(_))));
    }

    #[test]
    fn create_and_duplicate_never_replace() {
        let (s, _d) = store();
        s.create("a", &scene("A")).unwrap();
        assert!(matches!(s.create("a", &scene("X")), Err(SessionError::Exists(_))));
        s.duplicate("a", "b").unwrap();
        assert_eq!(s.load("b").unwrap().id, "A");
        assert!(matches!(s.duplicate("a", "b"), Err(SessionError::Exists(_))));
        assert!(matches!(s.duplicate("zzz", "c"), Err(SessionError::NotFound(_))));
        assert_eq!(s.load("a").unwrap().id, "A", "the original is untouched");
    }
}
