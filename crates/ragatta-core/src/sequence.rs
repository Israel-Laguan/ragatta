//! `state_at`: the interpolated state of a cut at one frame. Pure and GPU-free, so every frontend (CLI, REST, MCP, a future UI)
//! renders the same frame from the same function.
//!
//! A cut of `durationFrames` = N has frames `0..N`. Frame 0 is the start anchor and frame N-1 is the end anchor
//! (`t = frame / (N - 1)`; a one-frame cut is just the start anchor). Interpolation is linear: camera position, target, roll,
//! focal length and sensor height, light intensity and color channels, and each placement's position, scale and Euler rotation. Visibility, pose, sockets, lookAt and aimAt switch from
//! the start value to the end value at `t = 0.5`. A placement showing one of its asset's baked clips plays it: its `animTimeSec`
//! becomes the requested time plus `frame / fps` of the scene. When an anchor whose selection plays a clip sets its own
//! `animTimeSec`, the clip time instead interpolates between the anchor samples (an omitted one falls back to the base time)
//! and gets no frame offset. A sample on a non-playing selection, or on the end anchor of a one-frame cut, is ignored.
//! Timeline beats (`beat.rs`) are applied last, so they act on the interpolated frame: paths first, then camera follow (world space,
//! group transforms included), then shake.
//! shortcut: linear easing and component-wise Euler lerp (no shortest-arc), upgrade when a cut needs ease-in/out or a >180 degree turn.

use crate::beat::{CutBeat, KnownBeat};
use crate::diff::ReconcileError;
use crate::model::{AppState, CameraDef, CutAnchorMode, CutDef, Placement, SceneDoc, Transform3D};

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

/// `samples`: the start and end anchor clip samples that apply (see `state_at`).
pub(crate) fn canonical_morph_weights(weights: &std::collections::BTreeMap<String, f32>, targets: &[String]) -> std::collections::BTreeMap<String, f32> {
    let mut resolved = std::collections::BTreeMap::<String, (bool, f32)>::new();
    for (key, &weight) in weights {
        let indexed = key.strip_prefix("target").and_then(|index| index.parse::<usize>().ok());
        let (name, is_named) = indexed.and_then(|index| targets.get(index).map(|name| (name.clone(), false))).unwrap_or_else(|| (key.clone(), true));
        let entry = resolved.entry(name).or_insert((is_named, weight));
        if is_named || !entry.0 {
            *entry = (is_named, weight);
        }
    }
    resolved.into_iter().map(|(key, (_, weight))| (key, weight)).collect()
}

fn placement_at(base: &Placement, cut: &CutDef, t: f32, samples: (Option<f32>, Option<f32>), targets: &[String]) -> Placement {
    let (a, b) = (cut.start.placements.get(&base.id), cut.end.placements.get(&base.id));
    let transform = |o: Option<&crate::model::PlacementOverride>| o.and_then(|o| o.transform.clone()).unwrap_or_else(|| base.transform.clone());
    let (ta, tb) = (transform(a), transform(b));
    let pick = |s: Option<&crate::model::PlacementOverride>| s.map(|o| (o.visible, o.pose_or_anim.clone()));
    let (va, pa) = pick(a).unwrap_or((None, None));
    let (vb, pb) = pick(b).unwrap_or((None, None));
    let late = t >= 0.5;
    let anim_time_sec = if samples.0.is_some() || samples.1.is_some() {
        let base_time = base.anim_time_sec.unwrap_or(0.0);
        // f64: finite f32 samples far apart (e.g. -3e38 and 3e38) would overflow `b - a` in f32.
        let (from, to) = (samples.0.unwrap_or(base_time) as f64, samples.1.unwrap_or(base_time) as f64);
        Some((from + (to - from) * t as f64) as f32)
    } else {
        base.anim_time_sec
    };
    let visible = if late { vb } else { va }.unwrap_or(base.visible);
    let raw_a = a.and_then(|o| o.morph_weights.as_ref()).unwrap_or(&base.morph_weights);
    let raw_b = b.and_then(|o| o.morph_weights.as_ref()).unwrap_or(&base.morph_weights);
    let merge = |raw: &std::collections::BTreeMap<String, f32>| {
        let mut values = if base.character_id.is_some() { canonical_morph_weights(&base.morph_weights, targets) } else { Default::default() };
        values.extend(canonical_morph_weights(raw, targets));
        values
    };
    let morph_a = merge(raw_a);
    let morph_b = merge(raw_b);
    let morph_weights = if morph_a == morph_b {
        morph_a
    } else {
        morph_a
            .keys()
            .chain(morph_b.keys())
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(|k| {
                let from = morph_a.get(&k).copied().unwrap_or(0.0) as f64;
                let to = morph_b.get(&k).copied().unwrap_or(0.0) as f64;
                (k, (from + (to - from) * t as f64) as f32)
            })
            .collect()
    };
    let mut out = Placement {
        transform: Transform3D { pos: lerp3(ta.pos, tb.pos, t), rot: lerp3(ta.rot, tb.rot, t), scale: lerp3(ta.scale, tb.scale, t) },
        visible,
        pose_or_anim: if late { pb } else { pa }.or_else(|| base.pose_or_anim.clone()),
        anim_time_sec,
        morph_weights,
        ..base.clone()
    };
    // Sockets, lookAt and aimAt switch with the pose. shortcut: no blending across a cut; add it if a turn must be gradual.
    if let Some(o) = if late { b } else { a } {
        o.apply_rig(&mut out);
    }
    out
}

