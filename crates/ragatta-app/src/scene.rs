//! Scene Compositor state: the selection (one or many placements, lights and groups) and the single-item Inspector.
//! The Outliner lives in `outliner.rs`, the multi-edit Inspector in `inspector_multi.rs`.
//! Inspector edits go to a draft; Apply dispatches one `UpsertPlacement` / `UpsertLight` / `UpsertGroup` through the bus.

use crate::assets::{hex_or_text, vec3};
use crate::inspector_multi::MultiEdit;
use crate::viewport::LiveScene;
use bevy::prelude::*;
use bevy_egui::egui;
use ragatta_core::{Diff, GroupDef, LightDef, Placement, SceneDoc};

#[derive(Clone, PartialEq, Debug)]
pub enum Sel {
    Placement(String),
    Light(String),
    Group(String),
}

impl Sel {
    pub(crate) fn exists_in(&self, scene: &SceneDoc) -> bool {
        match self {
            Sel::Placement(id) => scene.placements.contains_key(id),
            Sel::Light(id) => scene.lights.contains_key(id),
            Sel::Group(id) => scene.groups.contains_key(id),
        }
    }
}

#[derive(Clone, PartialEq)]
// One draft lives at a time, so the size gap costs nothing worth a Box.
#[allow(clippy::large_enum_variant)]
enum Draft {
    Placement(Placement),
    Light(LightDef),
    Group(GroupDef),
}

#[derive(Resource, Default)]
pub struct ScenePanel {
    pub(crate) selection: Vec<Sel>,
    /// Where a Shift+click range starts.
    anchor: Option<Sel>,
    /// The editable copy of the selected item; only with exactly one item selected.
    draft: Option<Draft>,
    /// The scene the selection, draft and pending delete question belong to.
    loads: u64,
    revision: u64,
    pub(crate) stale: bool,
    multi_origin: Vec<Placement>,
    /// The active scene when the selection was made: Undo of an Open swaps scenes without a load.
    scene_id: Option<String>,
    /// What the draft was copied from: a clean draft (equal to this) follows the scene, e.g. after Undo.
    origin: Option<Draft>,
    pub(crate) multi: MultiEdit,
    pub(crate) add_asset: String,
    pub(crate) clone_gate: Option<(ragatta_core::ResourceSnapshot, Result<(), String>)>,
    pub(crate) status: String,
    /// The "delete group: with contents or ungroup?" question is open.
    pub(crate) confirm_delete: Option<Vec<Sel>>,
    /// Set when something gets selected: the dock brings the Inspector tab to the front.
    pub focus_inspector: bool,
}

/// `prefix` plus the first number not already used by `taken`.
pub(crate) fn fresh_id(prefix: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..).map(|n| format!("{prefix}{n}")).find(|id| !taken(id)).expect("unbounded")
}

impl ScenePanel {
    pub fn selection_len(&self) -> usize {
        self.selection.len()
    }

    pub fn has_selection(&self) -> bool {
        !self.selection.is_empty()
    }

    pub fn deselect(&mut self) {
        self.clone_gate = None;
        (self.selection, self.anchor, self.draft, self.confirm_delete) = (vec![], None, None, None);
        self.stale = false;
        self.multi_origin.clear();
        self.multi = MultiEdit::default();
    }

    /// Replaces the selection; one item also gets an editable draft.
    pub(crate) fn set_selection(&mut self, live: &LiveScene, selection: Vec<Sel>) {
        let scene = live.state.active_scene();
        self.draft = match (selection.as_slice(), scene) {
            ([Sel::Placement(id)], Some(s)) => s.placements.get(id).cloned().map(Draft::Placement),
            ([Sel::Light(id)], Some(s)) => s.lights.get(id).cloned().map(Draft::Light),
            ([Sel::Group(id)], Some(s)) => s.groups.get(id).cloned().map(Draft::Group),
            _ => None,
        };
        self.stale = false;
        self.multi = MultiEdit::default();
        (self.loads, self.scene_id) = (live.loads, live.state.active_scene_id.clone());
        self.origin = self.draft.clone();
        self.focus_inspector |= !selection.is_empty();
        // A selection set by an action (clone, ungroup, ...) restarts Shift ranges from its last row.
        self.anchor = selection.last().cloned();
        self.clone_gate = None;
        self.selection = selection;
        self.multi_origin = self.selected_placements(live);
    }

    pub(crate) fn accept_multi_values(&mut self, live: &LiveScene) {
        self.multi_origin = self.selected_placements(live);
        self.stale = false;
    }

