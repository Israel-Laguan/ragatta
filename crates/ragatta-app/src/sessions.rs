//! Sessions in the app (F-021): `File > Sessions` lists, opens, creates, saves and duplicates the named scene manifests
//! in the sessions directory. Opening and creating are a `Diff::LoadScene` through the bus, like any other edit.
//! F-022: the current session is autosaved after edits and reloaded when another process changes its file (`tick`, once
//! per frame); see `ragatta_session::watch` for the rules.

use crate::viewport::LiveScene;
use bevy_egui::egui;
use ragatta_bus::BusEvent;
use ragatta_core::{Diff, SceneDoc};
use ragatta_session::watch::{SessionSync, Synced};
use ragatta_session::{DEFAULT_DIR, SessionStore};
use std::time::Instant;

/// The sessions directory, the current session's sync state, and the name typed into the menu.
pub struct Sessions {
    pub store: SessionStore,
    pub name: String,
    sync: Option<SessionSync>,
    names: Vec<String>,
}

impl Default for Sessions {
    fn default() -> Self {
        Self::new(SessionStore::new(DEFAULT_DIR))
    }
}

type Outcome = Result<String, String>;

impl Sessions {
    pub fn new(store: SessionStore) -> Self {
        Self { store, name: String::new(), sync: None, names: vec![] }
    }

    pub fn current(&self) -> Option<&str> {
        self.sync.as_ref().map(SessionSync::name)
    }

    /// Stops syncing: an unrelated scene (opened by path) must never be autosaved over the session it replaced.
    pub fn detach(&mut self) {
        self.sync = None;
    }

    fn attach(&mut self, name: &str, scene: SceneDoc) {
        self.sync = Some(SessionSync::new(self.store.clone(), name, scene, Instant::now()));
    }

    /// Starts syncing a session whose scene is already loaded (`--session` at startup).
    pub fn resume(&mut self, name: &str) -> Result<(), String> {
        let scene = self.store.load(name).map_err(|e| e.to_string())?;
        self.attach(name, scene);
        Ok(())
    }

    fn typed(&self) -> Result<&str, String> {
        let name = self.name.trim();
        if name.is_empty() { Err("type a session name first".into()) } else { Ok(name) }
    }

    pub fn open(&mut self, name: &str, live: &mut LiveScene) -> Outcome {
        let scene = self.store.load(name).map_err(|e| e.to_string())?;
        live.dispatch(Diff::LoadScene { scene: scene.clone() })?;
        self.attach(name, scene);
        Ok(format!("Opened session {name}"))
    }

    /// A blank scene (id and name = the session name), written to disk and made active.
    pub fn create(&mut self, live: &mut LiveScene) -> Outcome {
        let name = self.typed()?.to_owned();
        let scene: SceneDoc = serde_json::from_value(serde_json::json!({ "schemaVersion": 1, "id": name, "name": name })).expect("a minimal scene parses");
        self.store.create(&name, &scene).map_err(|e| e.to_string())?;
        live.dispatch(Diff::LoadScene { scene: scene.clone() })?;
        self.attach(&name, scene);
        Ok(format!("Created session {name}"))
    }

    /// Writes the active scene to the typed name (or to the current session when the name is empty). Replaces only the
    /// current session; any other existing name is refused rather than overwritten.
    pub fn save(&mut self, live: &LiveScene) -> Outcome {
        let name = if self.name.trim().is_empty() { self.current().ok_or("no current session: type a name")?.to_owned() } else { self.name.trim().to_owned() };
        let scene = live.state.active_scene().ok_or("no scene loaded")?;
        let done = match self.sync.as_mut().filter(|s| s.name() == name) {
            Some(current) => current.save(scene),
            None => self.store.create(&name, scene).and_then(|()| Ok(Synced::Saved { path: self.store.path(&name)?, conflict: None })),
        }
        .map_err(|e| e.to_string())?;
        if self.current() != Some(&name) {
            self.attach(&name, scene.clone());
        }
        announce(live, &done);
        Ok(format!("Saved session {name}"))
    }

    /// Copies the current session to the typed name; the copy is not opened.
    pub fn duplicate(&mut self) -> Outcome {
        let to = self.typed()?.to_owned();
        let from = self.current().ok_or("no current session to duplicate")?.to_owned();
        self.store.duplicate(&from, &to).map_err(|e| e.to_string())?;
        Ok(format!("Duplicated {from} as {to}"))
    }

    /// One step of autosave and the outside-change watch; call it every frame. A reload is one `LoadScene` through the
    /// bus. Returns a status line when something happened.
    pub fn tick(&mut self, live: &mut LiveScene, now: Instant) -> Option<Outcome> {
        let name = self.current()?.to_owned();
        let done = self.sync.as_mut()?.tick(now, live.state.active_scene())?;
        match done {
            Synced::Saved { ref conflict, .. } => {
                announce(live, &done);
                let kept = conflict.as_ref().map(|c| format!(", kept the outside version as {}", c.display())).unwrap_or_default();
                Some(Ok(format!("Autosaved {name}{kept}")))
            }
            Synced::Reload { path, scene } => Some(live.dispatch(Diff::LoadScene { scene: *scene }).map(|()| {
                live.bus().emit(BusEvent::SessionReloaded { path: path.display().to_string() });
                format!("Session {name} reloaded: the file changed outside")
            })),
            Synced::Failed(e) => Some(Err(e)),
        }
    }

    /// The `Sessions` submenu body; returns what was done, for the status line.
    pub fn menu(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) -> Option<Outcome> {
        // shortcut: re-lists the directory every frame the menu is open; cache it if the folder ever gets large.
        self.names = self.store.list().unwrap_or_default();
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
                outcome = Some(self.duplicate());
            }
        });
        ui.separator();
        if self.names.is_empty() {
            ui.weak("No saved sessions");
        }
        for name in self.names.clone() {
            let label = if self.current() == Some(&name) { format!("{name} (current)") } else { name.clone() };
            if ui.button(label).clicked() {
                outcome = Some(self.open(&name, live));
            }
        }
        outcome
    }
}

fn announce(live: &LiveScene, done: &Synced) {
    if let Synced::Saved { path, conflict } = done {
        live.bus().emit(BusEvent::SavedTo { path: path.display().to_string(), conflict: conflict.as_ref().map(|c| c.display().to_string()) });
    }
}
