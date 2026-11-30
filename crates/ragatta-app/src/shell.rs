//! Menu bar: open/save a scene manifest by path, undo/redo, and the last status or error. Ctrl+Z, Ctrl+Shift+Z, Ctrl+S.

use crate::viewport::LiveScene;
use bevy::prelude::*;
use bevy_egui::egui;
use ragatta_core::{Diff, load_scene_file};
use std::path::Path;

/// The path field (pre-filled with the scene given on the command line) and the last status line.
#[derive(Resource, Default)]
pub struct Shell {
    pub path: String,
    pub status: String,
}

impl Shell {
    fn report(&mut self, ok: &str, result: Result<(), String>) {
        self.status = result.map_or_else(|e| format!("Error: {e}"), |()| ok.to_owned());
    }

    fn open(&mut self, live: &mut LiveScene) {
        let path = Path::new(self.path.trim());
        let result = load_scene_file(path).map_err(|e| format!("{}: {e}", path.display())).and_then(|scene| live.dispatch(Diff::LoadScene { scene }));
        self.report("Opened", result);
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

    pub fn shortcuts(&mut self, ctx: &egui::Context, live: &mut LiveScene) {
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
            ui.label("Scene");
            ui.add(egui::TextEdit::singleline(&mut self.path).hint_text("path/to/scene.json").desired_width(360.0));
            if ui.button("Open").clicked() {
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
            ui.separator();
            let color = if self.status.starts_with("Error") { egui::Color32::LIGHT_RED } else { ui.visuals().weak_text_color() };
            ui.colored_label(color, &self.status);
        });
    }
}
