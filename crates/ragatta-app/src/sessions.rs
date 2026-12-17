//! Sessions in the app (F-021): `File > Sessions` lists, opens, creates, saves and duplicates the named scene manifests
//! in the sessions directory. Opening and creating are a `Diff::LoadScene` through the bus, like any other edit.
//! F-022: the current session is autosaved after edits and reloaded when another process changes its file (`tick`, once
//! per frame); see `ragatta_session::watch` for the rules.

use crate::viewport::LiveScene;
use bevy_egui::egui;
use ragatta_bus::{BusEvent, EventReceiver, EventRecvError as TryRecvError};
use ragatta_core::{Diff, SceneDoc};
use ragatta_session::watch::{SessionSync, Synced};
use ragatta_session::{DEFAULT_DIR, SessionStore};
use std::time::{Duration, Instant, SystemTime};

/// How long the menu's session list is reused before the directory is read again.
const LIST_TTL: Duration = Duration::from_millis(500);

/// The current session's sync state plus the bus feed that tells it which Diffs ran (so it notices an undone load).
struct Attached {
    sync: SessionSync,
    /// Subscribed on the first tick after attaching (at startup there is no bus yet).
    events: Option<EventReceiver>,
}

/// The sessions directory, the current session's sync state, and the name typed into the menu.
pub struct Sessions {
    pub store: SessionStore,
    pub name: String,
    attached: Option<Attached>,
    listing: Option<(Instant, Result<Vec<String>, String>)>,
}

impl Default for Sessions {
    fn default() -> Self {
        Self::new(SessionStore::new(DEFAULT_DIR))
    }
}

type Outcome = Result<String, String>;

impl Sessions {
    pub fn new(store: SessionStore) -> Self {
        Self { store, name: String::new(), attached: None, listing: None }
    }

    pub fn current(&self) -> Option<&str> {
        self.attached.as_ref().map(|a| a.sync.name())
    }

    /// Stops syncing: an unrelated scene (opened by path) must never be autosaved over the session it replaced.
    /// Call `flush` first so its pending edits are on disk.
    pub fn detach(&mut self) {
        self.attached = None;
    }

    /// Starts syncing a session whose scene (`scene`, what its file holds, with the mtime stat-ed before it was read) is
    /// already loaded (`--session` at startup).
    pub fn attach_loaded(&mut self, name: &str, scene: SceneDoc, stamp: Option<SystemTime>) {
        let sync = SessionSync::new(self.store.clone(), name, scene, Instant::now()).stamped(stamp);
        self.attached = Some(Attached { sync, events: None });
        self.listing = None;
    }

