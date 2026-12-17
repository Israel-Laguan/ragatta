//! Sessions in the app (F-021): `File > Sessions` lists, opens, creates, saves and duplicates the named scene manifests
//! in the sessions directory. Opening or creating one is a `Diff::LoadScene` through the bus, like any other edit.

use crate::viewport::LiveScene;
use bevy_egui::egui;
use ragatta_core::{Diff, SceneDoc};
use ragatta_session::{DEFAULT_DIR, SessionStore};

/// The sessions directory, the session last opened or saved, and the name typed into the menu.
pub struct Sessions {
    pub store: SessionStore,
    pub current: Option<String>,
    pub name: String,
    names: Vec<String>,
}

impl Default for Sessions {
    fn default() -> Self {
        Self::new(SessionStore::new(DEFAULT_DIR), None)
    }
}

type Outcome = Result<String, String>;

impl Sessions {
    pub fn new(store: SessionStore, current: Option<String>) -> Self {
        Self { store, current, name: String::new(), names: vec![] }
    }

    fn typed(&self) -> Result<&str, String> {
        let name = self.name.trim();
        if name.is_empty() { Err("type a session name first".into()) } else { Ok(name) }
    }

    pub fn open(&mut self, name: &str, live: &mut LiveScene) -> Outcome {
        let scene = self.store.load(name).map_err(|e| e.to_string())?;
        live.dispatch(Diff::LoadScene { scene })?;
        self.current = Some(name.to_owned());
        Ok(format!("Opened session {name}"))
    }

    /// A blank scene (id and name = the session name), written to disk and made active.
    pub fn create(&mut self, live: &mut LiveScene) -> Outcome {
        let name = self.typed()?.to_owned();
        let scene: SceneDoc = serde_json::from_value(serde_json::json!({ "schemaVersion": 1, "id": name, "name": name })).expect("a minimal scene parses");
        self.store.create(&name, &scene).map_err(|e| e.to_string())?;
        live.dispatch(Diff::LoadScene { scene })?;
        self.current = Some(name.clone());
        Ok(format!("Created session {name}"))
    }

    /// Writes the active scene to the typed name (or to the current session when the name is empty). Replaces only the
    /// current session; any other existing name is refused rather than overwritten.
    pub fn save(&mut self, live: &LiveScene) -> Outcome {
        let name = if self.name.trim().is_empty() { self.current.clone().ok_or("no current session: type a name")? } else { self.name.trim().to_owned() };
        let scene = live.state.active_scene().ok_or("no scene loaded")?;
        let result = if self.current.as_deref() == Some(&name) { self.store.save(&name, scene) } else { self.store.create(&name, scene) };
        result.map_err(|e| e.to_string())?;
        self.current = Some(name.clone());
        Ok(format!("Saved session {name}"))
    }

    /// Copies the current session to the typed name; the copy is not opened.
    pub fn duplicate(&mut self) -> Outcome {
        let to = self.typed()?.to_owned();
        let from = self.current.clone().ok_or("no current session to duplicate")?;
        self.store.duplicate(&from, &to).map_err(|e| e.to_string())?;
        Ok(format!("Duplicated {from} as {to}"))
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
            let label = if self.current.as_deref() == Some(&name) { format!("{name} (current)") } else { name.clone() };
            if ui.button(label).clicked() {
                outcome = Some(self.open(&name, live));
            }
        }
        outcome
    }
}
