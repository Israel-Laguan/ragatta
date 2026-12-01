//! Scene Compositor: the Outliner (placements and lights: add, clone, remove, visibility) and their Inspector.
//! Inspector edits go to a draft; Apply dispatches one `UpsertPlacement` / `UpsertLight` through the bus.

use crate::assets::{hex_or_text, vec3};
use crate::viewport::LiveScene;
use bevy::prelude::*;
use bevy_egui::egui;
use ragatta_core::{Diff, LightDef, Placement};

#[derive(Clone, PartialEq)]
enum Sel {
    Placement(String),
    Light(String),
}

enum Draft {
    Placement(Placement),
    Light(LightDef),
}

#[derive(Resource, Default)]
pub struct ScenePanel {
    selected: Option<Sel>,
    draft: Option<Draft>,
    add_asset: String,
    status: String,
    /// Set when something gets selected: the dock brings the Inspector tab to the front.
    pub focus_inspector: bool,
}

/// `prefix` plus the first number not already used by `taken`.
fn fresh_id(prefix: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..).map(|n| format!("{prefix}{n}")).find(|id| !taken(id)).expect("unbounded")
}

impl ScenePanel {
    pub fn has_selection(&self) -> bool {
        self.selected.is_some()
    }

    pub fn deselect(&mut self) {
        (self.selected, self.draft) = (None, None);
    }

    fn select(&mut self, live: &LiveScene, sel: Sel) {
        let scene = live.state.active_scene();
        self.draft = match &sel {
            Sel::Placement(id) => scene.and_then(|s| s.placements.get(id)).cloned().map(Draft::Placement),
            Sel::Light(id) => scene.and_then(|s| s.lights.get(id)).cloned().map(Draft::Light),
        };
        self.selected = self.draft.is_some().then_some(sel);
        self.focus_inspector |= self.selected.is_some();
    }

    /// Dispatches and reports; true on success, so selection only follows edits that happened.
    fn run(&mut self, live: &mut LiveScene, ok: &str, diff: Diff) -> bool {
        let r = live.dispatch(diff);
        self.status = r.as_ref().map_or_else(|e| format!("Error: {e}"), |()| ok.to_owned());
        r.is_ok()
    }

