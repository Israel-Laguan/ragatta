//! Photo-Mode camera: `AppState.active_camera` drives the scene camera; viewport input edits it (orbit, pan, dolly, fly).

use crate::dock::ViewportRect;
use crate::viewport::LiveScene;
use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll},
    prelude::*,
    window::PrimaryWindow,
};
use ragatta_core::CameraDef;

/// The 3D Photo-Mode camera (the egui camera is separate and draws on top).
#[derive(Component)]
pub struct SceneCamera;

const ORBIT_RAD_PER_PX: f32 = 0.005;
const MIN_DISTANCE_M: f32 = 0.1;
/// Pitch stays short of straight up/down, where `looking_at` loses its up vector.
const MAX_PITCH_RAD: f32 = 1.5;

/// Rotates `pos` around `target`: `dx` turns about +Y, `dy` tilts; the distance is kept.
pub fn orbit(cam: &mut CameraDef, dx: f32, dy: f32) {
    let (target, offset) = (Vec3::from(cam.target), Vec3::from(cam.pos) - Vec3::from(cam.target));
    let r = offset.length().max(MIN_DISTANCE_M);
    let yaw = offset.x.atan2(offset.z) - dx * ORBIT_RAD_PER_PX;
    let pitch = ((offset.y / r).clamp(-1.0, 1.0).asin() + dy * ORBIT_RAD_PER_PX).clamp(-MAX_PITCH_RAD, MAX_PITCH_RAD);
    let dir = Vec3::new(pitch.cos() * yaw.sin(), pitch.sin(), pitch.cos() * yaw.cos());
    cam.pos = (target + dir * r).into();
}

/// Moves `pos` towards `target` by a factor (`< 1` closer), never inside `MIN_DISTANCE_M`.
pub fn dolly(cam: &mut CameraDef, factor: f32) {
    let (target, offset) = (Vec3::from(cam.target), Vec3::from(cam.pos) - Vec3::from(cam.target));
    let r = (offset.length() * factor).max(MIN_DISTANCE_M);
    cam.pos = (target + offset.normalize_or(Vec3::Z) * r).into();
}

/// Shifts `pos` and `target` together by `delta` in the camera's frame (x right, y up, z forward).
pub fn translate(cam: &mut CameraDef, delta: Vec3) {
    let fwd = (Vec3::from(cam.target) - Vec3::from(cam.pos)).normalize_or(Vec3::NEG_Z);
    let (level_right, level_up) = {
        let r = fwd.cross(Vec3::Y).normalize_or(Vec3::X);
        (r, r.cross(fwd))
    };
    // `apply` rolls the rendered camera by -roll about its forward axis; the screen axes roll with it.
    let (sin, cos) = (-cam.roll_deg.to_radians()).sin_cos();
    let right = level_right * cos + level_up * sin;
    let up = level_up * cos - level_right * sin;
    let shift = right * delta.x + up * delta.y + fwd * delta.z;
    cam.pos = (Vec3::from(cam.pos) + shift).into();
    cam.target = (Vec3::from(cam.target) + shift).into();
}

/// Left drag orbits, right/middle drag pans, scroll dollies, WASD/QE fly (Shift faster); only while the cursor is over the viewport.
pub fn input(
    hud: Res<crate::hud::Hud>,
    rect: Res<ViewportRect>,
    window: Single<&Window, With<PrimaryWindow>>,
    mouse: (Res<ButtonInput<MouseButton>>, Res<AccumulatedMouseMotion>, Res<AccumulatedMouseScroll>),
    keys: (Res<ButtonInput<KeyCode>>, Res<bevy_egui::input::EguiWantsInput>),
    time: Res<Time>,
    mut live: ResMut<LiveScene>,
) {
    let over = rect.0.zip(window.cursor_position()).is_some_and(|(r, c)| r.contains(bevy_egui::egui::pos2(c.x, c.y)));
    if hud.tool.dragging || !over || !live.can_edit() {
        return;
    }
    let (buttons, motion, scroll) = mouse;
    // Typing in a text field must not fly the camera.
    let (keys, egui_input) = keys;
    let typing = egui_input.wants_any_keyboard_input();
    let cam = &mut live.state.active_camera;
    let d = motion.delta;
    let dist = (Vec3::from(cam.pos) - Vec3::from(cam.target)).length();
    // A press frame's motion is the pointer arriving, not a drag.
    let drag = |b: MouseButton| buttons.pressed(b) && !buttons.just_pressed(b);
    if drag(MouseButton::Left) && d != Vec2::ZERO {
        orbit(cam, d.x, d.y);
    }
    if (drag(MouseButton::Right) || drag(MouseButton::Middle)) && d != Vec2::ZERO {
        // Pan speed scales with distance so the point under the cursor roughly follows it.
        translate(cam, Vec3::new(-d.x, d.y, 0.0) * dist * 0.0015);
    }
    if scroll.delta.y != 0.0 {
        // Trackpads report pixels, wheels report lines (notches); ~40 px is one notch.
        let notches = match scroll.unit {
            bevy::input::mouse::MouseScrollUnit::Line => scroll.delta.y,
            bevy::input::mouse::MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
        };
        dolly(cam, 0.9f32.powf(notches));
    }
    let axis = |neg: KeyCode, pos: KeyCode| keys.pressed(pos) as i8 as f32 - keys.pressed(neg) as i8 as f32;
    let fly = Vec3::new(axis(KeyCode::KeyA, KeyCode::KeyD), axis(KeyCode::KeyQ, KeyCode::KeyE), axis(KeyCode::KeyS, KeyCode::KeyW));
    // Ctrl+D is Clone, not "fly right".
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    if fly != Vec3::ZERO && !typing && !ctrl {
        let speed = if keys.pressed(KeyCode::ShiftLeft) { 6.0 } else { 1.5 };
        translate(cam, fly * speed * time.delta_secs());
    }
}

