//! F-028: manual recovery commands. No recovery action writes a session file.
use crate::{pressure::button, shell::Shell, viewport::LiveScene};
use bevy_egui::egui;
use ragatta_core::{AppState, Diff, can_edit, reconcile};
use std::path::Path;

mod supervision;
pub use supervision::{Recovery, prepare, publish};

const CHECKPOINT: &str = ".ragatta/checkpoint.json";

impl Shell {
    pub(crate) fn recovery_menu(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        ui.menu_button("Recovery", |ui| {
            let path = Path::new(CHECKPOINT);
            let ready = can_edit(&live.state, &live.statuses).map_err(str::to_owned);
            let reload = live.load_gate().and_then(|()| self.sessions.current().map(|_| ()).ok_or("No attached session".into()));
            let restore = ready.clone().and_then(|()| path.is_file().then_some(()).ok_or("No saved checkpoint".into()));
            let result = if button(ui, "Soft restart", ready).clicked() {
                live.restart_projection();
                Ok("Restarting viewport".into())
            } else if button(ui, "Reload session", reload).on_hover_text("Read disk, replacing unsaved edits. Undo to recover them.").clicked() {
                self.sessions.reload(live)
            } else if button(ui, "Restore checkpoint", restore).clicked() {
                self.restore(live, path)
            } else {
                ui.separator();
                ui.label("Restore writes nothing until save or autosave.");
                ui.label("Matching scene IDs keep autosave attached, even across session names.");
                return;
            };
            self.status = result.unwrap_or_else(|e| format!("Error: {e}"));
            ui.close();
        });
    }

    fn restore(&mut self, live: &mut LiveScene, path: &Path) -> Result<String, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let state: AppState = serde_json::from_slice(&bytes).map_err(|e| format!("Invalid checkpoint: {e}"))?;
        validate(&state)?;
        let same = state.active_scene_id.is_some() && state.active_scene_id == live.state.active_scene_id;
        let diff = Diff::RestoreCheckpoint { snapshot: Box::new(state) };
        live.gate(&diff)?;
        live.dispatch(diff)?;
        if !same {
            self.sessions.detach();
            self.path.clear();
        }
        Ok("Restored checkpoint".into())
    }
}

// RestoreCheckpoint accepts trusted in-memory snapshots. Validate disk input using the regular
// import and load rules without replacing the checkpoint's selected anchor, pass or free camera.
fn validate(state: &AppState) -> Result<(), String> {
    if state.schema_version != AppState::default().schema_version
        || state.active_scene_id.is_some() && state.active_scene().is_none()
        || state.active_cut_id.is_some() && state.active_cut().is_none()
        || state.library.iter().any(|(id, a)| id != &a.id)
        || state.characters.iter().any(|(id, c)| id != &c.id)
        || state.scenes.iter().any(|(id, s)| {
            id != &s.id
                || s.placements.iter().any(|(id, p)| id != &p.id)
                || s.groups.iter().any(|(id, g)| id != &g.id)
                || s.lights.iter().any(|(id, l)| id != &l.id)
        })
    {
        return Err("Inconsistent checkpoint or unsupported version".into());
    }
    let mut checked = AppState::default();
    for asset in state.library.values() {
        checked = reconcile(&checked, Diff::ImportAsset { asset: asset.clone() }).map_err(|e| e.to_string())?.0;
    }
    for character in state.characters.values() {
        checked = reconcile(&checked, Diff::ImportCharacter { character: character.clone() }).map_err(|e| e.to_string())?.0;
    }
    for scene in state.scenes.values() {
        reconcile(&checked, Diff::LoadScene { scene: scene.clone() }).map_err(|e| e.to_string())?;
    }
    reconcile(&checked, Diff::SetActiveCamera { camera: state.active_camera.clone() }).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::Sessions;
    use ragatta_session::{SessionStore, watch::DEBOUNCE};

    #[test]
    fn restore_validates_before_dispatch_and_only_keeps_matching_session() {
        let d = tempfile::tempdir().unwrap();
        let mut shell = Shell { path: "a.json".into(), sessions: Sessions::new(SessionStore::new(d.path())), ..Default::default() };
        let mut live = LiveScene::new(AppState::default());
        shell.sessions.name = "a".into();
        shell.sessions.create(&mut live).unwrap();
        live.finish_loading();
        let before = live.state.clone();
        let path = d.path().join("checkpoint.json");
        let mut rx = live.subscribe();
        assert!(shell.restore(&mut live, &path).is_err());
        std::fs::write(&path, "bad").unwrap();
        assert!(shell.restore(&mut live, &path).is_err());
        let save = |s: &AppState| std::fs::write(&path, serde_json::to_vec(s).unwrap()).unwrap();
        save(&AppState { active_scene_id: Some("missing".into()), ..before.clone() });
        assert!(shell.restore(&mut live, &path).is_err());
        assert_eq!(live.state, before);
        assert!(rx.try_recv().is_err());
        let mut changed = before.clone();
        changed.scenes.get_mut("a").unwrap().name = "saved".into();
        save(&changed);
        shell.restore(&mut live, &path).unwrap();
        assert_eq!(live.state, changed);
        assert!(matches!(rx.try_recv(), Ok(ragatta_bus::BusEvent::Applied { op, .. }) if op == "restoreCheckpoint"));
        assert!(rx.try_recv().is_err());
        assert_eq!(shell.sessions.current(), Some("a"));
        let now = std::time::Instant::now();
        assert!(shell.sessions.tick(&mut live, now).is_none());
        assert_eq!(shell.sessions.store.load("a").unwrap().name, "a");
        shell.sessions.tick(&mut live, now + DEBOUNCE).unwrap().unwrap();
        assert_eq!(shell.sessions.store.load("a").unwrap().name, "saved");
        live.dispatch(Diff::Undo).unwrap();
        assert_eq!(live.state, before);
        live.dispatch(Diff::Redo).unwrap();
        assert_eq!(live.state, changed);
        live.finish_loading();
        let scene = serde_json::from_str(r#"{"schemaVersion":1,"id":"other","name":"other"}"#).unwrap();
        save(&reconcile(&before, Diff::LoadScene { scene }).unwrap().0);
        shell.restore(&mut live, &path).unwrap();
        assert!(shell.sessions.current().is_none() && shell.path.is_empty());
        assert_eq!(shell.sessions.store.load("a").unwrap().name, "saved");
    }
}
