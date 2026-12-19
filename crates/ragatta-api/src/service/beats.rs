//! Timeline beats of a cut: list, upsert, remove. Edits are `Diff`s, so they are validated and undoable like everything else.

use super::{ApiError, ApiResult, Service};
use ragatta_core::{AppState, CutAnchorMode, CutBeat, CutDef, Diff, KnownBeat, SceneDoc};
use serde_json::{Value, json};

pub(super) enum PathScope<'a> {
    Cut,
    Transform(&'a str, CutAnchorMode),
    Frame(u32),
}

/// A path replaces only the interpolated local position. At an endpoint only
/// its own anchor contributes, and a single-frame cut uses just the start.
pub(super) fn path_warnings(scene: &SceneDoc, cut: &CutDef, scope: PathScope<'_>) -> Vec<Value> {
    let last = cut.duration_frames.max(1) - 1;
    let mut warnings = vec![];
    // Inline paths and those an action ref plays, with cut-local frames (T-061).
    for span in scene.cut_paths(cut) {
        let (id, placement_id) = (span.beat_id, span.placement_id);
        let (start, end) = (span.start_frame, span.end_frame.min(last));
        if !scene.placements.contains_key(placement_id) || start > end || matches!(scope, PathScope::Frame(f) if !(start..=end).contains(&f)) {
            continue;
        }
        let (first, final_frame) = match scope {
            PathScope::Frame(f) => (f, f),
            _ => (start, end),
        };
        let mut anchors = vec![];
        for anchor in [CutAnchorMode::Start, CutAnchorMode::End] {
            let contributes = match anchor {
                CutAnchorMode::Start => last == 0 || first < last,
                CutAnchorMode::End => final_frame > 0,
            };
            // During set_cut_override the new transform has not been dispatched yet.
            let overridden = match scope {
                PathScope::Transform(pid, at) => pid == placement_id && at == anchor,
                _ => cut.anchor(anchor).placements.get(placement_id).is_some_and(|o| o.transform.is_some()),
            };
            if contributes && overridden {
                anchors.push(anchor);
            }
        }
        if !anchors.is_empty() {
            let mut w = json!({"reason":"placementPathOverridesPosition","cutId":cut.id,"placementId":placement_id,"beatId":id,
                "anchors":anchors,"startFrame":start,"endFrame":end,"message":"placement_path replaces the interpolated local position before group transforms."});
            if let Some((ref_id, action_id)) = span.via {
                (w["actionRefId"], w["actionId"]) = (json!(ref_id), json!(action_id));
            }
            warnings.push(w);
        }
    }
    warnings
}

/// Action refs naming a missing action and follow beats that name a missing placement (both dormant), and follows active on an anchor's frame, which replace that anchor's
/// camera position and target when rendered. `only` limits the second check to one anchor (an edit of that anchor's camera).
pub(super) fn ref_warnings(scene: &SceneDoc, cut: &CutDef, only: Option<CutAnchorMode>) -> Vec<Value> {
    let last = cut.duration_frames.max(1) - 1;
    let mut warnings = vec![];
    for beat in &cut.beats {
        if let CutBeat::Known(KnownBeat::ActionRef { id, action_id, .. }) = beat
            && only.is_none()
            && !scene.actions.contains_key(action_id)
        {
            warnings.push(json!({"reason":"actionMissing","cutId":cut.id,"beatId":id,"actionId":action_id,
                "message":"action_ref is dormant: the scene has no action with this id."}));
        }
        let CutBeat::Known(KnownBeat::CameraFollow { id, placement_id, look_at_placement_id, start_frame, end_frame, .. }) = beat else { continue };
        let missing: Vec<_> =
            [Some(placement_id), look_at_placement_id.as_ref()].into_iter().flatten().filter(|p| !scene.placements.contains_key(*p)).collect();
        if !missing.is_empty() {
            if only.is_none() {
                warnings.push(json!({"reason":"followPlacementMissing","cutId":cut.id,"beatId":id,"placementIds":missing,
                    "message":"camera_follow is dormant: it names a placement the scene does not have."}));
            }
            continue;
        }
        let anchors: Vec<_> = [(CutAnchorMode::Start, 0), (CutAnchorMode::End, last)]
            .into_iter()
            .filter(|(a, f)| only.is_none_or(|o| o == *a) && (*start_frame..=*end_frame).contains(f))
            .map(|(a, _)| a)
            .collect();
        if !anchors.is_empty() {
            warnings.push(json!({"reason":"cameraFollowOverridesCamera","cutId":cut.id,"beatId":id,"anchors":anchors,
                "message":"camera_follow replaces this anchor's camera position and target while it is active; lens and roll still apply."}));
        }
    }
    warnings
}

/// Path warnings plus anchor clip samples that no longer apply because the selection at that anchor does not play.
/// Samples are validated when set, but a later pose or library edit can freeze the selection.
pub(super) fn cut_warnings(state: &AppState, scene: &SceneDoc, cut: &CutDef) -> Vec<Value> {
    let mut warnings = path_warnings(scene, cut, PathScope::Cut);
    warnings.extend(ref_warnings(scene, cut, None));
    for anchor in [CutAnchorMode::Start, CutAnchorMode::End] {
        for (placement_id, o) in &cut.anchor(anchor).placements {
            let Some(p) = o.anim_time_sec.and(scene.placements.get(placement_id)) else { continue };
            let Some(asset) = state.library.get(&p.asset_id) else { continue };
            let selection = o.pose_or_anim.as_ref().or(p.pose_or_anim.as_ref());
            // Matches state_at: a one-frame cut is only its start anchor.
            let message = if anchor == CutAnchorMode::End && cut.duration_frames <= 1 {
                "anim_time_sec has no effect: a one-frame cut shows only its start anchor."
            } else if !selection.is_some_and(|name| scene.plays_clip(asset, name)) {
                "anim_time_sec has no effect: the selection at this anchor is not a playing clip."
            } else {
                continue;
            };
            warnings.push(json!({"reason":"animSampleIgnored","cutId":cut.id,"placementId":placement_id,"anchor":anchor,"message":message}));
        }
    }
    warnings
}

impl Service {
    pub fn list_beats(&self, cut_id: &str) -> ApiResult {
        let state = self.bus.state();
        let missing = || ApiError::new(404, "unknownCut", format!("no cut `{cut_id}` in the active scene"));
        let scene = state.active_scene().ok_or_else(missing)?;
        let cut = scene.cuts.iter().find(|c| c.id == cut_id).ok_or_else(missing)?;
        Ok(json!({"cutId":cut_id,"durationFrames":cut.duration_frames,"seed":cut.deterministic_seed,"beats":cut.beats,
            "warnings":([path_warnings(scene, cut, PathScope::Cut), ref_warnings(scene, cut, None)].concat())}))
    }

    /// `beat` is the beat itself: `{kind, id, startFrame, endFrame, ...}`. The same id replaces the existing beat.
    pub fn upsert_beat(&self, cut_id: String, beat: Value) -> ApiResult {
        let beat: CutBeat = serde_json::from_value(beat).map_err(|e| ApiError::bad(e.to_string()))?;
        let _transition = self.transition.lock().unwrap();
        self.dispatch_locked(Diff::UpsertBeat { cut_id: cut_id.clone(), beat })?;
        self.list_beats(&cut_id)
    }

    pub fn remove_beat(&self, cut_id: String, beat_id: String) -> ApiResult {
        let _transition = self.transition.lock().unwrap();
        self.dispatch_locked(Diff::RemoveBeat { cut_id: cut_id.clone(), beat_id })?;
        self.list_beats(&cut_id)
    }
}
