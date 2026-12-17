//! Session sync (F-022): debounced autosave, a ~2 Hz mtime poll for outside edits, and last-writer-wins with a conflict copy.
//!
//! Whether the session is dirty is decided by comparing the active scene with what the file held when we last read or wrote
//! it, not by counting Diffs. That makes echo suppression free (a scene we just reloaded equals the file, so it is never saved
//! back), and an edit that is undone before the debounce ends never touches the disk.
//!
//! Rules, per `tick`:
//! - dirty (scene differs from the file's last known content): save `DEBOUNCE` after the last change. If the file changed
//!   outside since we last synced, its content is first copied to `<name>.conflict-<unix ms>.json` (last writer wins).
//! - clean: if the file's mtime moved, a parsed outside version is handed to the caller as `Reload`. The caller applies it as
//!   one `LoadScene` Diff through the bus and then confirms with `reloaded`; until then the file still counts as
//!   not-yet-synced, so a rejected or unparseable outside version is never silently overwritten (a later save keeps it as a
//!   conflict copy).
//! - `flush` writes a pending change at once (switching session, detaching, exiting); `note_applied` follows the bus so that
//!   undoing the load that attached the session detaches it instead of autosaving the previous scene into it.
//!
//! The caller owns the bus: this module only does file I/O and decides. Limit: an outside write that lands within the file
//! system's mtime granularity of our own write is not seen (the atomic rename makes that unlikely, not impossible).

use crate::{SessionError, SessionStore};
use ragatta_core::SceneDoc;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Quiet time after the last change before autosave writes.
pub const DEBOUNCE: Duration = Duration::from_secs(1);
/// How often the file's mtime is checked (2 Hz).
pub const POLL: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
pub enum Synced {
    /// The scene was written; `conflict` is where the outside version it replaced was kept.
    Saved { path: PathBuf, conflict: Option<PathBuf> },
    /// The file changed outside: apply this as one `Diff::LoadScene` through the bus, then call `reloaded`.
    Reload { path: PathBuf, scene: Box<SceneDoc> },
    /// A save or reload failed (reported once per attempt, never retried in a tight loop).
    Failed(String),
}

#[derive(Debug)]
pub struct SessionSync {
    store: SessionStore,
    name: String,
    /// The file's content the last time we read or wrote it.
    synced: SceneDoc,
    /// Its mtime then. A file whose mtime differs is an outside version we have not adopted.
    mtime: Option<SystemTime>,
    /// The last mtime we looked at, so each outside version is examined once.
    polled: Option<SystemTime>,
    /// The scene at the last tick, to time the debounce.
    seen: SceneDoc,
    changed_at: Instant,
    next_poll: Instant,
    /// Applied Diffs since the session was attached that can be undone, and those that can be redone.
    steps: u32,
    redoable: u32,
}