/// Camera position and target of an active `camera_follow` beat. `None` (dormant) outside its range, when a placement is missing,
/// or when the camera would sit on its target.
fn follow_at(scene: &SceneDoc, beat: &KnownBeat, frame: u32) -> Option<([f32; 3], [f32; 3])> {
    let KnownBeat::CameraFollow { start_frame, end_frame, placement_id, offset_m, look_offset_m, look_at_placement_id, .. } = beat else { return None };
    if !(*start_frame..=*end_frame).contains(&frame) {
        return None;
    }
    let at = |id: &str, off: &[f32; 3]| scene.world_transform(id).map(|t| std::array::from_fn(|i| t.pos[i] + off[i]));
    let pos: [f32; 3] = at(placement_id, offset_m)?;
    let target: [f32; 3] = at(look_at_placement_id.as_deref().unwrap_or(placement_id), look_offset_m)?;
    (pos != target).then_some((pos, target))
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
    // The input scene: its pose overrides decide what plays a clip (they do not change below).
    let src = state.active_scene().ok_or(ReconcileError::NoActiveScene)?;
    let cut = src.cuts.iter().find(|c| c.id == cut_id).ok_or_else(|| ReconcileError::UnknownCut(cut_id.to_string()))?;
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
    let library = &s.library;
    let mut sampled = std::collections::HashSet::new();
    for p in scene.placements.values_mut() {
        state.apply_character(src, p);
        // An anchor sample applies only where that anchor's selection (its override, else the base) plays a clip.
        let sample = |o: Option<&crate::model::PlacementOverride>| {
            let o = o?;
            let selection = o.pose_or_anim.as_ref().or(p.pose_or_anim.as_ref())?;
            o.anim_time_sec.filter(|_| library.get(&p.asset_id).is_some_and(|a| src.plays_clip(a, selection)))
        };
        let samples = (sample(cut.start.placements.get(&p.id)), if frames > 1 { sample(cut.end.placements.get(&p.id)) } else { None });
        if samples.0.is_some() || samples.1.is_some() {
            sampled.insert(p.id.clone());
        }
        let targets = library.get(&p.asset_id).map_or(&[][..], |asset| asset.morph_targets.as_slice());
        *p = placement_at(p, &cut, t, samples, targets);
    }
    // A placement showing a baked clip plays it through the cut: its clip time is the requested time plus the elapsed cut time.
    for p in scene.placements.values_mut() {
        // A baked clip, or a pose on a clip without `sampleTimeSec` (T-051): both keep playing through the cut.
        let is_clip = p.pose_or_anim.as_ref().is_some_and(|id| library.get(&p.asset_id).is_some_and(|a| src.plays_clip(a, id)));
        if is_clip && !sampled.contains(&p.id) {
            p.anim_time_sec = Some(p.anim_time_sec.unwrap_or(0.0) + frame as f32 / fps);
        }
    }
    for (id, light) in &mut scene.lights {
        cut.apply_light(id, light, t);
    }
    // Beats last, so they act on the interpolated frame. Outside their frame range they do nothing. Phases: paths (inline and
    // shared through action refs), lights and particles in list order (later paths win); then the last active camera follow on the moved placements; then shake on top.
    let scene = s.scenes.get_mut(&scene_id).ok_or(ReconcileError::NoActiveScene)?;
    s.particles.clear(); // frame-local: never carry over particles from the input state
    let known = || cut.beats.iter().filter_map(|b| if let CutBeat::Known(k) = b { Some(k) } else { None });
    for b in known().filter(|b| !matches!(b, KnownBeat::CameraShake { .. })) {
        // A shared action plays its paths here, at the ref's source frame (T-061).
        if let Some((source_frame, paths)) = crate::action::active(&src.actions, b, frame) {
            for p in paths.iter().filter_map(|p| if let CutBeat::Known(k) = p { Some(k) } else { None }) {
                p.apply(source_frame, fps, cut.deterministic_seed, &mut s.active_camera, &mut scene.lights, &mut scene.placements);
            }
        }
        b.apply(frame, fps, cut.deterministic_seed, &mut s.active_camera, &mut scene.lights, &mut scene.placements);
        b.emit(frame, fps, cut.deterministic_seed, &mut s.particles);
    }
    if let Some((pos, target)) = known().rev().find_map(|b| follow_at(scene, b, frame)) {
        s.active_camera.pos = pos;
        s.active_camera.target = target;
    }
    for b in known().filter(|b| matches!(b, KnownBeat::CameraShake { .. })) {
        b.apply(frame, fps, cut.deterministic_seed, &mut s.active_camera, &mut scene.lights, &mut scene.placements);
    }
    // Each beat is capped on its own; this bounds overlapping beats too (deterministic: list order wins).
    s.particles.truncate(crate::particles::MAX_LIVE as usize);
    Ok(s)
}
