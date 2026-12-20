//! Viewport HUD: camera coordinates, zoom (focal length, field of view, distance), the ground point under the cursor,
//! and the session-only viewport toggles (axes, grid, loader blur). The axes and grid themselves are gizmos (`viewport_helpers`).

use crate::camera::SceneCamera;
use crate::dock::ViewportRect;
use crate::viewport::LiveScene;
use bevy::{prelude::*, window::PrimaryWindow};
use bevy_egui::egui;

/// Viewport toggles (session only, all on by default) and the readout text for this frame.
#[derive(Resource)]
pub struct Hud {
    pub(crate) tool: crate::manipulator::Tool,
    pub axes: bool,
    pub grid: bool,
    pub blur: bool,
    pub text: String,
    readout: String,
    last: Option<(u64, ragatta_core::CameraDef)>,
}

impl Default for Hud {
    fn default() -> Self {
        Self { tool: default(), axes: true, grid: true, blur: true, text: String::new(), readout: String::new(), last: None }
    }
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
    let f = |v: Vec3| format!("{:.2}, {:.2}, {:.2}", v.x, v.y, v.z);
    if hud.last.as_ref().is_none_or(|(revision, cam)| *revision != live.events.camera || cam != def) {
        hud.last = Some((live.events.camera, def.clone()));
        let (pos, target) = (Vec3::from(def.pos), Vec3::from(def.target));
        hud.readout = format!(
            "camera {}  ->  target {}\n{:.0} mm ({:.2}x of 50 mm)  fov {:.1}°  distance {:.2} m",
            f(pos),
            f(target),
            def.focal_length_mm,
            def.focal_length_mm / 50.0,
            def.vertical_fov_rad().to_degrees(),
            pos.distance(target)
        );
    }
    let mut text = hud.readout.clone();
    // Ground point (y = 0) under the cursor, while it is over the viewport.
    let cursor = window.cursor_position().filter(|c| rect.0.is_some_and(|r| r.contains(egui::pos2(c.x, c.y))));
    if let Some(ray) = cursor.and_then(|c| cam.viewport_to_world(gt, c).ok()) {
        let t = -ray.origin.y / ray.direction.y;
        if t.is_finite() && t > 0.0 {
            text += &format!("\ncursor on ground {}", f(ray.origin + *ray.direction * t));
        }
    }
    hud.text = text;
}

pub fn pressure(ui: &mut egui::Ui, rect: egui::Rect, level: ragatta_core::PressureLevel) {
    use egui::Color32;
    use ragatta_core::PressureLevel::*;
    let color = match level {
        Normal => Color32::LIGHT_GREEN,
        Soft => Color32::YELLOW,
        Hard => Color32::ORANGE,
        Emergency => Color32::LIGHT_RED,
    };
    let painter = ui.painter().with_clip_rect(rect);
    let text = painter.layout_no_wrap(format!("Pressure · {level:?}"), egui::FontId::proportional(13.0), color);
    let at = rect.left_top() + egui::vec2(10., 10.);
    painter.rect_filled(egui::Rect::from_min_size(at, text.size()).expand(5.), 3., Color32::from_black_alpha(210));
    painter.galley(at, text, color);
}

/// Draws the HUD inside the Viewport tab: the readout and the toggles.
pub fn draw(ui: &mut egui::Ui, rect: egui::Rect, hud: &mut Hud) {
    let painter = ui.painter().with_clip_rect(rect);
    let font = egui::FontId::monospace(12.0);
    let galley = painter.layout_no_wrap(hud.text.clone(), font, egui::Color32::from_gray(235));
    let at = rect.left_bottom() + egui::vec2(8.0, -8.0 - galley.size().y);
    painter.rect_filled(egui::Rect::from_min_size(at, galley.size()).expand(4.0), 3.0, egui::Color32::from_black_alpha(150));
    painter.galley(at, galley, egui::Color32::WHITE);
    let toggles = egui::Rect::from_min_size(rect.right_top() + egui::vec2(-118.0, 6.0), egui::vec2(112.0, 64.0));
    painter.rect_filled(toggles.expand(4.0), 3.0, egui::Color32::from_black_alpha(150));
    ui.scope_builder(egui::UiBuilder::new().max_rect(toggles), |ui| {
        ui.visuals_mut().override_text_color = Some(egui::Color32::from_gray(235));
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.checkbox(&mut hud.axes, "Axes");
        ui.checkbox(&mut hud.grid, "Grid");
        ui.checkbox(&mut hud.blur, "Loader blur");
    });
}