    fn selected_placements(&self, live: &LiveScene) -> Vec<Placement> {
        if self.selection.len() < 2 {
            return vec![];
        }
        self.selection
            .iter()
            .filter_map(|s| match s {
                Sel::Placement(id) => live.state.active_scene()?.placements.get(id).cloned(),
                _ => None,
            })
            .collect()
    }

    /// Undo/redo can remove what is selected; drop it (and its stale draft).
    pub(crate) fn prune_selection(&mut self, live: &mut LiveScene) {
        let revision = live.events.drain();
        if self.revision == revision {
            return;
        }
        self.revision = revision;
        self.clone_gate = None;
        // A different scene was opened: ids may repeat there, but the draft and pending edits are the old scene's.
        if self.loads != live.loads || self.scene_id != live.state.active_scene_id {
            self.deselect();
            (self.loads, self.scene_id) = (live.loads, live.state.active_scene_id.clone());
            return;
        }
        let Some(scene) = live.state.active_scene() else { return };
        let current = match self.selection.as_slice() {
            [Sel::Placement(id)] => scene.placements.get(id).cloned().map(Draft::Placement),
            [Sel::Light(id)] => scene.lights.get(id).cloned().map(Draft::Light),
            [Sel::Group(id)] => scene.groups.get(id).cloned().map(Draft::Group),
            _ => None,
        };
        // Undo/redo changed the selected item under a clean draft: show it (an edited draft is kept).
        if current.is_some() && current != self.origin && self.draft == self.origin {
            self.draft = current.clone();
            self.origin = current.clone();
        }
        self.stale = self.draft != self.origin && current != self.origin;
        if self.stale {
            return;
        }
        let selected = self.selected_placements(live);
        if self.selection.len() > 1 && self.multi.pending() {
            self.stale = self.multi_origin != selected || self.selection.iter().any(|s| !s.exists_in(scene));
            return;
        }
        self.multi_origin = selected;
        let kept: Vec<Sel> = self.selection.iter().filter(|s| s.exists_in(scene)).cloned().collect();
        if kept.len() != self.selection.len() {
            let focus = self.focus_inspector;
            self.set_selection(live, kept);
            self.focus_inspector = focus;
        }
    }

    /// The Outliner's visibility checkbox changed `sel` live: keep the open draft in step so Apply does not undo it.
    pub(crate) fn sync_draft_visible(&mut self, sel: &Sel, visible: bool) {
        match (&mut self.draft, sel) {
            (Some(Draft::Placement(p)), Sel::Placement(id)) if &p.id == id => p.visible = visible,
            (Some(Draft::Group(g)), Sel::Group(id)) if &g.id == id => g.visible = visible,
            _ => return,
        }
        // The scene changed the same field, so a clean draft stays clean.
        match (&mut self.origin, sel) {
            (Some(Draft::Placement(p)), Sel::Placement(id)) if &p.id == id => p.visible = visible,
            (Some(Draft::Group(g)), Sel::Group(id)) if &g.id == id => g.visible = visible,
            _ => {}
        }
    }

    pub(crate) fn select(&mut self, live: &LiveScene, sel: Sel) {
        self.set_selection(live, vec![sel]);
    }

    /// A click on a row: plain selects it alone, Ctrl toggles it, Shift selects the range from the last plain/Ctrl click.
    /// `order` is the rows as shown, top to bottom.
    pub(crate) fn click(&mut self, live: &LiveScene, sel: Sel, mods: egui::Modifiers, order: &[Sel]) {
        let pos = |s: &Sel| order.iter().position(|o| o == s);
        if mods.command || mods.ctrl {
            let mut next = self.selection.clone();
            match next.iter().position(|s| *s == sel) {
                Some(i) => drop(next.remove(i)),
                None => next.push(sel.clone()),
            }
            self.set_selection(live, next);
            self.anchor = Some(sel);
        } else if let (true, Some(a), Some(b)) = (mods.shift, self.anchor.as_ref().and_then(pos), pos(&sel)) {
            let anchor = self.anchor.clone();
            self.set_selection(live, order[a.min(b)..=a.max(b)].to_vec());
            self.anchor = anchor; // a range keeps its start for the next Shift+click
        } else {
            self.select(live, sel);
        }
    }

    /// Dispatches and reports; true on success, so selection only follows edits that happened.
    pub(crate) fn run(&mut self, live: &mut LiveScene, ok: &str, diff: Diff) -> bool {
        let r = live.dispatch(diff);
        self.status = r.as_ref().map_or_else(|e| format!("Error: {e}"), |()| ok.to_owned());
        r.is_ok()
    }

