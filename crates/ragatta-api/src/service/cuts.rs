//! Per-cut placement overrides (T-053): set or clear what a placement looks like at one anchor of a cut. One `Diff`, so it is
//! validated and undoable like every other edit.

use super::beats::{PathScope, path_warnings};
use super::{ApiError, ApiResult, CutAnchorReq, Service, TransformReq, anchor};
use ragatta_core::{AppState, Diff, PlacementOverride, ReconcileError, SceneDoc};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

/// `visible`, `transform`, `pose_or_anim`, `anim_time_sec`, `sockets`, `look_at` and `aim_at` are set on the placement's override at that anchor; fields listed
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
    /// Sockets at this anchor (same shape as update_placement); `[]` removes the base sockets here.
    pub sockets: Option<Vec<ragatta_core::Socket>>,
    /// lookAt at this anchor; `null` removes the base lookAt here.
    #[serde(default, deserialize_with = "super::present")]
    pub look_at: Option<Option<ragatta_core::LookAt>>,
    /// aimAt at this anchor; `null` removes the base aimAt here.
    #[serde(default, deserialize_with = "super::present")]
    pub aim_at: Option<Option<ragatta_core::AimAt>>,
    /// Morph target weights `{ name: weight }` at this anchor; `{}` clears base weights here. Interpolated linearly across cuts.
    pub morph_weights: Option<std::collections::BTreeMap<String, f32>>,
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
    Sockets,
    LookAt,
    AimAt,
    MorphWeights,
}

/// An override's `anim_time_sec` must sample a clip that its selection (else the base placement's) plays.
fn check_sample(state: &AppState, scene: &SceneDoc, placement_id: &str, o: &PlacementOverride) -> Result<(), ApiError> {
    if o.anim_time_sec.is_none() {
        return Ok(());
    }
    let placement = scene.placements.get(placement_id).ok_or_else(|| super::rejected(ReconcileError::UnknownPlacement(placement_id.into())))?;
    let asset = state.library.get(&placement.asset_id).ok_or_else(|| super::rejected(ReconcileError::UnknownAsset(placement.asset_id.clone())))?;
    if !o.pose_or_anim.as_ref().or(placement.pose_or_anim.as_ref()).is_some_and(|name| scene.plays_clip(asset, name)) {
        return Err(ApiError::bad(format!(
            "anim_time_sec requires a playing clip on placement `{placement_id}`. Set pose_or_anim to a clip or an unfrozen clip pose, or unset anim_time_sec."
        )));
    }
    Ok(())
}

/// T-058: one edit for many placements at one anchor. Give exactly one of `placement_ids` or `group_id`, and at least one of
/// `translate`, `pose_or_anim` or `visible`. Other override fields keep their value.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct BulkCutOverrideReq {
    /// start (default) | end
    #[serde(flatten)]
    pub at: CutAnchorReq,
    pub placement_ids: Option<Vec<String>>,
    /// Every placement in this group.
    pub group_id: Option<String>,
    /// World-space offset added to each placement's position at this anchor (its override, else its base position).
    pub translate: Option<[f32; 3]>,
    pub pose_or_anim: Option<String>,
    pub visible: Option<bool>,
}

