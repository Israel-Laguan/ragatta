//! Sessions (F-021): named scene manifests in the sessions directory (`--sessions-dir`). Opening or creating one is a
//! `Diff::LoadScene` through the bus, so the resource policy, history and undo apply as for any other edit.
//! F-022: the current session is autosaved after applied Diffs and reloaded when another process changes its file
//! (`sync_tick`, driven by a timer in the binary); see `ragatta_session::watch` for the rules.

use super::{ApiError, ApiResult, Service};
use ragatta_core::{SceneDoc, UndoWatch};
use ragatta_session::SessionError;
use ragatta_session::watch::{SessionSync, Synced};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::time::Instant;

impl From<SessionError> for ApiError {
    fn from(e: SessionError) -> Self {
        let (status, kind) = match e {
            SessionError::InvalidName(_) | SessionError::Load(_) => (400, "badRequest"),
            SessionError::NotFound(_) => (404, "notFound"),
            SessionError::Exists(_) => (409, "exists"),
            SessionError::RevisionConflict { .. } => (409, "staleRevision"),
            SessionError::Io { .. } => (500, "io"),
        };
        Self::new(status, kind, e.to_string())
    }
}

/// The latest successful session load or reload sets the undo boundary.
pub(super) struct Attached {
    sync: SessionSync,
    load_watch: Option<UndoWatch>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SessionReq {
    /// 1-64 characters from A-Z a-z 0-9 _ -
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DuplicateSessionReq {
    /// The session to copy.
    pub name: String,
    /// The new session's name; it must not exist yet.
    pub to: String,
}

impl Service {
    /// `scene` is what the session's file holds, `stamp` its mtime from before it was read; call after the scene is loaded.
    fn attach(&self, name: &str, scene: SceneDoc, stamp: Option<std::time::SystemTime>) {
        let sync = SessionSync::new(self.sessions.clone(), name, scene, Instant::now()).stamped(stamp);
        *self.sync.lock().unwrap() = Some(Attached { sync, load_watch: self.bus.watch_undo() });
    }

    fn saved(&self, done: &Synced) {
        if let Synced::Saved { path, conflict } = done {
            self.bus.announce_saved(path.display().to_string(), conflict.as_ref().map(|c| c.display().to_string()));
        }
    }

    /// Skip all writes to the session once undo has crossed its load boundary.
    fn detach_if_undone(&self, attached: &mut Option<Attached>) {
        if attached.as_ref().and_then(|a| a.load_watch.as_ref()).is_some_and(UndoWatch::was_undone) {
            *attached = None;
            self.bus.log.push("info", "session detached", json!({ "reason": "its load was undone" }));
        }
    }

    /// Writes the current session's pending change now, so switching, detaching or exiting never drops the last second of
    /// edits. A failed write is an error and the session stays attached (still dirty), so the caller must stop and a later
    /// attempt can retry. The caller holds the transition lock.
    pub(super) fn flush_locked(&self) -> Result<(), ApiError> {
        let mut guard = self.sync.lock().unwrap();
        self.detach_if_undone(&mut guard);
        let Some(a) = guard.as_mut() else { return Ok(()) };
        match a.sync.flush(self.bus.state().active_scene()) {
            Some(Synced::Failed(error)) => Err(ApiError::new(500, "io", format!("could not save the current session first: {error}"))),
            Some(done) => {
                drop(guard);
                self.saved(&done);
                Ok(())
            }
            None => Ok(()),
        }
    }

    pub fn list_sessions(&self) -> ApiResult {
        let names = self.sessions.list()?;
        let revisions =
            names.iter().map(|name| self.sessions.revision(name).map(|rev| (name.clone(), rev))).collect::<Result<std::collections::BTreeMap<_, _>, _>>()?;
        let current = self.sync.lock().unwrap().as_ref().map(|a| a.sync.name().to_owned());
        Ok(json!({ "dir": self.sessions.dir(), "current": current, "sessions": names, "revisions": revisions }))
    }

    /// Loads the session as the active scene (one undoable `LoadScene`).
    pub fn open_session(&self, name: String) -> ApiResult {
        self.open_session_with_options(name, false)
    }

    pub fn open_session_with_options(&self, name: String, strict: bool) -> ApiResult {
        let _transition = self.transition.lock().unwrap();
        if strict {
            let preflight = match self.sessions.load_snapshot(&name) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    self.flush_locked()?;
                    return Err(error.into());
                }
            };
            let unresolved = self.unresolved_dependencies(&preflight.scene);
            if !unresolved.is_empty() {
                return Err(ApiError::new(409, "unresolvedDependencies", json!({"session": name, "unresolvedDependencies": unresolved})));
            }
        }
        self.flush_locked()?;
        let snapshot = self.sessions.load_snapshot(&name)?;
        let unresolved = self.unresolved_dependencies(&snapshot.scene);
        if strict && !unresolved.is_empty() {
            return Err(ApiError::new(409, "unresolvedDependencies", json!({"session": name, "unresolvedDependencies": unresolved})));
        }
        let loaded = self.load_scene_doc_locked(snapshot.scene)?;
        let active = self.bus.state().active_scene().cloned().ok_or_else(|| ApiError::new(500, "internal", "loaded session has no active scene"))?;
        self.attach(&name, active, snapshot.stamp);
        Ok(json!({
            "session": name,
            "sceneId": loaded["sceneId"],
            "missingAssets": loaded["missingAssets"],
            "unresolvedDependencies": unresolved,
            "selectedCutId": loaded["selectedCutId"],
            "revision": snapshot.revision
        }))
    }

