//! In-session camera bookmarks for the Photo panel (T-075).

use bevy_egui::egui;
use ragatta_core::{AppState, CameraDef, CutAnchorMode, Diff};

#[derive(Clone, Debug, PartialEq)]
pub struct CameraBookmark {
    pub name: String,
    pub camera: CameraDef,
}

#[derive(Default)]
pub struct CameraBookmarks {
    pub items: Vec<CameraBookmark>,
    pub draft_name: String,
}

impl CameraBookmarks {
    pub fn save(&mut self, camera: CameraDef) {
        let trimmed = self.draft_name.trim();
        let name = if trimmed.is_empty() { format!("Bookmark {}", self.items.len() + 1) } else { trimmed.to_string() };
        self.items.push(CameraBookmark { name, camera });
        self.draft_name.clear();
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            self.items.remove(index);
        }
    }

    pub fn recall_diff(&self, index: usize) -> Option<Diff> {
        self.items.get(index).map(|b| Diff::SetActiveCamera { camera: b.camera.clone() })
    }

    pub fn apply_to_cut_diff(&self, index: usize, state: &AppState, anchor: CutAnchorMode) -> Option<Diff> {
        let b = self.items.get(index)?;
        let scene = state.active_scene()?;
        let cut_id = scene.selected_cut_id.as_deref()?;
        let mut cut = scene.cuts.iter().find(|c| c.id == cut_id)?.clone();
        match anchor {
            CutAnchorMode::Start => cut.start.camera = b.camera.clone(),
            CutAnchorMode::End => cut.end.camera = b.camera.clone(),
        }
        Some(Diff::UpsertCut { cut })
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, state: &AppState, live_cam: &CameraDef) -> Vec<Diff> {
        let mut diffs = Vec::new();
        egui::CollapsingHeader::new("Camera Bookmarks").default_open(false).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut self.draft_name);
                if ui.button("Save").clicked() {
                    self.save(live_cam.clone());
                }
            });
            let selected_cut = state.active_scene().and_then(|s| {
                let id = s.selected_cut_id.as_deref()?;
                s.cuts.iter().find(|cut| cut.id == id).map(|cut| cut.name.as_str())
            });
            ui.weak(selected_cut.map_or_else(|| "Target cut: none selected".to_owned(), |name| format!("Target cut: {name}")));
            let has_cut = selected_cut.is_some();
            let mut to_remove = None;
            for (i, b) in self.items.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(&b.name);
                    if ui.button("Recall").clicked()
                        && let Some(d) = self.recall_diff(i)
                    {
                        diffs.push(d);
                    }
                    if ui.add_enabled(has_cut, egui::Button::new("To Start")).clicked()
                        && let Some(d) = self.apply_to_cut_diff(i, state, CutAnchorMode::Start)
                    {
                        diffs.push(d);
                    }
                    if ui.add_enabled(has_cut, egui::Button::new("To End")).clicked()
                        && let Some(d) = self.apply_to_cut_diff(i, state, CutAnchorMode::End)
                    {
                        diffs.push(d);
                    }
                    if ui.button("×").clicked() {
                        to_remove = Some(i);
                    }
                });
            }
            if let Some(i) = to_remove {
                self.remove(i);
            }
        });
        diffs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_recall_and_delete_bookmarks() {
        let mut bm = CameraBookmarks::default();
        let cam = CameraDef::default();
        bm.save(cam.clone());
        assert_eq!(bm.items.len(), 1);
        assert_eq!(bm.items[0].name, "Bookmark 1");

        bm.draft_name = "  Hero Wide  ".into();
        bm.save(cam.clone());
        assert_eq!(bm.items[1].name, "Hero Wide");
        assert!(bm.draft_name.is_empty());

        assert!(matches!(bm.recall_diff(1), Some(Diff::SetActiveCamera { .. })));
        bm.remove(0);
        assert_eq!(bm.items.len(), 1);
        assert_eq!(bm.items[0].name, "Hero Wide");
    }
}