    pub fn outliner_ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        let Some(scene) = live.state.active_scene().cloned() else {
            ui.weak("Open a scene to compose it.");
            return;
        };
        // Undo/redo can remove what is selected.
        let gone = match &self.selected {
            Some(Sel::Placement(id)) => !scene.placements.contains_key(id),
            Some(Sel::Light(id)) => !scene.lights.contains_key(id),
            None => false,
        };
        if gone {
            self.deselect();
        }
        let sid = scene.id.clone();
        ui.add_enabled_ui(!live.loading, |ui| {
            ui.horizontal(|ui| {
                let label = live.state.library.get(&self.add_asset).map_or("asset…", |a| a.name.as_str());
                egui::ComboBox::from_id_salt("add_asset").selected_text(label).width(130.0).show_ui(ui, |ui| {
                    for (id, a) in &live.state.library {
                        ui.selectable_value(&mut self.add_asset, id.clone(), &a.name);
                    }
                });
                if ui.add_enabled(live.state.library.contains_key(&self.add_asset), egui::Button::new("Add")).clicked() {
                    let id = fresh_id("pl_", |id| scene.placements.contains_key(id));
                    let target = live.state.active_camera.target;
                    // Serde defaults (visible, no overrides) for everything not set here.
                    let mut placement: Placement =
                        serde_json::from_value(serde_json::json!({ "id": id, "assetId": self.add_asset })).expect("minimal placement");
                    placement.name = live.state.library[&self.add_asset].name.clone();
                    // On the ground under the camera's target, so it lands in view.
                    placement.transform.pos = [target[0], 0.0, target[2]];
                    if self.run(live, "Added", Diff::AddPlacement { scene_id: sid.clone(), placement }) {
                        self.select(live, Sel::Placement(id));
                    }
                }
                if let Some(Sel::Placement(sel)) = self.selected.clone() {
                    if ui.button("Clone").clicked() {
                        let mut p = scene.placements[&sel].clone();
                        p.id = fresh_id(&format!("{sel}_"), |id| scene.placements.contains_key(id));
                        p.transform.pos[0] += 0.5;
                        let id = p.id.clone();
                        if self.run(live, "Cloned", Diff::AddPlacement { scene_id: sid.clone(), placement: p }) {
                            self.select(live, Sel::Placement(id));
                        }
                    }
                    if ui.button("Remove").clicked() && self.run(live, "Removed", Diff::RemovePlacement { scene_id: sid.clone(), placement_id: sel }) {
                        self.deselect();
                    }
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Add light").clicked() {
                    let id = fresh_id("light_", |id| scene.lights.contains_key(id));
                    let c = &live.state.active_camera;
                    let light = LightDef {
                        id: id.clone(),
                        kind: "point".into(),
                        color_hex: "#FFFFFF".into(),
                        intensity: 1.0,
                        pos: c.pos,
                        target: c.target,
                        cast_shadow: false,
                    };
                    if self.run(live, "Light added", Diff::UpsertLight { scene_id: sid.clone(), light }) {
                        self.select(live, Sel::Light(id));
                    }
                }
                if let Some(Sel::Light(sel)) = self.selected.clone()
                    && ui.button("Remove light").clicked()
                    && self.run(live, "Light removed", Diff::RemoveLight { scene_id: sid.clone(), light_id: sel })
                {
                    self.deselect();
                }
            });
        });
        if !self.status.is_empty() {
            let color = if self.status.starts_with("Error") { egui::Color32::LIGHT_RED } else { ui.visuals().weak_text_color() };
            ui.colored_label(color, &self.status);
        }
        ui.separator();
        let mut clicked = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.strong(format!("Placements ({})", scene.placements.len()));
            for p in scene.placements.values() {
                ui.horizontal(|ui| {
                    let mut visible = p.visible;
                    if ui.add_enabled(!live.loading, egui::Checkbox::without_text(&mut visible)).on_hover_text("visible").changed() {
                        self.run(live, "Visibility", Diff::SetVisible { scene_id: sid.clone(), placement_id: p.id.clone(), visible });
                    }
                    let sel = Sel::Placement(p.id.clone());
                    let label = if p.name.is_empty() { p.id.clone() } else { format!("{}  ·  {}", p.name, p.id) };
                    if ui.selectable_label(self.selected.as_ref() == Some(&sel), label).clicked() {
                        clicked = Some(sel);
                    }
                });
            }
            ui.add_space(6.0);
            ui.strong(format!("Lights ({})", scene.lights.len()));
            for l in scene.lights.values() {
                let sel = Sel::Light(l.id.clone());
                if ui.selectable_label(self.selected.as_ref() == Some(&sel), format!("{}  ·  {}", l.id, l.kind)).clicked() {
                    clicked = Some(sel);
                }
            }
        });
        if let Some(sel) = clicked {
            self.select(live, sel);
        }
    }

    pub fn inspector_ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        let Some(sid) = live.state.active_scene_id.clone() else { return };
        let (Some(sel), Some(draft)) = (self.selected.clone(), self.draft.as_ref()) else { return };
        let modified = match (draft, live.state.active_scene()) {
            (Draft::Placement(p), Some(s)) => s.placements.get(&p.id) != Some(p),
            (Draft::Light(l), Some(s)) => s.lights.get(&l.id) != Some(l),
            _ => false,
        };
        ui.add_enabled_ui(!live.loading, |ui| {
            ui.horizontal(|ui| {
                ui.strong(match &sel {
                    Sel::Placement(id) => format!("Placement {id}"),
                    Sel::Light(id) => format!("Light {id}"),
                });
                if ui.add_enabled(modified, egui::Button::new("Apply")).clicked() {
                    let diff = match self.draft.as_ref() {
                        Some(Draft::Placement(p)) => Diff::UpsertPlacement { scene_id: sid.clone(), placement: p.clone() },
                        Some(Draft::Light(l)) => Diff::UpsertLight { scene_id: sid.clone(), light: l.clone() },
                        None => return,
                    };
                    self.run(live, "Applied", diff);
                }
                if ui.add_enabled(modified, egui::Button::new("Revert")).clicked() {
                    self.select(live, sel.clone());
                }
            });
            let library = &live.state.library;
            egui::ScrollArea::vertical().show(ui, |ui| match self.draft.as_mut() {
                Some(Draft::Placement(p)) => edit_placement(ui, p, library),
                Some(Draft::Light(l)) => edit_light(ui, l),
                None => {}
            });
        });
    }
}