    /// A blank scene (id and name = the session name), written to disk and made active.
    pub fn new_session(&self, name: String) -> ApiResult {
        let scene: SceneDoc = serde_json::from_value(json!({ "schemaVersion": 2, "id": name, "name": name })).expect("a minimal scene parses");
        let _transition = self.transition.lock().unwrap();
        self.flush_locked()?;
        let written = self.sessions.create_snapshot(&name, &scene)?;
        if let Err(e) = self.load_scene_doc_locked(scene.clone()) {
            // Retrying must not hit "already exists" for a session that never became active.
            let _ = std::fs::remove_file(self.sessions.path(&name)?);
            return Err(e);
        }
        self.attach(&name, scene, Some(written.stamp));
        Ok(json!({ "session": name, "sceneId": name, "revision": written.revision }))
    }

    /// Writes the active scene to the session, replacing it if it exists, and makes it the current session.
    pub fn save_session(&self, name: String) -> ApiResult {
        self.save_session_with_revision(name, None)
    }

    pub fn save_session_with_revision(&self, name: String, revision: Option<String>) -> ApiResult {
        let _transition = self.transition.lock().unwrap();
        self.detach_if_undone(&mut self.sync.lock().unwrap());
        if self.sync.lock().unwrap().as_ref().is_some_and(|a| a.sync.name() != name) {
            self.flush_locked()?; // the session being left keeps its pending edits
        }
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        let mut guard = self.sync.lock().unwrap();
        let (done, saved_revision) = match guard.as_mut().filter(|a| a.sync.name() == name) {
            Some(current) => current.sync.save_with_revision(scene, revision.as_deref())?,
            None => {
                let written = self.sessions.save_with_revision_snapshot(&name, scene, revision.as_deref())?;
                // Saving under a new name keeps the same load boundary, if any.
                let load_watch = guard.take().and_then(|old| old.load_watch);
                let sync = SessionSync::new(self.sessions.clone(), &name, scene.clone(), Instant::now()).stamped(Some(written.stamp));
                *guard = Some(Attached { sync, load_watch });
                (Synced::Saved { path: self.sessions.path(&name)?, conflict: None }, written.revision)
            }
        };
        drop(guard);
        self.saved(&done);
        Ok(json!({ "session": name, "sceneId": scene.id, "revision": saved_revision }))
    }

    pub fn duplicate_session(&self, name: String, to: String) -> ApiResult {
        let _transition = self.transition.lock().unwrap();
        self.flush_locked()?; // the copy is made from the file, so it must hold the latest edits
        self.sessions.duplicate(&name, &to)?;
        Ok(json!({ "session": to, "copiedFrom": name }))
    }

    /// Stops syncing (a scene was loaded by path); the caller holds the transition lock and flushed first.
    pub(super) fn detach_session(&self) {
        *self.sync.lock().unwrap() = None;
    }

    /// One step of autosave and the outside-change watch; the binary calls it every ~250 ms. A reload is one `LoadScene`
    /// through the bus (policy, history and log apply). Does nothing while no session is current. It holds the transition
    /// lock throughout, so a reload can never cross a session switch.
    pub fn sync_tick(&self, now: Instant) {
        let _transition = self.transition.lock().unwrap();
        let outcome = {
            let mut guard = self.sync.lock().unwrap();
            self.detach_if_undone(&mut guard);
            let Some(a) = guard.as_mut() else { return };
            a.sync.tick(now, self.bus.state().active_scene())
        };
        match outcome {
            Some(done @ Synced::Saved { .. }) => self.saved(&done),
            Some(Synced::Reload { path, scene }) => {
                let doc = *scene;
                match self.load_scene_doc_locked(doc.clone()) {
                    Ok(_) => {
                        if let Some(active) = self.bus.state().active_scene().cloned() {
                            if let Some(a) = self.sync.lock().unwrap().as_mut() {
                                a.sync.reloaded(&active);
                                a.load_watch = self.bus.watch_undo();
                            }
                            self.bus.announce_reloaded(path.display().to_string());
                        } else {
                            self.bus.log.push(
                                "warn",
                                "session reload rejected",
                                json!({ "path": path.display().to_string(), "error": "loaded session has no active scene" }),
                            );
                        }
                    }
                    Err(e) => {
                        // Blocked by the resource policy (503) passes: look at the same outside version again. Anything else
                        // stays unsynced, so a later save keeps this version as a conflict copy.
                        if e.status == 503
                            && let Some(a) = self.sync.lock().unwrap().as_mut()
                        {
                            a.sync.retry_reload();
                        }
                        self.bus.log.push("warn", "session reload rejected", json!({ "path": path.display().to_string(), "error": e.body }));
                    }
                }
            }
            Some(Synced::Failed(error)) => self.bus.log.push("warn", "session sync failed", json!({ "error": error })),
            None => {}
        }
    }
}
