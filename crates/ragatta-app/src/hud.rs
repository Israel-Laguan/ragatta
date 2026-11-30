//! Viewport HUD: camera coordinates, zoom (focal length, field of view, distance), the ground point under the cursor,
//! and toggleable world origin + axes. Drawn with egui over the viewport, so no Bevy gizmo feature (a full Bevy rebuild).

use crate::camera::SceneCamera;
use crate::dock::ViewportRect;
use crate::viewport::LiveScene;
use bevy::{prelude::*, window::PrimaryWindow};
use bevy_egui::egui;

/// Axis colours: X red, Y green, Z blue.
const AXES: [(Vec3, egui::Color32); 3] =
    [(Vec3::X, egui::Color32::from_rgb(230, 70, 70)), (Vec3::Y, egui::Color32::from_rgb(90, 200, 90)), (Vec3::Z, egui::Color32::from_rgb(80, 140, 240))];
/// Faint axis lines reach this far each way; the bright part is the first metre on the positive side.
const AXIS_REACH_M: f32 = 50.0;
/// Segments are clipped this far in front of the eye (the scene camera's near plane is 0.05 m).
const CLIP_NEAR_M: f32 = 0.06;

#[derive(Resource)]
pub struct Hud {
    /// The origin + axes toggle (the checkbox in the viewport corner).
    pub axes: bool,
    /// Screen-space segments (window logical px = egui points) for this frame.
    pub lines: Vec<(egui::Pos2, egui::Pos2, egui::Stroke)>,
    pub origin: Option<egui::Pos2>,
    pub text: String,
}

impl Default for Hud {
    fn default() -> Self {
        Self { axes: true, lines: vec![], origin: None, text: String::new() }
    }
}

/// The part of segment `a`-`b` in front of the eye, given each end's view-space z (forward is -z); `None` if all behind.
pub fn clip_to_near(a: Vec3, za: f32, b: Vec3, zb: f32) -> Option<(Vec3, Vec3)> {
    let near = -CLIP_NEAR_M;
    let at = |p: Vec3, zp: f32, q: Vec3, zq: f32| if zp <= near { p } else { p + (q - p) * ((near - zp) / (zq - zp)) };
    (za <= near || zb <= near).then(|| (at(a, za, b, zb), at(b, zb, a, za)))
}

pub fn compute(
    rect: Res<ViewportRect>,
    live: Res<LiveScene>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<SceneCamera>>,
    mut hud: ResMut<Hud>,
) {
    let (cam, gt) = *camera;
    let def = &live.state.active_camera;
    let (pos, target) = (Vec3::from(def.pos), Vec3::from(def.target));
    let f = |v: Vec3| format!("{:.2}, {:.2}, {:.2}", v.x, v.y, v.z);
    let mut text = format!(
        "camera {}  ->  target {}\n{:.0} mm ({:.2}x of 50 mm)  fov {:.1}°  distance {:.2} m",
        f(pos),
        f(target),
        def.focal_length_mm,
        def.focal_length_mm / 50.0,
        def.vertical_fov_rad().to_degrees(),
        pos.distance(target)
    );
    // Ground point (y = 0) under the cursor, while it is over the viewport.
    let cursor = window.cursor_position().filter(|c| rect.0.is_some_and(|r| r.contains(egui::pos2(c.x, c.y))));
    if let Some(ray) = cursor.and_then(|c| cam.viewport_to_world(gt, c).ok()) {
        let t = -ray.origin.y / ray.direction.y;
        if t.is_finite() && t > 0.0 {
            text += &format!("\ncursor on ground {}", f(ray.origin + *ray.direction * t));
        }
    }
    hud.text = text;
    hud.lines.clear();
    hud.origin = None;
    if !hud.axes || rect.0.is_none() {
        return;
    }
    let view = gt.affine().inverse();
    let screen = |p: Vec3| cam.world_to_viewport(gt, p).ok().map(|v| egui::pos2(v.x, v.y));
    let mut segment = |a: Vec3, b: Vec3, stroke: egui::Stroke| {
        let clipped = clip_to_near(a, view.transform_point3(a).z, b, view.transform_point3(b).z);
        if let Some((sa, sb)) = clipped.and_then(|(a, b)| screen(a).zip(screen(b))) {
            hud.lines.push((sa, sb, stroke));
        }
    };
    for (dir, color) in AXES {
        segment(-dir * AXIS_REACH_M, dir * AXIS_REACH_M, egui::Stroke::new(1.0, color.gamma_multiply(0.45)));
        segment(Vec3::ZERO, dir, egui::Stroke::new(3.0, color));
    }
    hud.origin = screen(Vec3::ZERO);
}

/// Draws the HUD inside the Viewport tab: axes and origin (clipped to the tab), the readout, and the axes toggle.
pub fn draw(ui: &mut egui::Ui, rect: egui::Rect, hud: &mut Hud) {
    let painter = ui.painter().with_clip_rect(rect);
    for (a, b, stroke) in &hud.lines {
        painter.line_segment([*a, *b], *stroke);
    }
    if let Some(o) = hud.origin {
        painter.circle(o, 4.0, egui::Color32::WHITE, egui::Stroke::new(1.0, egui::Color32::BLACK));
    }
    let font = egui::FontId::monospace(12.0);
    let galley = painter.layout_no_wrap(hud.text.clone(), font, egui::Color32::from_gray(235));
    let at = rect.left_bottom() + egui::vec2(8.0, -8.0 - galley.size().y);
    painter.rect_filled(egui::Rect::from_min_size(at, galley.size()).expand(4.0), 3.0, egui::Color32::from_black_alpha(150));
    painter.galley(at, galley, egui::Color32::WHITE);
    let toggle = egui::Rect::from_min_size(rect.right_top() + egui::vec2(-80.0, 6.0), egui::vec2(74.0, 20.0));
    painter.rect_filled(toggle.expand(2.0), 3.0, egui::Color32::from_black_alpha(150));
    ui.scope(|ui| {
        ui.visuals_mut().override_text_color = Some(egui::Color32::from_gray(235));
        ui.put(toggle, egui::Checkbox::new(&mut hud.axes, "Axes"));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_keeps_front_segments_and_cuts_ones_that_cross_the_eye() {
        let (a, b) = (Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 0.0, -5.0));
        assert_eq!(clip_to_near(a, -1.0, b, -5.0), Some((a, b)), "fully in front: unchanged");
        assert_eq!(clip_to_near(a, 1.0, b, 1.0), None, "fully behind: dropped");
        let (front, behind) = (Vec3::new(0.0, 0.0, -2.0), Vec3::new(0.0, 0.0, 2.0));
        let (p, q) = clip_to_near(behind, 2.0, front, -2.0).unwrap();
        assert!((p.z + CLIP_NEAR_M).abs() < 1e-6 && q == front, "the behind end moves to the near plane: {p:?}");
    }
}
