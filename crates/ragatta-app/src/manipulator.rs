//! Screen-space handles for the base placement transforms.
use crate::{scene::Sel, viewport::LiveScene};
use bevy::prelude::*;
use bevy_egui::egui::{self, Color32, Pos2, Rect};
use ragatta_core::{Diff, Transform3D};

#[derive(Default)]
pub(crate) struct Tool {
    mode: usize,
    local: bool,
    pub dragging: bool,
    drag_origin: Option<Pos2>,
}
fn rotation(t: &Transform3D) -> Quat {
    let [x, y, z] = t.rot;
    Quat::from_euler(EulerRot::XYZ, x, y, z)
}
impl Tool {
    pub fn draw(&mut self, ui: &mut egui::Ui, rect: Rect, live: &mut LiveScene, selection: &[Sel], snap: Option<f32>) {
        self.dragging = false;
        if !live.can_edit() {
            return;
        }
        let Some(scene) = live.state.active_scene() else { return };
        let targets: Vec<_> = selection
            .iter()
            .filter_map(|s| match s {
                Sel::Placement(id) => Some((id, scene.world_transform(id)?)),
                _ => None,
            })
            .collect();
        let Some((_, first)) = targets.first() else { return };
        let center = targets.iter().map(|(_, t)| Vec3::from(t.pos)).sum::<Vec3>() / targets.len() as f32;
        let project = |p: Vec3| {
            ragatta_capture::frame::project(&live.state.active_camera, rect.width() as u32, rect.height() as u32, p.to_array())
                .map(|[x, y]| rect.min + egui::vec2(x * rect.width(), y * rect.height()))
        };
        let Some(origin) = project(center) else { return };
        let mut bar = rect.left_bottom() + egui::vec2(8., -34.);
        for (i, label) in ["Move", "Rotate", "Scale", if self.local { "Local" } else { "World" }].into_iter().enumerate() {
            if ui.put(Rect::from_min_size(bar, egui::vec2(62., 24.)), egui::Button::new(label).selected(i == self.mode)).clicked() {
                if i == 3 { self.local = !self.local } else { self.mode = i }
            }
            bar.x += 64.;
        }
        let mut commit = None;
        for (i, color) in [Color32::LIGHT_RED, Color32::LIGHT_GREEN, Color32::LIGHT_BLUE].into_iter().enumerate() {
            let mut axis = Vec3::AXES[i];
            if self.local || self.mode == 2 {
                axis = rotation(first) * axis;
            }
            let Some(to) = project(center + axis * 0.1) else { continue };
            let dir = if to.distance(origin) < 0.01 { egui::vec2(-0.7, 0.7) } else { (to - origin).normalized() };
            let tip = origin + dir * 68.;
            let r = ui.interact(Rect::from_center_size(tip, egui::Vec2::splat(21.)), ui.id().with(("axis", i)), egui::Sense::drag());
            ui.painter().line_segment([origin, tip], (2., color));
            ui.painter().circle_filled(tip, 9., color);
            ui.painter().text(tip, egui::Align2::CENTER_CENTER, ["X", "Y", "Z"][i], egui::FontId::proportional(12.), Color32::BLACK);
            if r.drag_started() {
                self.drag_origin = ui.input(|input| input.pointer.press_origin());
            }
            if !r.dragged() && !r.drag_stopped() {
                continue;
            }
            self.dragging = true;
            if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                self.drag_origin = None;
            }
            let Some(start) = self.drag_origin else { continue };
            if r.drag_stopped() {
                self.drag_origin = None;
            }
            let Some(pointer) = ui.input(|input| input.pointer.interact_pos()) else { continue };
            let pixels = (pointer - start).dot(dir);
            let amount = match self.mode {
                0 => pixels * 0.1 / to.distance(origin).max(2.),
                1 => pixels.to_radians(),
                _ => (1. + pixels / 100.).max(0.01),
            };
            let mut diffs = vec![];
            for (id, t) in &targets {
                let mut world = t.clone();
                match self.mode {
                    0 => {
                        world.pos = (Vec3::from(t.pos) + axis * amount).to_array();
                        if let Some(step) = snap {
                            world.pos = crate::prefs::snap_position(world.pos, step);
                        }
                    }
                    1 => {
                        let q = Quat::from_axis_angle(axis, amount);
                        world.pos = (center + q * (Vec3::from(t.pos) - center)).to_array();
                        let (x, y, z) = (q * rotation(t)).to_euler(EulerRot::XYZ);
                        world.rot = [x, y, z];
                    }
                    _ => world.scale[i] *= amount,
                }
                if let Some(point) = project(world.pos.into()) {
                    ui.painter().circle_stroke(point, 12., (2., color));
                }
                let transform =
                    scene.placements[*id].group.as_ref().and_then(|g| scene.groups.get(g)).map_or_else(|| world.clone(), |g| g.transform.local_of(&world));
                diffs.push(Diff::UpdateTransform { scene_id: scene.id.clone(), placement_id: (*id).clone(), transform });
            }
            ui.painter().text(Pos2::new(tip.x, tip.y + 20.), egui::Align2::CENTER_CENTER, format!("{amount:.3}"), egui::FontId::monospace(14.), color);
            if r.drag_stopped() {
                commit = Some(Diff::Batch { diffs })
            }
        }
        if let Some(diff) = commit
            && let Err(e) = live.dispatch(diff)
        {
            live.error = Some(e);
        }
    }
}
