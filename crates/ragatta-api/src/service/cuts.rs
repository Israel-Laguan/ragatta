//! Per-cut placement overrides (T-053): set or clear what a placement looks like at one anchor of a cut. One `Diff`, so it is
//! validated and undoable like every other edit.

use super::beats::{PathScope, path_warnings};
use super::{ApiError, ApiResult, CutAnchorReq, Service, TransformReq, anchor};
use ragatta_core::{Diff, PlacementOverride, ReconcileError};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

/// `visible`, `transform`, `pose_or_anim` and `anim_time_sec` are set on the placement's override at that anchor; fields listed
/// in `unset` are removed and fall back to the base placement; the override's other fields keep their value. A `transform`
/// replaces the whole transform (an omitted `rot` is [0,0,0], an omitted `scale` [1,1,1]).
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
    /// Fields to remove from this anchor's override, so they fall back to the base placement. Cannot also be set here.
    #[serde(default)]
    pub unset: Vec<OverrideField>,
    /// true: delete the placement's override at that anchor (the other fields, including `unset`, are ignored).
    #[serde(default)]
    pub clear: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OverrideField {
    Visible,
    Transform,
    PoseOrAnim,
    AnimTimeSec,
}

impl Service {
    pub fn set_cut_override(&self, cut_id: String, placement_id: String, r: SetCutOverrideReq) -> ApiResult {
        let anchor = anchor(&r.at.anchor)?;
        if !r.clear && r.visible.is_none() && r.transform.is_none() && r.pose_or_anim.is_none() && r.anim_time_sec.is_none() && r.unset.is_empty() {
            return Err(ApiError::bad(
                "give visible, transform, pose_or_anim and/or anim_time_sec to set, unset to remove fields, or clear=true to remove the override",
            ));
        }
        let set = [
            (OverrideField::Visible, r.visible.is_some()),
            (OverrideField::Transform, r.transform.is_some()),
            (OverrideField::PoseOrAnim, r.pose_or_anim.is_some()),
            (OverrideField::AnimTimeSec, r.anim_time_sec.is_some()),
        ];
        if let Some((field, _)) = set.iter().find(|(f, given)| !r.clear && *given && r.unset.contains(f)) {
            return Err(ApiError::bad(format!("{field:?} is both set and unset")));
        }
        if !r.clear && r.anim_time_sec.is_some_and(|seconds| !seconds.is_finite()) {
            return Err(ApiError::bad("anim_time_sec must be finite seconds"));
        }
        let _transition = self.transition.lock().unwrap();
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| super::rejected(ReconcileError::NoActiveScene))?;
        let cut = scene.cuts.iter().find(|c| c.id == cut_id).ok_or_else(|| super::rejected(ReconcileError::UnknownCut(cut_id.clone())))?;
        let warnings = if r.transform.is_some() && !r.clear { path_warnings(scene, cut, PathScope::Transform(&placement_id, anchor)) } else { vec![] };
        let current = cut.anchor(anchor).placements.get(&placement_id);
        let changes_sample = r.anim_time_sec.is_some() || r.pose_or_anim.is_some() || r.unset.contains(&OverrideField::PoseOrAnim);
        let ovr = if r.clear {
            None
        } else {
            let old = current.cloned().unwrap_or_default();
            let keep = |f| !r.unset.contains(&f);
            let ovr = PlacementOverride {
                visible: r.visible.or(old.visible.filter(|_| keep(OverrideField::Visible))),
                transform: r.transform.map(Into::into).or(old.transform.filter(|_| keep(OverrideField::Transform))),
                pose_or_anim: r.pose_or_anim.or(old.pose_or_anim.filter(|_| keep(OverrideField::PoseOrAnim))),
                anim_time_sec: r.anim_time_sec.or(old.anim_time_sec.filter(|_| keep(OverrideField::AnimTimeSec))),
            };
            // Validate the merged result, so an unset selection or an unset frozen pose is judged by what remains.
            if let Some(o) = ovr.anim_time_sec.is_some().then_some(&ovr).filter(|_| changes_sample) {
                let placement = scene.placements.get(&placement_id).ok_or_else(|| super::rejected(ReconcileError::UnknownPlacement(placement_id.clone())))?;
                let asset = state.library.get(&placement.asset_id).ok_or_else(|| super::rejected(ReconcileError::UnknownAsset(placement.asset_id.clone())))?;
                if !o.pose_or_anim.as_ref().or(placement.pose_or_anim.as_ref()).is_some_and(|name| asset.plays_clip(name)) {
                    return Err(ApiError::bad(format!(
                        "anim_time_sec requires a playing clip on placement `{placement_id}`. Set pose_or_anim to a clip or an unfrozen clip pose, or unset anim_time_sec."
                    )));
                }
            }
            // Unsetting the last field removes the override rather than leaving an empty one behind.
            (ovr != PlacementOverride::default()).then_some(ovr)
        };
        // An edit that leaves the override as it is (including clearing a missing one) records no undo step and keeps redo.
        if ovr.as_ref() == current {
            return Ok(json!({ "cutId": cut_id, "anchor": anchor, "placementId": placement_id, "override": ovr, "warnings": warnings }));
        }
        let result = ovr.clone();
        self.dispatch_locked(Diff::SetCutOverride { cut_id: cut_id.clone(), anchor, placement_id: placement_id.clone(), ovr })?;
        Ok(json!({ "cutId": cut_id, "anchor": anchor, "placementId": placement_id, "override": result, "warnings": warnings }))
    }
}
