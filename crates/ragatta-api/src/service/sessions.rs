//! Sessions (F-021): named scene manifests in the sessions directory (`--sessions-dir`). Opening or creating one is a
//! `Diff::LoadScene` through the bus, so the resource policy, history and undo apply as for any other edit.
//! F-022: the current session is autosaved after applied Diffs and reloaded when another process changes its file
//! (`sync_tick`, driven by a timer in the binary); see `ragatta_session::watch` for the rules.

use super::{ApiError, ApiResult, Service};
use ragatta_bus::{BusEvent, EventReceiver};
use ragatta_core::SceneDoc;
use ragatta_session::SessionError;
use ragatta_session::watch::{SessionSync, Synced};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::time::Instant;
use tokio::sync::broadcast::error::TryRecvError;

impl From<SessionError> for ApiError {
    fn from(e: SessionError) -> Self {
        let (status, kind) = match e {
            SessionError::InvalidName(_) | SessionError::Load(_) => (400, "badRequest"),
            SessionError::NotFound(_) => (404, "notFound"),
            SessionError::Exists(_) => (409, "exists"),
            SessionError::Io { .. } => (500, "io"),
        };
        Self::new(status, kind, e.to_string())
    }
}

/// The current session's sync state plus the bus feed that tells it which Diffs ran (so it notices an undone load).
pub(super) struct Attached {
    sync: SessionSync,
    events: EventReceiver,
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
    /// `scene` is what the session's file now holds; call after the scene is loaded.
    fn attach(&self, name: &str, scene: SceneDoc) {
        let sync = SessionSync::new(self.sessions.clone(), name, scene, Instant::now());
        *self.sync.lock().unwrap() = Some(Attached { sync, events: self.bus.subscribe() });
    }

    fn saved(&self, done: &Synced) {
        if let Synced::Saved { path, conflict } = done {
            self.bus.announce_saved(path.display().to_string(), conflict.as_ref().map(|c| c.display().to_string()));
        }
    }

    /// Writes the current session's pending change now, so switching, detaching or exiting never drops the last second of edits.
    pub(super) fn flush_session(&self) {
        let done = {
            let mut guard = self.sync.lock().unwrap();
            let Some(a) = guard.as_mut() else { return };
            a.sync.flush(self.bus.state().active_scene())
        };
        match done {
            Some(Synced::Failed(error)) => self.bus.log.push("warn", "session flush failed", json!({ "error": error })),
            Some(done) => self.saved(&done),
            None => {}
        }
    }

    pub fn list_sessions(&self) -> ApiResult {
        let names = self.sessions.list()?;
        let current = self.sync.lock().unwrap().as_ref().map(|a| a.sync.name().to_owned());
        Ok(json!({ "dir": self.sessions.dir(), "current": current, "sessions": names }))
    }

    /// Loads the session as the active scene (one undoable `LoadScene`).
    pub fn open_session(&self, name: String) -> ApiResult {
        self.flush_session();
        let scene = self.sessions.load(&name)?;
        let loaded = self.load_scene_doc(scene.clone())?;
        self.attach(&name, scene);
        Ok(json!({ "session": name, "sceneId": loaded["sceneId"], "missingAssets": loaded["missingAssets"] }))
    }

    /// A blank scene (id and name = the session name), written to disk and made active.
    pub fn new_session(&self, name: String) -> ApiResult {
        let scene: SceneDoc = serde_json::from_value(json!({ "schemaVersion": 1, "id": name, "name": name })).expect("a minimal scene parses");
        self.flush_session();
        self.sessions.create(&name, &scene)?;
        if let Err(e) = self.load_scene_doc(scene.clone()) {
            // Retrying must not hit "already exists" for a session that never became active.
            let _ = std::fs::remove_file(self.sessions.path(&name)?);
            return Err(e);
        }
        self.attach(&name, scene);
        Ok(json!({ "session": name, "sceneId": name }))
    }

    /// Writes the active scene to the session, replacing it if it exists, and makes it the current session.
    pub fn save_session(&self, name: String) -> ApiResult {
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        if self.sync.lock().unwrap().as_ref().is_some_and(|a| a.sync.name() != name) {
            self.flush_session(); // the session being left keeps its pending edits
        }
        let mut guard = self.sync.lock().unwrap();
        let done = match guard.as_mut().filter(|a| a.sync.name() == name) {
            Some(current) => current.sync.save(scene)?,
            None => {
                self.sessions.save(&name, scene)?;
                let sync = SessionSync::new(self.sessions.clone(), &name, scene.clone(), Instant::now());
                *guard = Some(Attached { sync, events: self.bus.subscribe() });
                Synced::Saved { path: self.sessions.path(&name)?, conflict: None }
            }
        };
        drop(guard);
        self.saved(&done);
        Ok(json!({ "session": name, "sceneId": scene.id }))
    }

    pub fn duplicate_session(&self, name: String, to: String) -> ApiResult {
        self.flush_session(); // the copy is made from the file, so it must hold the latest edits
        self.sessions.duplicate(&name, &to)?;
        Ok(json!({ "session": to, "copiedFrom": name }))
    }

    /// Stops syncing (a scene was loaded by path); the caller flushed first.
    pub(super) fn detach_session(&self) {
        *self.sync.lock().unwrap() = None;
    }

    /// One step of autosave and the outside-change watch; the binary calls it every ~250 ms. A reload is one `LoadScene`
    /// through the bus (policy, history and log apply). Does nothing while no session is current.
    pub fn sync_tick(&self, now: Instant) {
        let outcome = {
            let mut guard = self.sync.lock().unwrap();
            let Some(a) = guard.as_mut() else { return };
            let mut keep = true;
            loop {
                match a.events.try_recv() {
                    Ok(BusEvent::Applied { op, .. }) => keep &= a.sync.note_applied(&op),
                    Ok(_) | Err(TryRecvError::Closed) => {}
                    Err(TryRecvError::Lagged(_)) => keep = false, // the step count is no longer trustworthy
                    Err(TryRecvError::Empty) => break,
                }
            }
            if !keep {
                // Undo reached the load that opened the session: the active scene is a different one now.
                *guard = None;
                self.bus.log.push("info", "session detached", json!({ "reason": "its load was undone" }));
                return;
            }
            a.sync.tick(now, self.bus.state().active_scene())
        };
        match outcome {
            Some(done @ Synced::Saved { .. }) => self.saved(&done),
            Some(Synced::Reload { path, scene }) => {
                let doc = *scene;
                match self.load_scene_doc(doc.clone()) {
                    Ok(_) => {
                        if let Some(a) = self.sync.lock().unwrap().as_mut() {
                            a.sync.reloaded(&doc);
                        }
                        self.bus.announce_reloaded(path.display().to_string());
                    }
                    // Not confirmed: the file stays "not yet synced", so a later save keeps this version as a conflict copy.
                    Err(e) => self.bus.log.push("warn", "session reload rejected", json!({ "path": path.display().to_string(), "error": e.body })),
                }
            }
            Some(Synced::Failed(error)) => self.bus.log.push("warn", "session sync failed", json!({ "error": error })),
            None => {}
        }
    }
}