fn edit_placement(ui: &mut egui::Ui, p: &mut Placement, library: &std::collections::BTreeMap<String, ragatta_core::AssetDef>) {
    egui::Grid::new("placement").num_columns(2).show(ui, |ui| {
        ui.label("Name");
        ui.text_edit_singleline(&mut p.name);
        ui.end_row();
        ui.label("Asset");
        let before = p.asset_id.clone();
        egui::ComboBox::from_id_salt("pl_asset").selected_text(&p.asset_id).show_ui(ui, |ui| {
            for id in library.keys() {
                ui.selectable_value(&mut p.asset_id, id.clone(), id);
            }
        });
        if p.asset_id != before {
            // A name still showing the old asset's name follows the swap; a custom name stays.
            if library.get(&before).is_some_and(|old| old.name == p.name) {
                p.name = library.get(&p.asset_id).map(|a| a.name.clone()).unwrap_or_default();
            }
            retarget(p, library.get(&p.asset_id));
        }
        ui.end_row();
        ui.label("Position (m)");
        vec3(ui, &mut p.transform.pos, 0.01);
        ui.end_row();
        // Stored as Euler XYZ radians; edited in degrees.
        ui.label("Rotation (°)");
        let mut deg = p.transform.rot.map(f32::to_degrees);
        vec3(ui, &mut deg, 0.5);
        p.transform.rot = deg.map(f32::to_radians);
        ui.end_row();
        ui.label("Scale");
        vec3(ui, &mut p.transform.scale, 0.01);
        ui.end_row();
        ui.label("Visible");
        ui.checkbox(&mut p.visible, "");
        ui.end_row();
    });
    let Some(asset) = library.get(&p.asset_id) else { return };
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Pose / clip");
        let current = p.pose_or_anim.clone().unwrap_or_else(|| "(rest)".into());
        egui::ComboBox::from_id_salt("pl_pose").selected_text(current).show_ui(ui, |ui| {
            ui.selectable_value(&mut p.pose_or_anim, None, "(rest)");
            for id in asset.poses.keys().chain(&asset.clips) {
                ui.selectable_value(&mut p.pose_or_anim, Some(id.clone()), id);
            }
        });
    });
    if p.pose_or_anim.as_ref().is_some_and(|id| asset.clips.contains(id)) {
        ui.horizontal(|ui| {
            ui.label("Clip time (s)");
            let mut t = p.anim_time_sec.unwrap_or(0.0);
            ui.add(egui::DragValue::new(&mut t).speed(0.01).range(0.0..=3600.0));
            p.anim_time_sec = Some(t);
        });
    }
    ui.collapsing(format!("Material overrides ({}/{})", p.material_overrides.len(), asset.material_slots.len()), |ui| {
        for (slot, default) in &asset.material_slots {
            ui.horizontal(|ui| {
                let mut on = p.material_overrides.contains_key(slot);
                if ui.checkbox(&mut on, slot).changed() {
                    if on {
                        p.material_overrides.insert(slot.clone(), default.clone());
                    } else {
                        p.material_overrides.remove(slot);
                    }
                }
                if let Some(v) = p.material_overrides.get_mut(slot) {
                    hex_or_text(ui, v);
                }
            });
        }
    });
}

/// After an asset swap, drops the pose/clip and material overrides the new asset does not have.
fn retarget(p: &mut Placement, asset: Option<&ragatta_core::AssetDef>) {
    let Some(a) = asset else { return };
    if p.pose_or_anim.as_ref().is_some_and(|id| !a.poses.contains_key(id) && !a.clips.contains(id)) {
        (p.pose_or_anim, p.anim_time_sec) = (None, None);
    }
    p.material_overrides.retain(|slot, _| a.material_slots.contains_key(slot));
}

fn edit_light(ui: &mut egui::Ui, l: &mut LightDef) {
    egui::Grid::new("light").num_columns(2).show(ui, |ui| {
        ui.label("Kind");
        egui::ComboBox::from_id_salt("light_kind").selected_text(&l.kind).show_ui(ui, |ui| {
            for k in ["directional", "point"] {
                ui.selectable_value(&mut l.kind, k.to_owned(), k);
            }
        });
        ui.end_row();
        ui.label("Colour");
        hex_or_text(ui, &mut l.color_hex);
        ui.end_row();
        ui.label("Intensity");
        ui.add(egui::DragValue::new(&mut l.intensity).speed(0.05).range(0.0..=1000.0));
        ui.end_row();
        ui.label("Position");
        vec3(ui, &mut l.pos, 0.05);
        ui.end_row();
        ui.label("Target");
        vec3(ui, &mut l.target, 0.05);
        ui.end_row();
        ui.label("Shadows");
        ui.checkbox(&mut l.cast_shadow, "");
        ui.end_row();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retarget_drops_what_the_new_asset_lacks() {
        let asset: ragatta_core::AssetDef = serde_json::from_value(
            serde_json::json!({ "id": "A", "name": "a", "sourceUri": "x.glb", "clips": ["walk"], "materialSlots": { "Skin": "#FFFFFF" } }),
        )
        .unwrap();
        let mut p: Placement = serde_json::from_value(serde_json::json!({ "id": "p", "assetId": "A", "poseOrAnim": "sit", "animTimeSec": 1.0,
            "materialOverrides": { "Skin": "#000000", "Hair": "#111111" } }))
        .unwrap();
        retarget(&mut p, Some(&asset));
        assert_eq!((p.pose_or_anim.as_deref(), p.anim_time_sec), (None, None));
        assert_eq!(p.material_overrides.keys().collect::<Vec<_>>(), ["Skin"]);
        p.pose_or_anim = Some("walk".into());
        retarget(&mut p, Some(&asset));
        assert_eq!(p.pose_or_anim.as_deref(), Some("walk"), "a clip the asset has stays");
    }

    #[test]
    fn fresh_ids_skip_taken_ones() {
        let taken = ["pl_1", "pl_2"];
        assert_eq!(fresh_id("pl_", |id| taken.contains(&id)), "pl_3");
        assert_eq!(fresh_id("light_", |_| false), "light_1");
    }
}