    pub fn inspector_ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        self.inspector_ui_with_snap(ui, live, None);
    }

    pub fn inspector_ui_with_snap(&mut self, ui: &mut egui::Ui, live: &mut LiveScene, grid_snap_m: Option<f32>) {
        self.prune_selection(live);
        if self.selection.len() > 1 {
            return self.multi_inspector_ui(ui, live);
        }
        let Some(sid) = live.state.active_scene_id.clone() else { return };
        let (Some(sel), Some(draft)) = (self.selection.first().cloned(), self.draft.as_ref()) else { return };
        if self.stale {
            ui.strong("Stale draft — live item changed or was removed. Revert or reapply your edits.");
        }
        let exists = live.state.active_scene().is_some_and(|s| sel.exists_in(s));
        let modified = self.stale
            || match (draft, live.state.active_scene()) {
                (Draft::Placement(p), Some(s)) => s.placements.get(&p.id) != Some(p),
                (Draft::Light(l), Some(s)) => s.lights.get(&l.id) != Some(l),
                (Draft::Group(g), Some(s)) => s.groups.get(&g.id) != Some(g),
                _ => false,
            };
        ui.add_enabled_ui(live.can_edit(), |ui| {
            ui.horizontal(|ui| {
                ui.strong(match &sel {
                    Sel::Placement(id) => format!("Placement {id}"),
                    Sel::Light(id) => format!("Light {id}"),
                    Sel::Group(id) => format!("Group {id}"),
                });
                let diff = match self.draft.as_ref() {
                    Some(Draft::Placement(p)) => Diff::UpsertPlacement { scene_id: sid.clone(), placement: p.clone() },
                    Some(Draft::Light(l)) => Diff::UpsertLight { scene_id: sid.clone(), light: l.clone() },
                    Some(Draft::Group(g)) => Diff::UpsertGroup { scene_id: sid.clone(), group: g.clone() },
                    None => return,
                };
                let gate = if modified && exists { live.gate(&diff) } else { Err("No applicable changes".into()) };
                if crate::pressure::button(ui, if self.stale { "Reapply" } else { "Apply" }, gate).clicked() && self.run(live, "Applied", diff) {
                    self.origin = self.draft.clone();
                }
                if ui.add_enabled(modified, egui::Button::new("Revert")).clicked() {
                    if exists {
                        self.select(live, sel.clone());
                    } else {
                        self.deselect();
                    }
                }
            });
            let (library, scene) = (&live.state.library, live.state.active_scene());
            egui::ScrollArea::vertical().show(ui, |ui| match self.draft.as_mut() {
                Some(Draft::Placement(p)) => {
                    let mut chars = live.state.characters.clone();
                    if let Some(scene) = scene {
                        chars.extend(scene.character_overrides.clone());
                    }
                    if !chars.is_empty() {
                        egui::ComboBox::from_label("Character").selected_text(p.character_id.as_deref().unwrap_or("Base asset")).show_ui(ui, |ui| {
                            ui.selectable_value(&mut p.character_id, None, "Base asset");
                            for (id, c) in chars {
                                if ui.selectable_value(&mut p.character_id, Some(id.clone()), id).clicked() && p.asset_id != c.asset_id {
                                    p.asset_id = c.asset_id;
                                    retarget(p, library.get(&p.asset_id), scene);
                                }
                            }
                        });
                    }
                    edit_placement(ui, p, library, scene, grid_snap_m)
                }
                Some(Draft::Light(l)) => edit_light(ui, l),
                Some(Draft::Group(g)) => edit_group(ui, g),
                None => {}
            });
        });
    }
}

fn edit_group(ui: &mut egui::Ui, g: &mut GroupDef) {
    egui::Grid::new("group").num_columns(2).show(ui, |ui| {
        ui.label("Name");
        ui.text_edit_singleline(&mut g.name);
        ui.end_row();
        ui.label("Position (m)");
        vec3(ui, &mut g.transform.pos, 0.01);
        ui.end_row();
        ui.label("Rotation (°)");
        let shown = g.transform.rot.map(f32::to_degrees);
        let mut deg = shown;
        vec3(ui, &mut deg, 0.5);
        if deg != shown {
            // Only on an edit: the radians-degrees round trip would otherwise change bits and mark the draft modified.
            g.transform.rot = deg.map(f32::to_radians);
        }
        ui.end_row();
        ui.label("Scale");
        vec3(ui, &mut g.transform.scale, 0.01);
        ui.end_row();
        ui.label("Visible");
        ui.checkbox(&mut g.visible, "");
        ui.end_row();
    });
    ui.weak("Members keep their own transform, relative to the group.");
}

