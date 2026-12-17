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
    /// true: delete the placement's override at that anchor (the other fields are ignored).
    #[serde(default)]
    pub clear: bool,
}

impl Service {
    pub fn set_cut_override(&self, cut_id: String, placement_id: String, r: SetCutOverrideReq) -> ApiResult {
        let anchor = anchor(&r.at.anchor)?;
        if !r.clear && r.visible.is_none() && r.transform.is_none() && r.pose_or_anim.is_none() {
            return Err(ApiError::bad("give visible, transform and/or pose_or_anim to set, or clear=true to remove the override"));
        }
        if r.clear {
            // Clearing an override that is not there changes nothing, so it records no undo step (an unknown cut still errors below).
            let state = self.bus.state();
            let cut = state.active_scene().and_then(|s| s.cuts.iter().find(|c| c.id == cut_id));
            if cut.is_some_and(|c| !c.anchor(anchor).placements.contains_key(&placement_id)) {
                return Ok(json!({ "cutId": cut_id, "anchor": anchor, "placementId": placement_id, "override": null, "warnings": [] }));
            }
        }
        let mut result = None;
        let mut warnings = vec![];
        self.dispatch_with(|state| {
            let cut = state
                .active_scene()
                .ok_or(ReconcileError::NoActiveScene)?
                .cuts
                .iter()
                .find(|c| c.id == cut_id)
                .ok_or_else(|| ReconcileError::UnknownCut(cut_id.clone()))?;
            if r.transform.is_some() && !r.clear {
                warnings = path_warnings(cut, PathScope::Transform(&placement_id, anchor));
            }
            let current = cut.anchor(anchor).placements.get(&placement_id);
            let ovr = (!r.clear).then(|| {
                let old = current.cloned().unwrap_or_default();
                PlacementOverride {
                    visible: r.visible.or(old.visible),
                    transform: r.transform.clone().map(Into::into).or(old.transform),
                    pose_or_anim: r.pose_or_anim.clone().or(old.pose_or_anim),
                }
            });
            result = Some(ovr.clone());
            Ok(Diff::SetCutOverride { cut_id: cut_id.clone(), anchor, placement_id: placement_id.clone(), ovr })
        })?;
        Ok(json!({ "cutId": cut_id, "anchor": anchor, "placementId": placement_id, "override": result.flatten(), "warnings": warnings }))
    }
}
