//! Inspector for several selected placements: each field shows the shared value, or "mixed" when they differ.
//! Editing a field sets it to the same value on every selected placement; "Move by" applies a relative offset instead.
//! Apply and Move each send one `Diff::Batch`, so they are one undo step.

use crate::scene::{ScenePanel, Sel};
use crate::viewport::LiveScene;
use bevy_egui::egui;
use ragatta_core::{Diff, Placement, SceneDoc};

/// Edits not applied yet; `None` leaves that field as each placement has it.
#[derive(Default)]
pub struct MultiEdit {
    pos: [Option<f32>; 3],
    /// Degrees, as shown (stored as radians).
    rot: [Option<f32>; 3],
    scale: [Option<f32>; 3],
    visible: Option<bool>,
    by: [f32; 3],
}

impl MultiEdit {
    pub(crate) fn pending(&self) -> bool {
        self.touched() || self.by != [0.; 3]
    }

    fn touched(&self) -> bool {
        self.pos.iter().chain(&self.rot).chain(&self.scale).any(Option::is_some) || self.visible.is_some()
    }

    /// `p` with the edited fields set.
    fn applied(&self, p: &Placement) -> Placement {
        let mut p = p.clone();
        for i in 0..3 {
            p.transform.pos[i] = self.pos[i].unwrap_or(p.transform.pos[i]);
            p.transform.rot[i] = self.rot[i].map_or(p.transform.rot[i], f32::to_radians);
            p.transform.scale[i] = self.scale[i].unwrap_or(p.transform.scale[i]);
        }
        p.visible = self.visible.unwrap_or(p.visible);
        p
    }
}

/// The value all placements share, or `None` when they differ.
fn shared<T: PartialEq + Copy>(ps: &[&Placement], get: impl Fn(&Placement) -> T) -> Option<T> {
    let first = get(ps.first()?);
    ps.iter().all(|p| get(p) == first).then_some(first)
}

fn component(ui: &mut egui::Ui, slot: &mut Option<f32>, shared: Option<f32>, speed: f32) {
    let mixed = slot.is_none() && shared.is_none();
    let mut v = slot.or(shared).unwrap_or(0.0);
    let formatter = move |n: f64, _: std::ops::RangeInclusive<usize>| if mixed { "mixed".to_owned() } else { format!("{n:.3}") };
    if ui.add(egui::DragValue::new(&mut v).speed(speed).custom_formatter(formatter)).changed() {
        *slot = Some(v);
    }
}

fn row(ui: &mut egui::Ui, label: &str, slots: &mut [Option<f32>; 3], shared: [Option<f32>; 3], speed: f32) {
    ui.label(label);
    ui.horizontal(|ui| {
        for i in 0..3 {
            component(ui, &mut slots[i], shared[i], speed);
        }
    });
    ui.end_row();
}

/// World offset `by` applied to a placement, expressed in its group's space when it has one.
fn moved(scene: &SceneDoc, p: &Placement, by: [f32; 3]) -> Placement {
    let mut world = scene.world_transform(&p.id).unwrap_or_else(|| p.transform.clone());
    (0..3).for_each(|i| world.pos[i] += by[i]);
    let mut p = p.clone();
    // Only the position changes: rotation and scale stay exactly as they were, not re-derived through the group.
    p.transform.pos = match p.group.as_ref().and_then(|g| scene.groups.get(g)) {
        Some(g) => g.transform.local_of(&world).pos,
        None => world.pos,
    };
    p
}

impl ScenePanel {
    /// The "Move by" offset as it stands (test hook).
    pub fn move_by(&self) -> [f32; 3] {
        self.multi.by
    }

    /// Pre-fills the "Move by" offset (what typing into its fields does).
    pub fn set_move_by(&mut self, by: [f32; 3]) {
        self.multi.by = by;
    }