/// Copies the Photo-Mode camera (position, target, roll, focal length) onto the scene camera every frame.
pub fn apply(live: Res<LiveScene>, camera: Single<(&mut Transform, &mut Projection), With<SceneCamera>>) {
    let cam = &live.state.active_camera;
    let (mut tf, mut projection) = camera.into_inner();
    *tf = Transform::from_translation(Vec3::from(cam.pos)).looking_at(Vec3::from(cam.target), Vec3::Y);
    tf.rotate_local_z(-cam.roll_deg.to_radians());
    if let Projection::Perspective(p) = projection.as_mut() {
        (p.fov, p.near, p.far) = (cam.vertical_fov_rad(), 0.05, 500.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> CameraDef {
        CameraDef { pos: [0.0, 1.0, 4.0], target: [0.0, 1.0, 0.0], focal_length_mm: 35.0, ..Default::default() }
    }
    fn dist(c: &CameraDef) -> f32 {
        (Vec3::from(c.pos) - Vec3::from(c.target)).length()
    }

    #[test]
    fn orbit_keeps_distance_and_target_and_clamps_pitch() {
        let mut c = cam();
        orbit(&mut c, 628.318, 0.0); // pi rad at ORBIT_RAD_PER_PX: half a turn
        assert!((dist(&c) - 4.0).abs() < 1e-4 && c.target == [0.0, 1.0, 0.0]);
        assert!(c.pos[2] < -3.9, "half a turn puts the camera behind the target: {:?}", c.pos);
        orbit(&mut c, 0.0, 10_000.0);
        let pitch = ((c.pos[1] - c.target[1]) / dist(&c)).asin();
        assert!((pitch - MAX_PITCH_RAD).abs() < 1e-4, "pitch {pitch}");
    }

    #[test]
    fn dolly_scales_distance_but_not_past_the_minimum() {
        let mut c = cam();
        dolly(&mut c, 0.5);
        assert!((dist(&c) - 2.0).abs() < 1e-5);
        dolly(&mut c, 0.0);
        assert!((dist(&c) - MIN_DISTANCE_M).abs() < 1e-5);
    }

    #[test]
    fn pan_follows_the_rolled_screen_axes() {
        let mut c = cam(); // looking down -Z: level screen-right is +X, screen-up is +Y
        c.roll_deg = 90.0;
        translate(&mut c, Vec3::new(1.0, 0.0, 0.0));
        let moved = Vec3::from(c.pos) - Vec3::new(0.0, 1.0, 4.0);
        // Rolled 90°, screen-right is world vertical: no horizontal drift.
        assert!(moved.x.abs() < 1e-5 && (moved.y.abs() - 1.0).abs() < 1e-5, "{moved:?}");
    }

    #[test]
    fn translate_moves_position_and_target_together_in_camera_space() {
        let mut c = cam(); // looking down -Z, so camera-right is +X
        translate(&mut c, Vec3::new(1.0, 0.0, 2.0));
        assert_eq!((c.pos, c.target), ([1.0, 1.0, 2.0], [1.0, 1.0, -2.0]));
    }
}
