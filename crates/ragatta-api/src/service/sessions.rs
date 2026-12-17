//! Sessions (F-021): named scene manifests in the sessions directory (`--sessions-dir`). Opening or creating one is a
//! `Diff::LoadScene` through the bus, so the resource policy, history and undo apply as for any other edit.
//! F-022: the current session is autosaved after applied Diffs and reloaded when another process changes its file
//! (`sync_tick`, driven by a timer in the binary); see `ragatta_session::watch` for the rules.

use super::{ApiError, ApiResult, Service};
use ragatta_bus::BusEvent;
use ragatta_core::SceneDoc;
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
            SessionError::Io { .. } => (500, "io"),
        };
        Self::new(status, kind, e.to_string())
    }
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
    /// `scene` is what the session's file now holds.
    fn attach(&self, name: &str, scene: SceneDoc) {
        *self.sync.lock().unwrap() = Some(SessionSync::new(self.sessions.clone(), name, scene, Instant::now()));
    }

    fn saved(&self, done: &Synced) {
        if let Synced::Saved { path, conflict } = done {
            self.bus.emit(BusEvent::SavedTo { path: path.display().to_string(), conflict: conflict.as_ref().map(|c| c.display().to_string()) });
        }
    }

    pub fn list_sessions(&self) -> ApiResult {
        let names = self.sessions.list()?;
        let current = self.sync.lock().unwrap().as_ref().map(|s| s.name().to_owned());
        Ok(json!({ "dir": self.sessions.dir(), "current": current, "sessions": names }))
    }

    /// Loads the session as the active scene (one undoable `LoadScene`).
    pub fn open_session(&self, name: String) -> ApiResult {
        let scene = self.sessions.load(&name)?;
        let loaded = self.load_scene_doc(scene.clone())?;
        self.attach(&name, scene);
        Ok(json!({ "session": name, "sceneId": loaded["sceneId"], "missingAssets": loaded["missingAssets"] }))
    }

    /// A blank scene (id and name = the session name), written to disk and made active.
    pub fn new_session(&self, name: String) -> ApiResult {
        let scene: SceneDoc = serde_json::from_value(json!({ "schemaVersion": 1, "id": name, "name": name })).expect("a minimal scene parses");
        self.sessions.create(&name, &scene)?;
        self.load_scene_doc(scene.clone())?;
        self.attach(&name, scene);
        Ok(json!({ "session": name, "sceneId": name }))
    }

    /// Writes the active scene to the session, replacing it if it exists, and makes it the current session.
    pub fn save_session(&self, name: String) -> ApiResult {
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        let mut sync = self.sync.lock().unwrap();
        let done = match sync.as_mut().filter(|s| s.name() == name) {
            Some(current) => current.save(scene)?,
            None => {
                self.sessions.save(&name, scene)?;
                *sync = Some(SessionSync::new(self.sessions.clone(), &name, scene.clone(), Instant::now()));
                Synced::Saved { path: self.sessions.path(&name)?, conflict: None }
            }
        };
        drop(sync);
        self.saved(&done);
        Ok(json!({ "session": name, "sceneId": scene.id }))
    }

    pub fn duplicate_session(&self, name: String, to: String) -> ApiResult {
        self.sessions.duplicate(&name, &to)?;
        Ok(json!({ "session": to, "copiedFrom": name }))
    }

    /// One step of autosave and the outside-change watch; the binary calls it every ~250 ms. A reload is one `LoadScene`
    /// through the bus (policy, history and log apply). Does nothing while no session is current.
    pub fn sync_tick(&self, now: Instant) {
        let outcome = {
            let mut sync = self.sync.lock().unwrap();
            let Some(sync) = sync.as_mut() else { return };
            sync.tick(now, self.bus.state().active_scene())
        };
        match outcome {
            Some(done @ Synced::Saved { .. }) => self.saved(&done),
            Some(Synced::Reload { path, scene }) => match self.load_scene_doc(*scene) {
                Ok(_) => self.bus.emit(BusEvent::SessionReloaded { path: path.display().to_string() }),
                Err(e) => self.bus.log.push("warn", "session reload rejected", json!({ "path": path.display().to_string(), "error": e.body })),
            },
            Some(Synced::Failed(error)) => self.bus.log.push("warn", "session sync failed", json!({ "error": error })),
            None => {}
        }
    }
}