    /// Feeds the bus's Applied ops to the attachment. Drops it when the Diff that loaded the session has been undone (the
    /// active scene is unrelated now, so nothing may be written into the session) or when the feed lagged (the step count
    /// can no longer be trusted; the pending edit is written first). Returns the reason when it detached. Call before every
    /// flush, save and tick.
    fn follow_bus(&mut self, live: &LiveScene) -> Option<&'static str> {
        let a = self.attached.as_mut()?;
        let events = a.events.get_or_insert_with(|| live.subscribe());
        let mut why = None;
        loop {
            match events.try_recv() {
                Ok(BusEvent::Applied { op, .. }) if !a.sync.note_applied(&op) => why = Some("its load was undone"),
                Ok(_) | Err(TryRecvError::Closed) => {}
                Err(TryRecvError::Lagged(_)) => why = why.or(Some("the event feed lagged")),
                Err(TryRecvError::Empty) => break,
            }
        }
        let why = why?;
        if why == "the event feed lagged"
            && let Some(done) = a.sync.flush(live.state.active_scene())
        {
            let name = a.sync.name().to_owned();
            let _ = self.finish(live, &name, done);
        }
        self.attached = None;
        Some(why)
    }

    /// Writes the current session's pending change now, so switching, detaching or exiting never drops the last second of
    /// edits. A failed write is an `Err` and the session stays attached (still dirty).
    pub fn flush(&mut self, live: &LiveScene) -> Option<Outcome> {
        self.follow_bus(live);
        let name = self.current()?.to_owned();
        let done = self.attached.as_mut()?.sync.flush(live.state.active_scene())?;
        Some(self.finish(live, &name, done))
    }

    fn finish(&mut self, live: &LiveScene, name: &str, done: Synced) -> Outcome {
        match done {
            Synced::Saved { path, conflict } => {
                live.announce_saved(path.display().to_string(), conflict.as_ref().map(|c| c.display().to_string()));
                let kept = conflict.map(|c| format!(", kept the outside version as {}", c.display())).unwrap_or_default();
                Ok(format!("Saved {name}{kept}"))
            }
            Synced::Failed(e) => Err(e),
            Synced::Reload { .. } => unreachable!("only `tick` produces a reload"),
        }
    }

    fn typed(&self) -> Result<&str, String> {
        let name = self.name.trim();
        if name.is_empty() { Err("type a session name first".into()) } else { Ok(name) }
    }

    /// Attaches a session after a load or a save, subscribing to the bus from now on.
    fn start(&mut self, name: &str, scene: SceneDoc, stamp: Option<SystemTime>, live: &LiveScene) {
        self.attach_loaded(name, scene, stamp);
        if let Some(a) = self.attached.as_mut() {
            a.events = Some(live.subscribe());
        }
    }

    pub fn open(&mut self, name: &str, live: &mut LiveScene) -> Outcome {
        let flushed = self.flush(live);
        if let Some(Err(e)) = flushed {
            return Err(format!("could not save the current session first: {e}"));
        }
        let (scene, stamp) = self.store.load_stamped(name).map_err(|e| e.to_string())?;
        live.dispatch(Diff::LoadScene { scene: scene.clone() })?;
        self.start(name, scene, stamp, live);
        Ok(match flushed {
            Some(Ok(saved)) => format!("{saved}; opened session {name}"),
            _ => format!("Opened session {name}"),
        })
    }

    /// A blank scene (id and name = the session name), written to disk and made active.
    pub fn create(&mut self, live: &mut LiveScene) -> Outcome {
        let name = self.typed()?.to_owned();
        let scene: SceneDoc = serde_json::from_value(serde_json::json!({ "schemaVersion": 1, "id": name, "name": name })).expect("a minimal scene parses");
        if let Some(Err(e)) = self.flush(live) {
            return Err(format!("could not save the current session first: {e}"));
        }
        let written = self.store.create(&name, &scene).map_err(|e| e.to_string())?;
        if let Err(e) = live.dispatch(Diff::LoadScene { scene: scene.clone() }) {
            // Retrying must not hit "already exists" for a session that never became active.
            if let Ok(path) = self.store.path(&name) {
                let _ = std::fs::remove_file(path);
            }
            return Err(e);
        }
        self.start(&name, scene, Some(written), live);
        Ok(format!("Created session {name}"))
    }

    /// Writes the active scene to the typed name (or to the current session when the name is empty). Replaces only the
    /// current session; any other existing name is refused rather than overwritten.
    pub fn save(&mut self, live: &LiveScene) -> Outcome {
        self.follow_bus(live); // an undone load detaches before anything is written
        let name = if self.name.trim().is_empty() { self.current().ok_or("no current session: type a name")?.to_owned() } else { self.name.trim().to_owned() };
        let scene = live.state.active_scene().ok_or("no scene loaded")?;
        if self.current().is_some_and(|c| c != name)
            && let Some(Err(e)) = self.flush(live)
        {
            return Err(format!("could not save the current session first: {e}"));
        }
        let done = match self.attached.as_mut().filter(|a| a.sync.name() == name) {
            Some(current) => current.sync.save(scene).map_err(|e| e.to_string())?,
            None => {
                let written = self.store.create(&name, scene).map_err(|e| e.to_string())?;
                // The new session continues the old one's history (and its bus feed), so undoing back to where that scene
                // was loaded detaches it, while undoing an ordinary edit does not.
                let old = self.attached.take();
                let sync =
                    SessionSync::new(self.store.clone(), &name, scene.clone(), Instant::now()).stamped(Some(written)).continuing(old.as_ref().map(|o| &o.sync));
                self.attached = Some(Attached { sync, events: old.and_then(|o| o.events).or_else(|| Some(live.subscribe())) });
                self.listing = None;
                Synced::Saved { path: self.store.path(&name).map_err(|e| e.to_string())?, conflict: None }
            }
        };
        self.finish(live, &name, done)?;
        Ok(format!("Saved session {name}"))
    }

    /// Copies the current session to the typed name; the copy is not opened.
    pub fn duplicate(&mut self, live: &LiveScene) -> Outcome {
        let to = self.typed()?.to_owned();
        let from = self.current().ok_or("no current session to duplicate")?.to_owned();
        if let Some(Err(e)) = self.flush(live) {
            return Err(format!("could not save {from} first: {e}"));
        }
        self.store.duplicate(&from, &to).map_err(|e| e.to_string())?;
        Ok(format!("Duplicated {from} as {to}"))
    }

    /// One step of autosave and the outside-change watch; call it every frame. A reload is one `LoadScene` through the
    /// bus. Returns a status line when something happened.
    pub fn tick(&mut self, live: &mut LiveScene, now: Instant) -> Option<Outcome> {
        let name = self.current()?.to_owned();
        if let Some(why) = self.follow_bus(live) {
            return Some(Ok(format!("Session {name} detached: {why}")));
        }
        let a = self.attached.as_mut()?;
        match a.sync.tick(now, live.state.active_scene())? {
            Synced::Reload { path, scene } => {
                let doc = *scene;
                Some(match live.dispatch(Diff::LoadScene { scene: doc.clone() }) {
                    Ok(()) => {
                        if let Some(a) = self.attached.as_mut() {
                            a.sync.reloaded(&doc);
                        }
                        live.announce_reloaded(path.display().to_string());
                        Ok(format!("Session {name} reloaded: the file changed outside"))
                    }
                    Err(e) => {
                        // Blocked by the resource policy passes: look at the same outside version again. Anything else stays
                        // unsynced, so a later save keeps this version as a conflict copy.
                        if e.starts_with("blocked by resource policy")
                            && let Some(a) = self.attached.as_mut()
                        {
                            a.sync.retry_reload();
                        }
                        Err(format!("could not apply the outside change to {name}: {e}"))
                    }
                })
            }
            done => Some(self.finish(live, &name, done).map(|s| s.replacen("Saved", "Autosaved", 1))),
        }
    }

    /// The session names for the menu, re-read at most every `LIST_TTL`; a read error is shown, not hidden as "no sessions".
    fn names(&mut self) -> &Result<Vec<String>, String> {
        if self.listing.as_ref().is_none_or(|(at, _)| at.elapsed() > LIST_TTL) {
            self.listing = Some((Instant::now(), self.store.list().map_err(|e| e.to_string())));
        }
        &self.listing.as_ref().expect("just set").1
    }

    /// The `Sessions` submenu body; returns what was done, for the status line.
    pub fn menu(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) -> Option<Outcome> {
        let names = self.names().clone();
        let mut outcome = None;
        ui.add(egui::TextEdit::singleline(&mut self.name).hint_text("session name").desired_width(160.0));
        ui.horizontal(|ui| {
            if ui.button("New").clicked() {
                outcome = Some(self.create(live));
            }
            if ui.button("Save").clicked() {
                outcome = Some(self.save(live));
            }
            if ui.button("Duplicate").clicked() {
                outcome = Some(self.duplicate(live));
            }
        });
        ui.separator();
        match names {
            Err(e) => {
                ui.colored_label(egui::Color32::LIGHT_RED, format!("Cannot list sessions: {e}"));
            }
            Ok(names) if names.is_empty() => {
                ui.weak("No saved sessions");
            }
            Ok(names) => {
                for name in names {
                    let label = if self.current() == Some(&name) { format!("{name} (current)") } else { name.clone() };
                    if ui.button(label).clicked() {
                        outcome = Some(self.open(&name, live));
                    }
                }
            }
        }
        if outcome.is_some() {
            self.listing = None; // the list changed
        }
        outcome
    }
}
