//! `state_at`: the interpolated state of a cut at one frame. Pure and GPU-free, so every frontend (CLI, REST, MCP, a future UI)
//! renders the same frame from the same function.
//!
//! A cut of `durationFrames` = N has frames `0..N`. Frame 0 is the start anchor and frame N-1 is the end anchor
//! (`t = frame / (N - 1)`; a one-frame cut is just the start anchor). Interpolation is linear: camera position, target, roll,
//! focal length and sensor height, light intensity and color channels, and each placement's position, scale and Euler rotation. Visibility and pose switch from
//! the start value to the end value at `t = 0.5`. A placement showing one of its asset's baked clips plays it: its `animTimeSec`
//! becomes the requested time plus `frame / fps` of the scene.
//! Timeline beats (`beat.rs`) are applied last, so they act on the interpolated frame.
//! shortcut: linear easing and component-wise Euler lerp (no shortest-arc), upgrade when a cut needs ease-in/out or a >180 degree turn.

use crate::beat::CutBeat;
use crate::diff::ReconcileError;
use crate::model::{AppState, CameraDef, CutAnchorMode, CutDef, Placement, Transform3D};

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| lerp(a[i], b[i], t))
}

fn camera_at(cut: &CutDef, t: f32) -> CameraDef {
    let (a, b) = (&cut.start.camera, &cut.end.camera);
    CameraDef {
        pos: lerp3(a.pos, b.pos, t),
        target: lerp3(a.target, b.target, t),
        roll_deg: lerp(a.roll_deg, b.roll_deg, t),
        focal_length_mm: lerp(a.focal_length_mm, b.focal_length_mm, t),
        sensor_height_mm: lerp(a.sensor_height_mm, b.sensor_height_mm, t),
        ..a.clone()
    }
}

fn placement_at(base: &Placement, cut: &CutDef, t: f32) -> Placement {
    let (a, b) = (cut.start.placements.get(&base.id), cut.end.placements.get(&base.id));
    let transform = |o: Option<&crate::model::PlacementOverride>| o.and_then(|o| o.transform.clone()).unwrap_or_else(|| base.transform.clone());
    let (ta, tb) = (transform(a), transform(b));
    let pick = |s: Option<&crate::model::PlacementOverride>| s.map(|o| (o.visible, o.pose_or_anim.clone()));
    let (va, pa) = pick(a).unwrap_or((None, None));
    let (vb, pb) = pick(b).unwrap_or((None, None));
    let late = t >= 0.5;
    let start_time = a.and_then(|o| o.anim_time_sec);
    let end_time = b.and_then(|o| o.anim_time_sec);
    let anim_time_sec = if start_time.is_some() || end_time.is_some() {
        let base_time = base.anim_time_sec.unwrap_or(0.0);
        Some(lerp(start_time.unwrap_or(base_time), end_time.unwrap_or(base_time), t))
    } else {
        base.anim_time_sec
    };
    let visible = if late { vb } else { va }.unwrap_or(base.visible);
    Placement {
        transform: Transform3D { pos: lerp3(ta.pos, tb.pos, t), rot: lerp3(ta.rot, tb.rot, t), scale: lerp3(ta.scale, tb.scale, t) },
        visible,
        pose_or_anim: if late { pb } else { pa }.or_else(|| base.pose_or_anim.clone()),
        anim_time_sec,
        ..base.clone()
    }
}

/// `state_at` at the cut's first or last frame: what a contact sheet shows for an anchor (beats and clip time included).
pub fn state_at_anchor(state: &AppState, cut_id: &str, anchor: CutAnchorMode) -> Result<AppState, ReconcileError> {
    let scene = state.active_scene().ok_or(ReconcileError::NoActiveScene)?;
    let cut = scene.cuts.iter().find(|c| c.id == cut_id).ok_or_else(|| ReconcileError::UnknownCut(cut_id.to_string()))?;
    state_at(state, cut_id, if anchor == CutAnchorMode::Start { 0 } else { cut.duration_frames.max(1) - 1 })
}

/// The state to render for `frame` of `cut_id` in the active scene. The input is not modified; the result has no active cut,
/// so its placements already carry the interpolated values (nothing is re-applied on top).
pub fn state_at(state: &AppState, cut_id: &str, frame: u32) -> Result<AppState, ReconcileError> {
    let scene = state.active_scene().ok_or(ReconcileError::NoActiveScene)?;
    let cut = scene.cuts.iter().find(|c| c.id == cut_id).ok_or_else(|| ReconcileError::UnknownCut(cut_id.to_string()))?;
    let frames = cut.duration_frames.max(1);
    if frame >= frames {
        return Err(ReconcileError::Invalid(format!("frame {frame} is outside cut `{cut_id}` (0..{frames})")));
    }
    let t = if frames == 1 { 0.0 } else { frame as f32 / (frames - 1) as f32 };
    let mut s = state.clone();
    s.active_camera = camera_at(cut, t);
    s.active_cut_id = None;
    let scene_id = s.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
    let scene = s.scenes.get_mut(&scene_id).ok_or(ReconcileError::NoActiveScene)?;
    let cut = cut.clone();
    let fps = scene.fps.max(1) as f32;
    let has_anchor_samples = |id: &str| {
        cut.start.placements.get(id).is_some_and(|o| o.anim_time_sec.is_some())
            || (frames > 1 && cut.end.placements.get(id).is_some_and(|o| o.anim_time_sec.is_some()))
    };
    for p in scene.placements.values_mut() {
        *p = placement_at(p, &cut, t);
    }
    // A placement showing a baked clip plays it through the cut: its clip time is the requested time plus the elapsed cut time.
    let library = &s.library;
    for p in scene.placements.values_mut() {
        // A baked clip, or a pose on a clip without `sampleTimeSec` (T-051): both keep playing through the cut.
        let is_clip = p.pose_or_anim.as_ref().is_some_and(|id| {
            library.get(&p.asset_id).is_some_and(|a| match a.poses.get(id) {
                Some(pose) => pose.source_clip.is_some() && pose.sample_time_sec.is_none(),
                None => a.clips.contains(id),
            })
        });
        if is_clip && !has_anchor_samples(&p.id) {
            p.anim_time_sec = Some(p.anim_time_sec.unwrap_or(0.0) + frame as f32 / fps);
        }
    }
    for (id, light) in &mut scene.lights {
        cut.apply_light(id, light, t);
    }
    // Beats last, in list order, so they act on the interpolated frame. Outside their frame range they do nothing.
    let scene = s.scenes.get_mut(&scene_id).ok_or(ReconcileError::NoActiveScene)?;
    s.particles.clear(); // frame-local: never carry over particles from the input state
    for beat in &cut.beats {
        if let CutBeat::Known(b) = beat {
            b.apply(frame, fps, cut.deterministic_seed, &mut s.active_camera, &mut scene.lights, &mut scene.placements);
            b.emit(frame, fps, cut.deterministic_seed, &mut s.particles);
        }
    }
    // Each beat is capped on its own; this bounds overlapping beats too (deterministic: list order wins).
    s.particles.truncate(crate::particles::MAX_LIVE as usize);
    Ok(s)
}
