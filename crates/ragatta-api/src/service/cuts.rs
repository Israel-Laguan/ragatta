//! Per-cut placement overrides (T-053): set or clear what a placement looks like at one anchor of a cut. One `Diff`, so it is
//! validated and undoable like every other edit.

use super::beats::{PathScope, path_warnings};
use super::{ApiError, ApiResult, CutAnchorReq, Service, TransformReq, anchor};
use ragatta_core::{Diff, PlacementOverride, ReconcileError};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

/// `visible`, `transform` and `pose_or_anim` are set on the placement's override at that anchor; the override's other fields
/// keep their value. A `transform` replaces the whole transform (an omitted `rot` is [0,0,0], an omitted `scale` [1,1,1]).
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SetCutOverrideReq {
    /// start (default) | end
    #[serde(flatten)]
    pub at: CutAnchorReq,
    pub visible: Option<bool>,
    pub transform: Option<TransformReq>,
    pub pose_or_anim: Option<String>,
    /// Absolute clip time at this anchor. Must target a playing baked clip or unfrozen clip pose.
    pub anim_time_sec: Option<f32>,
    /// true: delete the placement's override at that anchor (the other fields are ignored).
    #[serde(default)]
    pub clear: bool,
}

impl Service {
    pub fn set_cut_override(&self, cut_id: String, placement_id: String, r: SetCutOverrideReq) -> ApiResult {
        let anchor = anchor(&r.at.anchor)?;
        if !r.clear && r.visible.is_none() && r.transform.is_none() && r.pose_or_anim.is_none() && r.anim_time_sec.is_none() {
            return Err(ApiError::bad("give visible, transform, pose_or_anim and/or anim_time_sec to set, or clear=true to remove the override"));
        }
        if !r.clear && r.anim_time_sec.is_some_and(|seconds| !seconds.is_finite()) {
            return Err(ApiError::bad("anim_time_sec must be finite seconds"));
        }
        let _transition = self.transition.lock().unwrap();
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| super::rejected(ReconcileError::NoActiveScene))?;
        let cut = scene.cuts.iter().find(|c| c.id == cut_id).ok_or_else(|| super::rejected(ReconcileError::UnknownCut(cut_id.clone())))?;
        if r.clear {
            // Clearing an override that is not there changes nothing, so it records no undo step (an unknown cut still errors below).
            if !cut.anchor(anchor).placements.contains_key(&placement_id) {
                return Ok(json!({ "cutId": cut_id, "anchor": anchor, "placementId": placement_id, "override": null, "warnings": [] }));
            }
        }
        if !r.clear && r.anim_time_sec.is_some() {
            let placement = scene.placements.get(&placement_id).ok_or_else(|| super::rejected(ReconcileError::UnknownPlacement(placement_id.clone())))?;
            let asset = state.library.get(&placement.asset_id).ok_or_else(|| super::rejected(ReconcileError::UnknownAsset(placement.asset_id.clone())))?;
            let current = cut.anchor(anchor).placements.get(&placement_id);
            let selection = r.pose_or_anim.as_ref().or_else(|| current.and_then(|o| o.pose_or_anim.as_ref())).or(placement.pose_or_anim.as_ref());
            let playable = selection.is_some_and(|name| match asset.poses.get(name) {
                Some(pose) => pose.source_clip.is_some() && pose.sample_time_sec.is_none(),
                None => asset.clips.contains(name),
            });
            if !playable {
                return Err(ApiError::bad(format!(
                    "anim_time_sec requires a playing clip on placement `{placement_id}`. Set pose_or_anim to a clip or an unfrozen clip pose."
                )));
            }
        }
        let warnings = if r.transform.is_some() && !r.clear { path_warnings(scene, cut, PathScope::Transform(&placement_id, anchor)) } else { vec![] };
        let ovr = if r.clear {
            None
        } else {
            let current = cut.anchor(anchor).placements.get(&placement_id);
            let old = current.cloned().unwrap_or_default();
            Some(PlacementOverride {
                visible: r.visible.or(old.visible),
                transform: r.transform.map(Into::into).or(old.transform),
                pose_or_anim: r.pose_or_anim.or(old.pose_or_anim),
                anim_time_sec: r.anim_time_sec.or(old.anim_time_sec),
            })
        };
        let result = ovr.clone();
        self.dispatch_locked(Diff::SetCutOverride { cut_id: cut_id.clone(), anchor, placement_id: placement_id.clone(), ovr })?;
        Ok(json!({ "cutId": cut_id, "anchor": anchor, "placementId": placement_id, "override": result, "warnings": warnings }))
    }
}
