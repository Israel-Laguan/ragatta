//! Sessions (F-021): a session is a scene manifest (`<name>.json`) in a sessions directory. It is not a new kind of state:
//! `AppState` stays the only truth, and opening a session is one `Diff::LoadScene` through the bus (done by the callers).

pub mod watch;

use ragatta_core::{LoadError, SceneDoc, load_scene_file};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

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

    /// The session and the file's mtime, stat-ed *before* it is read: a write that lands after the stat has a newer mtime
    /// than the one returned, so it is seen as an outside change rather than silently adopted.
    pub fn load_stamped(&self, name: &str) -> Result<(SceneDoc, Option<std::time::SystemTime>), SessionError> {
        let stamp = std::fs::metadata(self.path(name)?).and_then(|m| m.modified()).ok();
        Ok((self.load(name)?, stamp))
    }

    pub fn load(&self, name: &str) -> Result<SceneDoc, SessionError> {
        let path = self.path(name)?;
        if !path.is_file() {
            return Err(SessionError::NotFound(name.into()));
        }
        Ok(load_scene_file(&path)?)
    }

    /// Writes (or replaces) the session atomically, creating the directory on first use.
    /// Returns the mtime of the file written.
    pub fn save(&self, name: &str, scene: &SceneDoc) -> Result<std::time::SystemTime, SessionError> {
        let path = self.path(name)?;
        let io = |path: &Path, source| SessionError::Io { path: path.display().to_string(), source };
        std::fs::create_dir_all(&self.dir).map_err(|e| io(&self.dir, e))?;
        let json = serde_json::to_string_pretty(scene).expect("a SceneDoc always serializes");
        ragatta_sysmon::checkpoint::write_atomic_stamped(&path, (json + "\n").as_bytes()).map_err(|e| io(&path, e))
    }

    /// Content hash used for optimistic concurrency on explicit saves.
    pub fn revision(&self, name: &str) -> Result<Option<String>, SessionError> {
        let path = self.path(name)?;
        match std::fs::read(&path) {
            Ok(bytes) => Ok(Some(Self::hash_revision(&bytes))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(SessionError::Io { path: path.display().to_string(), source }),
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
        self.check_revision(name, expected)?;
        self.save(name, scene)
    }

    /// Like `save`, but never replaces an existing session, even when two callers race: the name is claimed with an
    /// exclusive create first (it exists, empty, until the atomic write replaces it a moment later).
    pub fn create(&self, name: &str, scene: &SceneDoc) -> Result<std::time::SystemTime, SessionError> {
        let path = self.path(name)?;
        let io = |path: &Path, source| SessionError::Io { path: path.display().to_string(), source };
        std::fs::create_dir_all(&self.dir).map_err(|e| io(&self.dir, e))?;
        match std::fs::File::create_new(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(SessionError::Exists(name.into())),
            Err(e) => return Err(io(&path, e)),
        }
        self.save(name, scene).inspect_err(|_| {
            let _ = std::fs::remove_file(&path); // never leave the empty claim behind
        })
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
        assert_eq!(std::fs::read_dir(s.dir()).unwrap().count(), 1, "only one.json");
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
