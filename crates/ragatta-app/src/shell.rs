//! Menu bar: File > Sessions, open/save a scene manifest by path, undo/redo, and the last status or error. Ctrl+Z, Ctrl+Shift+Z, Ctrl+S.

use crate::{sessions::Sessions, viewport::LiveScene};
use bevy::prelude::*;
use bevy_egui::egui;
use ragatta_core::{Diff, load_scene_file};
use std::path::Path;

/// The path field (pre-filled with the scene given on the command line) and the last status line.
#[derive(Resource, Default)]
pub struct Shell {
    pub path: String,
    pub status: String,
    /// Loader overlay opacity: 1 while a scene loads, then fades to 0.
    pub fade: f32,
    pub sessions: Sessions,
}

/// Seconds the loader takes to fade out once the scene is ready.
const FADE_SECS: f32 = 0.3;

/// On exit: the last second of edits is still inside the autosave debounce.
pub fn flush_on_exit(mut exit: MessageReader<AppExit>, mut shell: ResMut<Shell>, live: Res<LiveScene>) {
    if exit.read().next().is_some()
        && let Some(Err(e)) = shell.sessions.flush(&live)
    {
        // The app is closing, so the status line is not shown: stderr is the only place left to say an edit was not saved.
        eprintln!("ragatta-app: could not save the current session on exit: {e}");
    }
}

/// Per frame: autosave the current session and reload it when its file changes outside (F-022).
pub fn session_sync(mut shell: ResMut<Shell>, mut live: ResMut<LiveScene>) {
    // A scene load in flight settles first; the watcher compares whole scenes.
    if !live.can_reload_session() {
        return;
    }
    let shell = &mut *shell;
    if let Some(result) = shell.sessions.tick(&mut live, std::time::Instant::now()) {
        shell.status = result.unwrap_or_else(|e| format!("Error: {e}"));
    }
}

impl Shell {
    fn report(&mut self, ok: &str, result: Result<(), String>) {
        self.status = result.map_or_else(|e| format!("Error: {e}"), |()| ok.to_owned());
    }

    fn open(&mut self, live: &mut LiveScene) {
        let path = Path::new(self.path.trim());
        // The session being left keeps its pending edits; a failed flush stops the open rather than losing them.
        let flushed = self.sessions.flush(live);
        let result = match &flushed {
            Some(Err(e)) => Err(format!("could not save the current session first: {e}")),
            _ => load_scene_file(path).map_err(|e| format!("{}: {e}", path.display())).and_then(|scene| live.dispatch(Diff::LoadScene { scene })),
        };
        if result.is_ok() {
            self.sessions.detach();
        }
        // Keep what the flush did (it may have kept an outside version as a conflict copy) in the status line.
        let ok = match flushed {
            Some(Ok(saved)) => format!("{saved}; opened"),
            _ => "Opened".to_owned(),
        };
        self.report(&ok, result);
    }

    fn save(&mut self, live: &LiveScene) {
        let result = live.save(Path::new(self.path.trim()));
        self.report("Saved", result);
    }

    fn step(&mut self, live: &mut LiveScene, diff: Diff) {
        let label = if matches!(diff, Diff::Undo) { "Undone" } else { "Redone" };
        let result = live.dispatch(diff);
        self.report(label, result);
    }

    /// Steps the loader fade by this frame's time.
    pub fn update_fade(&mut self, ctx: &egui::Context, loading: bool) {
        self.fade = if loading { 1.0 } else { (self.fade - ctx.input(|i| i.stable_dt) / FADE_SECS).max(0.0) };
    }

    pub fn shortcuts(&mut self, ctx: &egui::Context, live: &mut LiveScene) {
        if !live.can_edit() {
            return; // edits wait until the scene is in
        }
        let (undo, redo, save) = ctx.input_mut(|i| {
            let redo = i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z));
            let undo = i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z));
            (undo, redo, i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S)))
        });
        if redo {
            self.step(live, Diff::Redo);
        } else if undo {
            self.step(live, Diff::Undo);
        }
        if save {
            self.save(live);
        }
    }

    pub fn menu_bar(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        ui.horizontal(|ui| {
            ui.add_enabled_ui(live.can_edit(), |ui| {
                ui.menu_button("File", |ui| {
                    ui.menu_button("New from template", |ui| {
                        for name in ["Studio Portrait", "Two-Shot Clearing"] {
                            if ui.button(name).clicked() {
                                let result = self
                                    .sessions
                                    .flush(live)
                                    .transpose()
                                    .and_then(|_| live.dispatch(Diff::LoadScene { scene: crate::prefs::scene_template(name) }));
                                if result.is_ok() {
                                    self.sessions.detach();
                                    self.path.clear();
                                }
                                self.report("Created scene", result);
                                ui.close();
                            }
                        }
                    });
                    ui.menu_button("Sessions", |ui| {
                        if let Some(result) = self.sessions.menu(ui, live) {
                            self.status = result.unwrap_or_else(|e| format!("Error: {e}"));
                            ui.close();
                        }
                    });
                });
            });
            self.recovery_menu(ui, live);
            ui.label("Scene");
            ui.add(egui::TextEdit::singleline(&mut self.path).hint_text("path/to/scene.json").desired_width(360.0));
            // Blocked while a scene loads; unblocked once the projection reports it finished.
            ui.add_enabled_ui(live.can_edit(), |ui| {
                if crate::pressure::button(ui, "Open", live.load_gate()).clicked() {
                    self.open(live);
                }
                if ui.button("Save").on_hover_text("Ctrl+S").clicked() {
                    self.save(live);
                }
                ui.separator();
                if ui.button("Undo").on_hover_text("Ctrl+Z").clicked() {
                    self.step(live, Diff::Undo);
                }
                if ui.button("Redo").on_hover_text("Ctrl+Shift+Z").clicked() {
                    self.step(live, Diff::Redo);
                }
            });
            ui.separator();
            if live.is_loading() {
                ui.spinner();
                ui.label("Loading scene…");
                return;
            }
            let color = if self.status.starts_with("Error") { egui::Color32::LIGHT_RED } else { ui.visuals().weak_text_color() };
            ui.colored_label(color, &self.status);
        });
    }
}