fn mtime(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl SessionSync {
    /// Starts syncing `name`, whose file holds (or was just written with) `scene`.
    pub fn new(store: SessionStore, name: &str, scene: SceneDoc, now: Instant) -> Self {
        let m = store.path(name).ok().and_then(|p| mtime(&p));
        Self {
            store,
            name: name.to_owned(),
            seen: scene.clone(),
            synced: scene,
            mtime: m,
            polled: m,
            changed_at: now,
            next_poll: now + POLL,
            steps: 0,
            redoable: 0,
        }
    }

    /// Uses `mtime` (stat-ed before the scene was read, see `SessionStore::load_stamped`) as the file's baseline, so an
    /// outside write between that read and this call is seen as a change.
    pub fn stamped(mut self, mtime: Option<SystemTime>) -> Self {
        (self.mtime, self.polled) = (mtime, mtime);
        self
    }

    /// For a session started by saving the current scene under a new name: that scene's history is the previous session's,
    /// so undoing back to where it was loaded detaches this one too (and an undo of an edit never does).
    pub fn continuing(mut self, from: Option<&SessionSync>) -> Self {
        // Without a previous session the load boundary is unknown (a scene loaded by path); never detach on undo.
        (self.steps, self.redoable) = from.map_or((u32::MAX / 2, 0), |f| (f.steps, f.redoable));
        self
    }

    /// The caller could not apply a `Reload` for a reason that may pass (the resource policy blocked it): look at the same
    /// outside version again at the next poll.
    pub fn retry_reload(&mut self) {
        self.polled = self.mtime;
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Feed every `Applied` op from the bus (`"undo"`, `"redo"` or anything else). Returns false once the Diff that loaded
    /// this session has been undone: the active scene is then an unrelated one and the caller must drop the sync.
    pub fn note_applied(&mut self, op: &str) -> bool {
        match op {
            "undo" if self.steps == 0 => return false,
            "undo" => (self.steps, self.redoable) = (self.steps - 1, self.redoable + 1),
            "redo" if self.redoable > 0 => (self.steps, self.redoable) = (self.steps + 1, self.redoable - 1),
            "redo" => {}
            _ => (self.steps, self.redoable) = (self.steps + 1, 0),
        }
        true
    }

    /// The caller applied a `Reload`: the file and the active scene agree again.
    pub fn reloaded(&mut self, scene: &SceneDoc) {
        (self.synced, self.seen, self.mtime) = (scene.clone(), scene.clone(), self.polled);
    }

    /// Writes `scene` now (explicit save or autosave), keeping the outside version if the file changed since we synced.
    pub fn save(&mut self, scene: &SceneDoc) -> Result<Synced, SessionError> {
        let path = self.store.path(&self.name)?;
        let current = mtime(&path);
        let conflict = if current.is_some() && current != self.mtime { Some(self.keep_conflict(&path)?) } else { None };
        // The mtime comes from the version we wrote, not from stat-ing the path a moment later.
        let written = self.store.save(&self.name, scene)?;
        (self.synced, self.mtime, self.polled) = (scene.clone(), Some(written), Some(written));
        Ok(Synced::Saved { path, conflict })
    }

    /// Writes a pending change now, before the session is switched, detached or the process exits.
    pub fn flush(&mut self, scene: Option<&SceneDoc>) -> Option<Synced> {
        let scene = scene.filter(|s| **s != self.synced)?;
        Some(self.save(scene).unwrap_or_else(|e| Synced::Failed(e.to_string())))
    }

    /// Copies the outside version to a conflict file whose name is claimed exclusively, so two writers never share one.
    fn keep_conflict(&self, path: &std::path::Path) -> Result<PathBuf, SessionError> {
        let io = |p: &std::path::Path, source| SessionError::Io { path: p.display().to_string(), source };
        let mut source = std::fs::File::open(path).map_err(|e| io(path, e))?;
        let mut ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        loop {
            let to = self.store.dir().join(format!("{}.conflict-{ms}.json", self.name));
            match std::fs::File::create_new(&to) {
                Ok(mut copy) => return std::io::copy(&mut source, &mut copy).map(|_| to.clone()).map_err(|e| io(&to, e)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => ms += 1,
                Err(e) => return Err(io(&to, e)),
            }
        }
    }

    /// Call often (the caller's frame or a ~250 ms timer); `scene` is the active scene. Does the I/O and says what happened.
    pub fn tick(&mut self, now: Instant, scene: Option<&SceneDoc>) -> Option<Synced> {
        let scene = scene?;
        if *scene != self.seen {
            self.seen = scene.clone();
            self.changed_at = now;
        }
        if *scene != self.synced {
            if now.duration_since(self.changed_at) < DEBOUNCE {
                return None;
            }
            // A failed save waits another debounce before the next try.
            self.changed_at = now;
            return Some(self.save(scene).unwrap_or_else(|e| Synced::Failed(e.to_string())));
        }
        if now < self.next_poll {
            return None;
        }
        self.next_poll = now + POLL;
        let path = self.store.path(&self.name).ok()?;
        let current = mtime(&path);
        if current == self.polled {
            return None;
        }
        self.polled = current; // each outside version is examined once
        match self.store.load(&self.name) {
            Ok(doc) if doc == *scene => {
                self.mtime = current; // same content: nothing to apply, nothing to keep
                None
            }
            Ok(doc) => Some(Synced::Reload { path, scene: Box::new(doc) }),
            Err(e) => Some(Synced::Failed(e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(id: &str, w: u32) -> SceneDoc {
        serde_json::from_value(serde_json::json!({ "schemaVersion": 1, "id": id, "name": id, "renderWidth": w })).unwrap()
    }

    struct Fx {
        store: SessionStore,
        t0: Instant,
        _d: tempfile::TempDir,
    }

    /// A session `a` holding scene("S", 100) on disk and synced.
    fn fx() -> (Fx, SessionSync) {
        let d = tempfile::tempdir().unwrap();
        let store = SessionStore::new(d.path());
        store.save("a", &scene("S", 100)).unwrap();
        // Backdated, so a later write always has a different mtime (file timestamps are coarse, a few ms).
        let file = std::fs::File::options().write(true).open(store.path("a").unwrap()).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(100)).unwrap();
        let t0 = Instant::now();
        let sync = SessionSync::new(store.clone(), "a", scene("S", 100), t0);
        (Fx { store, t0, _d: d }, sync)
    }

    /// Another process rewrites the file; the mtime is pushed forward so the test never depends on timestamp granularity.
    fn outside_write(f: &Fx, text: &str, secs_ahead: u64) {
        let path = f.store.path("a").unwrap();
        std::fs::write(&path, text).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() + Duration::from_secs(secs_ahead)).unwrap();
    }

    fn secs(f: &Fx, s: f64) -> Instant {
        f.t0 + Duration::from_secs_f64(s)
    }

    fn saved(r: Option<Synced>) -> Option<PathBuf> {
        match r {
            Some(Synced::Saved { conflict, .. }) => conflict,
            other => panic!("expected a save, got {other:?}"),
        }
    }

    #[test]
    fn autosave_waits_out_the_debounce_and_never_reloads_its_own_write() {
        let (f, mut s) = fx();
        let edited = scene("S", 200);
        assert_eq!(s.tick(secs(&f, 0.1), Some(&edited)), None);
        assert_eq!(s.tick(secs(&f, 1.0), Some(&edited)), None, "0.9 s after the change");
        assert_eq!(saved(s.tick(secs(&f, 1.2), Some(&edited))), None);
        assert_eq!(f.store.load("a").unwrap().render_width, 200);
        // Edited again before any poll ran: the second save must not mistake our first write for an outside edit.
        let again = scene("S", 300);
        assert_eq!(s.tick(secs(&f, 1.3), Some(&again)), None);
        assert_eq!(saved(s.tick(secs(&f, 2.4), Some(&again))), None, "no conflict copy of our own write");
        for t in [2.9, 3.5, 5.0] {
            assert_eq!(s.tick(secs(&f, t), Some(&again)), None, "our own write is not an outside change (t={t})");
        }
        assert_eq!(std::fs::read_dir(f.store.dir()).unwrap().count(), 1);
    }

    #[test]
    fn a_new_edit_restarts_the_debounce_and_an_undone_edit_never_writes() {
        let (f, mut s) = fx();
        assert_eq!(s.tick(secs(&f, 0.0), Some(&scene("S", 200))), None);
        assert_eq!(s.tick(secs(&f, 0.8), Some(&scene("S", 300))), None);
        assert_eq!(s.tick(secs(&f, 1.5), Some(&scene("S", 300))), None, "0.7 s since the last change");
        assert_eq!(s.tick(secs(&f, 1.9), Some(&scene("S", 100))), None, "undone: matches the file again");
        assert_eq!(s.tick(secs(&f, 5.0), Some(&scene("S", 100))), None);
        assert_eq!(f.store.load("a").unwrap().render_width, 100);
    }

    #[test]
    fn an_outside_edit_reloads_once_and_is_not_saved_back() {
        let (f, mut s) = fx();
        let current = scene("S", 100);
        assert_eq!(s.tick(secs(&f, 0.6), Some(&current)), None, "nothing changed");
        outside_write(&f, &serde_json::to_string(&scene("S", 777)).unwrap(), 10);
        let Some(Synced::Reload { scene: outside, .. }) = s.tick(secs(&f, 1.2), Some(&current)) else { panic!("expected a reload") };
        assert_eq!(outside.render_width, 777);
        s.reloaded(&outside);
        // The caller applied it as LoadScene: the active scene now equals the file, so there is no echo save and no second reload.
        for t in [1.3, 2.0, 3.0, 6.0] {
            assert_eq!(s.tick(secs(&f, t), Some(&outside)), None, "t={t}");
        }
        assert_eq!(f.store.load("a").unwrap().render_width, 777);
        assert_eq!(std::fs::read_dir(f.store.dir()).unwrap().count(), 1, "no conflict copy for a clean reload");
    }

    #[test]
    fn saving_over_an_outside_edit_keeps_it_as_a_conflict_copy() {
        let (f, mut s) = fx();
        let edited = scene("S", 200);
        assert_eq!(s.tick(secs(&f, 0.1), Some(&edited)), None);
        outside_write(&f, &serde_json::to_string(&scene("S", 777)).unwrap(), 10);
        let conflict = saved(s.tick(secs(&f, 1.5), Some(&edited))).expect("the outside version is kept");
        assert!(conflict.file_name().unwrap().to_string_lossy().starts_with("a.conflict-"));
        assert_eq!(load_file(&conflict).render_width, 777);
        assert_eq!(f.store.load("a").unwrap().render_width, 200, "last writer wins");
        assert_eq!(f.store.list().unwrap(), ["a"], "conflict copies are not sessions");
    }

    fn load_file(p: &std::path::Path) -> SceneDoc {
        ragatta_core::load_scene_file(p).unwrap()
    }

    #[test]
    fn a_half_written_outside_file_is_reported_once_and_kept_when_a_later_save_replaces_it() {
        let (f, mut s) = fx();
        let current = scene("S", 100);
        outside_write(&f, "{", 10);
        assert!(matches!(s.tick(secs(&f, 0.6), Some(&current)), Some(Synced::Failed(_))));
        assert_eq!(s.tick(secs(&f, 1.2), Some(&current)), None, "not reported again");
        assert_eq!(std::fs::read_to_string(f.store.path("a").unwrap()).unwrap(), "{", "a clean session never rewrites it");
        // The next local edit does replace the file, but the unparseable version is not lost.
        let edited = scene("S", 200);
        assert_eq!(s.tick(secs(&f, 2.0), Some(&edited)), None);
        let conflict = saved(s.tick(secs(&f, 3.2), Some(&edited))).expect("the unparseable version is kept");
        assert_eq!(std::fs::read_to_string(conflict).unwrap(), "{");
        outside_write(&f, &serde_json::to_string(&scene("S", 555)).unwrap(), 20);
        assert!(matches!(s.tick(secs(&f, 4.0), Some(&edited)), Some(Synced::Reload { .. })), "the next valid write is picked up");
    }

    #[test]
    fn a_reload_the_caller_could_not_apply_is_not_treated_as_synced() {
        let (f, mut s) = fx();
        let current = scene("S", 100);
        outside_write(&f, &serde_json::to_string(&scene("S", 777)).unwrap(), 10);
        assert!(matches!(s.tick(secs(&f, 0.6), Some(&current)), Some(Synced::Reload { .. })));
        // The bus rejected the LoadScene, so `reloaded` is never called and the active scene is unchanged: not dirty.
        assert_eq!(s.tick(secs(&f, 3.0), Some(&current)), None, "no save over the outside edit");
        assert_eq!(f.store.load("a").unwrap().render_width, 777);
        let edited = scene("S", 200);
        assert_eq!(s.tick(secs(&f, 4.0), Some(&edited)), None);
        let conflict = saved(s.tick(secs(&f, 5.2), Some(&edited))).expect("the rejected outside version is kept");
        assert_eq!(load_file(&conflict).render_width, 777);
    }

    #[test]
    fn conflict_copies_never_overwrite_an_earlier_one() {
        let (f, s) = fx();
        let path = f.store.path("a").unwrap();
        std::fs::write(&path, "one").unwrap();
        let first = s.keep_conflict(&path).unwrap();
        std::fs::write(&path, "two").unwrap();
        // The same millisecond is common in a fast loop: the second copy must pick another name.
        let second = s.keep_conflict(&path).unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read_to_string(first).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(second).unwrap(), "two");
    }

    #[test]
    fn an_outside_write_after_the_baseline_stat_is_seen_not_adopted() {
        let (f, _s) = fx();
        let (scene_on_disk, stamp) = f.store.load_stamped("a").unwrap();
        outside_write(&f, &serde_json::to_string(&scene("S", 999)).unwrap(), 10); // lands after the stat, before attaching
        let mut s = SessionSync::new(f.store.clone(), "a", scene_on_disk.clone(), f.t0).stamped(stamp);
        assert!(matches!(s.tick(secs(&f, 0.6), Some(&scene_on_disk)), Some(Synced::Reload { .. })));
    }

    #[test]
    fn saving_under_a_new_name_keeps_the_undo_boundary_of_the_previous_session() {
        let (f, mut old) = fx();
        old.note_applied("loadScene");
        old.note_applied("upsertLight"); // one edit on top of the loading step
        let mut new = SessionSync::new(f.store.clone(), "b", scene("S", 100), f.t0).continuing(Some(&old));
        assert!(new.note_applied("undo"), "undoing the edit is not an opening load");
        assert!(new.note_applied("undo"), "undoing the load step the previous session counted");
        assert!(!new.note_applied("undo"), "past the load: unrelated scene");
        let mut unknown = SessionSync::new(f.store.clone(), "c", scene("S", 100), f.t0).continuing(None);
        assert!(unknown.note_applied("undo"), "no known boundary: never detaches on undo");
    }

    #[test]
    fn a_reload_retried_after_a_transient_block_is_offered_again() {
        let (f, mut s) = fx();
        let current = scene("S", 100);
        outside_write(&f, &serde_json::to_string(&scene("S", 777)).unwrap(), 10);
        assert!(matches!(s.tick(secs(&f, 0.6), Some(&current)), Some(Synced::Reload { .. })));
        assert_eq!(s.tick(secs(&f, 1.2), Some(&current)), None, "a permanent rejection is not retried");
        s.retry_reload(); // the policy blocked it for now
        assert!(matches!(s.tick(secs(&f, 1.8), Some(&current)), Some(Synced::Reload { .. })));
    }

    #[test]
    fn flush_writes_a_pending_change_at_once_and_only_then() {
        let (f, mut s) = fx();
        assert_eq!(s.flush(Some(&scene("S", 100))), None, "clean: nothing to write");
        assert_eq!(s.flush(None), None);
        assert_eq!(s.tick(secs(&f, 0.1), Some(&scene("S", 200))), None, "inside the debounce");
        assert!(matches!(s.flush(Some(&scene("S", 200))), Some(Synced::Saved { conflict: None, .. })));
        assert_eq!(f.store.load("a").unwrap().render_width, 200);
    }

    #[test]
    fn undoing_the_load_that_attached_the_session_detaches_it() {
        let (_f, mut s) = fx();
        assert!(s.note_applied("upsertLight"));
        assert!(s.note_applied("undo"), "undoes our own edit");
        assert!(s.note_applied("redo"));
        assert!(s.note_applied("undo"));
        assert!(!s.note_applied("undo"), "one step too far: that undoes the load");
        assert!(s.note_applied("upsertLight") && s.note_applied("redo"), "a new edit clears redo, a stray redo is a no-op");
    }

    #[test]
    fn an_outside_write_with_the_same_content_does_not_reload() {
        let (f, mut s) = fx();
        outside_write(&f, &serde_json::to_string(&scene("S", 100)).unwrap(), 10);
        assert_eq!(s.tick(secs(&f, 0.6), Some(&scene("S", 100))), None);
    }

    #[test]
    fn without_an_active_scene_nothing_happens() {
        let (f, mut s) = fx();
        outside_write(&f, "{}", 10);
        assert_eq!(s.tick(secs(&f, 2.0), None), None);
    }

    #[test]
    fn a_failing_save_waits_a_debounce_before_retrying() {
        let (f, mut s) = fx();
        let edited = scene("S", 200);
        std::fs::remove_dir_all(f.store.dir()).unwrap();
        std::fs::write(f.store.dir(), "a file where the directory was").unwrap();
        assert_eq!(s.tick(secs(&f, 0.0), Some(&edited)), None);
        assert!(matches!(s.tick(secs(&f, 1.1), Some(&edited)), Some(Synced::Failed(_))));
        assert_eq!(s.tick(secs(&f, 1.6), Some(&edited)), None, "not a failure per tick");
        assert!(matches!(s.tick(secs(&f, 2.2), Some(&edited)), Some(Synced::Failed(_))));
    }
}
