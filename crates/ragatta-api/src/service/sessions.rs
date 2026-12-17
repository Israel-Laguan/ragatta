//! Sessions (F-021): named scene manifests in the sessions directory (`--sessions-dir`). Opening or creating one is a
//! `Diff::LoadScene` through the bus, so the resource policy, history and undo apply as for any other edit.

use super::{ApiError, ApiResult, Service};
use ragatta_core::SceneDoc;
use ragatta_session::SessionError;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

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
    fn set_session(&self, name: &str) {
        *self.session.lock().unwrap() = Some(name.to_owned());
    }

    pub fn list_sessions(&self) -> ApiResult {
        let names = self.sessions.list()?;
        Ok(json!({ "dir": self.sessions.dir(), "current": *self.session.lock().unwrap(), "sessions": names }))
    }

    /// Loads the session as the active scene (one undoable `LoadScene`).
    pub fn open_session(&self, name: String) -> ApiResult {
        let loaded = self.load_scene_doc(self.sessions.load(&name)?)?;
        self.set_session(&name);
        Ok(json!({ "session": name, "sceneId": loaded["sceneId"], "missingAssets": loaded["missingAssets"] }))
    }

    /// A blank scene (id and name = the session name), written to disk and made active.
    pub fn new_session(&self, name: String) -> ApiResult {
        let scene: SceneDoc = serde_json::from_value(json!({ "schemaVersion": 1, "id": name, "name": name })).expect("a minimal scene parses");
        self.sessions.create(&name, &scene)?;
        self.load_scene_doc(scene)?;
        self.set_session(&name);
        Ok(json!({ "session": name, "sceneId": name }))
    }

    /// Writes the active scene to the session, replacing it if it exists.
    pub fn save_session(&self, name: String) -> ApiResult {
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        self.sessions.save(&name, scene)?;
        self.set_session(&name);
        Ok(json!({ "session": name, "sceneId": scene.id }))
    }

    pub fn duplicate_session(&self, name: String, to: String) -> ApiResult {
        self.sessions.duplicate(&name, &to)?;
        Ok(json!({ "session": to, "copiedFrom": name }))
    }
}