fn edit_placement(
    ui: &mut egui::Ui,
    p: &mut Placement,
    library: &std::collections::BTreeMap<String, ragatta_core::AssetDef>,
    scene: Option<&SceneDoc>,
    grid_snap_m: Option<f32>,
) {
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
            p.character_id = None;
            // A name still showing the old asset's name follows the swap; a custom name stays.
            if library.get(&before).is_some_and(|old| old.name == p.name) {
                p.name = library.get(&p.asset_id).map(|a| a.name.clone()).unwrap_or_default();
            }
            retarget(p, library.get(&p.asset_id), scene);
        }
        ui.end_row();
        ui.label("Position (m)");
        ui.horizontal(|ui| {
            vec3(ui, &mut p.transform.pos, 0.01);
            if let Some(step) = grid_snap_m.filter(|step| step.is_finite() && *step > 0.0)
                && ui.small_button("Snap").on_hover_text(format!("Snap X/Z to {step} m")).clicked()
            {
                p.transform.pos = crate::prefs::snap_position(p.transform.pos, step);
            }
        });
        ui.end_row();
        // Stored as Euler XYZ radians; edited in degrees.
        ui.label("Rotation (°)");
        let shown = p.transform.rot.map(f32::to_degrees);
        let mut deg = shown;
        vec3(ui, &mut deg, 0.5);
        if deg != shown {
            // Only on an edit: the radians-degrees round trip would otherwise change bits and mark the draft modified.
            p.transform.rot = deg.map(f32::to_radians);
        }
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
            for id in selectable(asset, scene) {
                ui.selectable_value(&mut p.pose_or_anim, Some(id.clone()), id);
            }
        });
    });
    if p.pose_or_anim.as_ref().is_some_and(|id| scene.map_or_else(|| asset.plays_clip(id), |s| s.plays_clip(asset, id))) {
        ui.horizontal(|ui| {
            ui.label("Clip time (s)");
            let mut t = p.anim_time_sec.unwrap_or(0.0);
            // Write only on an edit, so showing the field does not dirty a draft whose time is unset.
            if ui
                .add(egui::DragValue::new(&mut t).speed(0.01).range(-3600.0..=3600.0))
                .on_hover_text("wraps modulo the clip length; negative seeks back")
                .changed()
            {
                p.anim_time_sec = Some(t);
            }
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

/// Library poses, the scene's own poses (T-065), then clips.
fn selectable<'a>(asset: &'a ragatta_core::AssetDef, scene: Option<&'a SceneDoc>) -> Box<dyn Iterator<Item = &'a String> + 'a> {
    match scene {
        Some(s) => Box::new(s.pose_ids(asset)),
        None => Box::new(asset.poses.keys().chain(&asset.clips)),
    }
}

/// After an asset swap, drops the pose/clip and material overrides the new asset does not have.
fn retarget(p: &mut Placement, asset: Option<&ragatta_core::AssetDef>, scene: Option<&SceneDoc>) {
    let Some(a) = asset else { return };
    if p.pose_or_anim.as_ref().is_some_and(|id| !selectable(a, scene).any(|s| s == id)) {
        (p.pose_or_anim, p.anim_time_sec) = (None, None);
    }
    p.material_overrides.retain(|slot, _| a.material_slots.contains_key(slot));
    // Assembly choices name slots of the old asset: keep them only if the new asset's assembly still offers every one.
    if scene.is_none_or(|s| ragatta_core::assembly::validate_choices(s, a, &p.assembly_choices).is_err()) {
        p.assembly_choices.clear();
    }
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
        retarget(&mut p, Some(&asset), None);
        assert_eq!((p.pose_or_anim.as_deref(), p.anim_time_sec), (None, None));
        assert_eq!(p.material_overrides.keys().collect::<Vec<_>>(), ["Skin"]);
        p.pose_or_anim = Some("walk".into());
        retarget(&mut p, Some(&asset), None);
        assert_eq!(p.pose_or_anim.as_deref(), Some("walk"), "a clip the asset has stays");
    }

    #[test]
    fn fresh_ids_skip_taken_ones() {
        let taken = ["pl_1", "pl_2"];
        assert_eq!(fresh_id("pl_", |id| taken.contains(&id)), "pl_3");
        assert_eq!(fresh_id("light_", |_| false), "light_1");
    }
}