impl Service {
    pub fn apply_cut_overrides(&self, cut_id: String, r: BulkCutOverrideReq) -> ApiResult {
        let anchor = anchor(&r.at.anchor)?;
        if r.translate.is_none() && r.pose_or_anim.is_none() && r.visible.is_none() {
            return Err(ApiError::bad("give translate, pose_or_anim and/or visible"));
        }
        if r.translate.is_some_and(|d| !d.iter().all(|v| v.is_finite())) {
            return Err(ApiError::bad("translate must be finite"));
        }
        let _transition = self.transition.lock().unwrap();
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| super::rejected(ReconcileError::NoActiveScene))?;
        let cut = scene.cuts.iter().find(|c| c.id == cut_id).ok_or_else(|| super::rejected(ReconcileError::UnknownCut(cut_id.clone())))?;
        let ids: Vec<String> = match (r.placement_ids, &r.group_id) {
            // A repeated id would be edited twice in the batch; keep the first.
            (Some(ids), None) => {
                let mut seen = std::collections::HashSet::new();
                ids.into_iter().filter(|id| seen.insert(id.clone())).collect()
            }
            (None, Some(g)) if scene.groups.contains_key(g) => {
                scene.placements.values().filter(|p| p.group.as_ref() == Some(g)).map(|p| p.id.clone()).collect()
            }
            (None, Some(g)) => return Err(super::rejected(ReconcileError::UnknownGroup(g.clone()))),
            _ => return Err(ApiError::bad("give exactly one of placement_ids or group_id")),
        };
        if ids.is_empty() {
            return Err(ApiError::bad("the selection is empty"));
        }
        let mut diffs = vec![];
        let mut overrides = serde_json::Map::new();
        let mut warnings = vec![];
        for id in &ids {
            let p = scene.placements.get(id).ok_or_else(|| super::rejected(ReconcileError::UnknownPlacement(id.clone())))?;
            let current = cut.anchor(anchor).placements.get(id);
            let old = current.cloned().unwrap_or_default();
            let transform = match r.translate {
                None => old.transform.clone(),
                Some(d) => {
                    let mut local = old.transform.clone().unwrap_or_else(|| p.transform.clone());
                    // Move in world space, then store group-local, so members keep their place relative to each other.
                    local.pos = match p.group.as_ref().and_then(|g| scene.groups.get(g)) {
                        Some(g) => {
                            let mut world = g.transform.compose(&local);
                            world.pos = std::array::from_fn(|i| world.pos[i] + d[i]);
                            g.transform.local_of(&world).pos
                        }
                        None => std::array::from_fn(|i| local.pos[i] + d[i]),
                    };
                    warnings.extend(path_warnings(scene, cut, PathScope::Transform(id, anchor)));
                    Some(local)
                }
            };
            let ovr = PlacementOverride { visible: r.visible.or(old.visible), transform, pose_or_anim: r.pose_or_anim.clone().or(old.pose_or_anim), ..old };
            if r.pose_or_anim.is_some() {
                check_sample(&state, scene, id, &ovr)?;
            }
            overrides.insert(id.clone(), json!(ovr));
            if current != Some(&ovr) {
                diffs.push(Diff::SetCutOverride { cut_id: cut_id.clone(), anchor, placement_id: id.clone(), ovr: Some(ovr) });
            }
        }
        // All or nothing, and one undo step: a batch reconciles every override or none.
        if !diffs.is_empty() {
            self.dispatch_locked(Diff::Batch { diffs })?;
        }
        Ok(json!({ "cutId": cut_id, "anchor": anchor, "placementIds": ids, "overrides": overrides, "warnings": warnings }))
    }

    pub fn set_cut_override(&self, cut_id: String, placement_id: String, r: SetCutOverrideReq) -> ApiResult {
        let anchor = anchor(&r.at.anchor)?;
        let sets_rig = r.sockets.is_some() || r.look_at.is_some() || r.aim_at.is_some();
        if !r.clear
            && r.visible.is_none()
            && r.transform.is_none()
            && r.pose_or_anim.is_none()
            && r.anim_time_sec.is_none()
            && r.morph_weights.is_none()
            && !sets_rig
            && r.unset.is_empty()
        {
            return Err(ApiError::bad(
                "give visible, transform, pose_or_anim, anim_time_sec, morph_weights, sockets, look_at and/or aim_at to set, unset to remove fields, or clear=true to remove the override",
            ));
        }
        let set = [
            (OverrideField::Visible, r.visible.is_some()),
            (OverrideField::Transform, r.transform.is_some()),
            (OverrideField::PoseOrAnim, r.pose_or_anim.is_some()),
            (OverrideField::AnimTimeSec, r.anim_time_sec.is_some()),
            (OverrideField::Sockets, r.sockets.is_some()),
            (OverrideField::LookAt, r.look_at.is_some()),
            (OverrideField::AimAt, r.aim_at.is_some()),
            (OverrideField::MorphWeights, r.morph_weights.is_some()),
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
                sockets: r.sockets.or(old.sockets.filter(|_| keep(OverrideField::Sockets))),
                look_at: r.look_at.or(old.look_at.filter(|_| keep(OverrideField::LookAt))),
                aim_at: r.aim_at.or(old.aim_at.filter(|_| keep(OverrideField::AimAt))),
                contacts: old.contacts,
                morph_weights: r.morph_weights.or(old.morph_weights.filter(|_| keep(OverrideField::MorphWeights))),
            };
            // Validate the merged result, so an unset selection or an unset frozen pose is judged by what remains.
            if changes_sample {
                check_sample(&state, scene, &placement_id, &ovr)?;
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
