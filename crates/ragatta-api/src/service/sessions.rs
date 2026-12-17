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
    /// `scene` is what the session's file holds, `stamp` its mtime from before it was read; call after the scene is loaded.
    fn attach(&self, name: &str, scene: SceneDoc, stamp: Option<std::time::SystemTime>) {
        let sync = SessionSync::new(self.sessions.clone(), name, scene, Instant::now()).stamped(stamp);
        *self.sync.lock().unwrap() = Some(Attached { sync, events: self.bus.subscribe() });
    }

    fn saved(&self, done: &Synced) {
        if let Synced::Saved { path, conflict } = done {
            self.bus.announce_saved(path.display().to_string(), conflict.as_ref().map(|c| c.display().to_string()));
        }
    }

    /// Feeds the bus's Applied ops to the attachment. Drops it when the Diff that loaded the session has been undone (the
    /// active scene is unrelated now, so nothing may be written into the session) or when the feed lagged (the step count
    /// can no longer be trusted; the pending edit is written first). Call before every flush, save and tick.
    fn follow_bus(&self, guard: &mut Option<Attached>) {
        let Some(a) = guard.as_mut() else { return };
        let mut why = None;
        loop {
            match a.events.try_recv() {
                Ok(BusEvent::Applied { op, .. }) if !a.sync.note_applied(&op) => why = Some("its load was undone"),
                Ok(_) | Err(TryRecvError::Closed) => {}
                Err(TryRecvError::Lagged(_)) => why = why.or(Some("the event feed lagged")),
                Err(TryRecvError::Empty) => break,
            }
        }
        let Some(why) = why else { return };
        if why == "the event feed lagged"
            && let Some(done) = a.sync.flush(self.bus.state().active_scene())
        {
            match done {
                Synced::Failed(error) => self.bus.log.push("warn", "session flush failed", json!({ "error": error })),
                done => self.saved(&done),
            }
        }
        *guard = None;
        self.bus.log.push("info", "session detached", json!({ "reason": why }));
    }

    /// Writes the current session's pending change now, so switching, detaching or exiting never drops the last second of
    /// edits. A failed write is an error and the session stays attached (still dirty), so the caller must stop and a later
    /// attempt can retry. The caller holds the transition lock.
    pub(super) fn flush_locked(&self) -> Result<(), ApiError> {
        let mut guard = self.sync.lock().unwrap();
        self.follow_bus(&mut guard);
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
        let current = self.sync.lock().unwrap().as_ref().map(|a| a.sync.name().to_owned());
        Ok(json!({ "dir": self.sessions.dir(), "current": current, "sessions": names }))
    }

    /// Loads the session as the active scene (one undoable `LoadScene`).
    pub fn open_session(&self, name: String) -> ApiResult {
        let _transition = self.transition.lock().unwrap();
        self.flush_locked()?;
        let (scene, stamp) = self.sessions.load_stamped(&name)?;
        let loaded = self.load_scene_doc(scene.clone())?;
        self.attach(&name, scene, stamp);
        Ok(json!({ "session": name, "sceneId": loaded["sceneId"], "missingAssets": loaded["missingAssets"] }))
    }

    /// A blank scene (id and name = the session name), written to disk and made active.
    pub fn new_session(&self, name: String) -> ApiResult {
        let scene: SceneDoc = serde_json::from_value(json!({ "schemaVersion": 1, "id": name, "name": name })).expect("a minimal scene parses");
        let _transition = self.transition.lock().unwrap();
        self.flush_locked()?;
        let written = self.sessions.create(&name, &scene)?;
        if let Err(e) = self.load_scene_doc(scene.clone()) {
            // Retrying must not hit "already exists" for a session that never became active.
            let _ = std::fs::remove_file(self.sessions.path(&name)?);
            return Err(e);
        }
        self.attach(&name, scene, Some(written));
        Ok(json!({ "session": name, "sceneId": name }))
    }

    /// Writes the active scene to the session, replacing it if it exists, and makes it the current session.
    pub fn save_session(&self, name: String) -> ApiResult {
        let _transition = self.transition.lock().unwrap();
        self.follow_bus(&mut self.sync.lock().unwrap()); // an undone load detaches before anything is written
        if self.sync.lock().unwrap().as_ref().is_some_and(|a| a.sync.name() != name) {
            self.flush_locked()?; // the session being left keeps its pending edits
        }
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        let mut guard = self.sync.lock().unwrap();
        let done = match guard.as_mut().filter(|a| a.sync.name() == name) {
            Some(current) => current.sync.save(scene)?,
            None => {
                let written = self.sessions.save(&name, scene)?;
                // The new session continues the old one's history (and its bus feed), so undoing back to where that scene
                // was loaded detaches it, while undoing an ordinary edit does not.
                let old = guard.take();
                let sync = SessionSync::new(self.sessions.clone(), &name, scene.clone(), Instant::now())
                    .stamped(Some(written))
                    .continuing(old.as_ref().map(|o| &o.sync));
                let events = old.map_or_else(|| self.bus.subscribe(), |o| o.events);
                *guard = Some(Attached { sync, events });
                Synced::Saved { path: self.sessions.path(&name)?, conflict: None }
            }
        };
        drop(guard);
        self.saved(&done);
        Ok(json!({ "session": name, "sceneId": scene.id }))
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
            self.follow_bus(&mut guard);
            let Some(a) = guard.as_mut() else { return };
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