    pub(crate) fn multi_inspector_ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        let Some(scene) = live.state.active_scene().cloned() else { return };
        let chosen: Vec<&Placement> = self
            .selection
            .iter()
            .filter_map(|s| match s {
                Sel::Placement(id) => scene.placements.get(id),
                _ => None,
            })
            .collect();
        if self.stale {
            ui.strong("Stale selection — check live values before reapplying.");
            if ui.button("Revert selection edits").clicked() {
                self.set_selection(live, self.selection.iter().filter(|s| s.exists_in(&scene)).cloned().collect());
                return;
            }
            if self.selection.iter().any(|s| !s.exists_in(&scene)) {
                return;
            }
        }
        ui.strong(format!("{} items selected", self.selection.len()));
        if chosen.is_empty() {
            ui.weak("Select placements to edit them together.");
            return;
        }
        if chosen.len() < self.selection.len() {
            ui.weak(format!("Editing the {} placements; lights and groups are left as they are.", chosen.len()));
        }
        let sid = scene.id.clone();
        let upsert =
            |ps: Vec<Placement>| Diff::Batch { diffs: ps.into_iter().map(|placement| Diff::UpsertPlacement { scene_id: sid.clone(), placement }).collect() };
        ui.add_enabled_ui(live.can_edit(), |ui| {
            ui.horizontal(|ui| {
                let positions: Vec<_> = chosen.iter().map(|p| scene.world_transform(&p.id).unwrap().pos).collect();
                for (axis, label) in ["Align X", "Align Y", "Align Z"].iter().enumerate() {
                    if ui.add_enabled(!self.stale && !self.multi.pending(), egui::Button::new(*label)).clicked() {
                        let aligned = crate::prefs::align_positions(&positions, axis);
                        let ps = chosen
                            .iter()
                            .zip(positions.iter().zip(aligned))
                            .map(|(p, (old, new))| moved(&scene, p, std::array::from_fn(|i| new[i] - old[i])))
                            .collect();
                        if let Err(e) = live.dispatch(upsert(ps)) {
                            live.error = Some(e);
                        }
                    }
                }
            });
            let m = &mut self.multi;
            let sh = |get: &dyn Fn(&Placement) -> f32| shared(&chosen, get);
            egui::Grid::new("multi").num_columns(2).show(ui, |ui| {
                row(ui, "Position (m)", &mut m.pos, std::array::from_fn(|i| sh(&|p| p.transform.pos[i])), 0.01);
                row(ui, "Rotation (°)", &mut m.rot, std::array::from_fn(|i| sh(&|p| p.transform.rot[i].to_degrees())), 0.5);
                row(ui, "Scale", &mut m.scale, std::array::from_fn(|i| sh(&|p| p.transform.scale[i])), 0.01);
                ui.label("Visible");
                let all = shared(&chosen, |p| p.visible);
                let mut v = m.visible.or(all).unwrap_or(false);
                if ui.add(egui::Checkbox::new(&mut v, "").indeterminate(m.visible.is_none() && all.is_none())).changed() {
                    m.visible = Some(v);
                }
                ui.end_row();
            });
            let touched = m.touched();
            ui.horizontal(|ui| {
                let apply = ui.add_enabled(touched, egui::Button::new(if self.stale { "Reapply to all" } else { "Apply to all" })).clicked();
                let revert = ui.add_enabled(touched, egui::Button::new("Revert")).clicked();
                if revert {
                    self.multi = MultiEdit { by: self.multi.by, ..Default::default() };
                    if !self.multi.pending() {
                        self.accept_multi_values(live);
                    }
                }
                if apply {
                    let edited: Vec<Placement> = chosen.iter().map(|p| self.multi.applied(p)).collect();
                    if self.run(live, "Applied", upsert(edited)) {
                        self.accept_multi_values(live);
                        self.multi = MultiEdit { by: self.multi.by, ..Default::default() };
                    }
                }
            });
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Move by (m)");
            for c in &mut self.multi.by {
                ui.add(egui::DragValue::new(c).speed(0.05).max_decimals(3));
            }
            if ui.add_enabled(live.can_edit() && self.multi.by != [0.0; 3], egui::Button::new("Move")).clicked() {
                let by = self.multi.by;
                let edited: Vec<Placement> = chosen.iter().map(|p| moved(&scene, p, by)).collect();
                if self.run(live, "Moved", upsert(edited)) {
                    self.accept_multi_values(live);
                    self.multi.by = [0.0; 3];
                }
            }
        });
    }
}
