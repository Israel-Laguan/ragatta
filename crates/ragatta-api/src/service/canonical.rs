//! Canonical rig profile generation, FK verification, canonical poses/clips (T-090, T-091, T-092).

use super::{ApiError, ApiResult, Service};
use ragatta_capture::canonical::{check_canonical_fk, extract_skeleton, generate_scoped_profile, import_canonical_clip};
use ragatta_capture::rebake::{Proportions, rebake_character};
use ragatta_core::canonical::{CanonicalPose, FkCheckReport};
use ragatta_core::{Diff, ReconcileError};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct CheckCanonicalFkReq {
    pub asset_id: String,
    pub pose_id: Option<String>,
    pub pose: Option<CanonicalPose>,
    pub s013_pose: Option<Value>,
    pub clip_id: Option<String>,
    pub time_sec: Option<f32>,
    #[serde(default)]
    pub all_frames: bool,
    pub threshold_deg: Option<f32>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct UpsertCanonicalPoseReq {
    pub label: Option<String>,
    pub pose: Option<CanonicalPose>,
    pub s013_pose: Option<Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ImportCanonicalClipReq {
    pub path: String,
    pub clip_id: String,
    pub animation_name: Option<String>,
    pub label: Option<String>,
    #[serde(default = "yes")]
    pub looping: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RebakeCharacterReq {
    pub height: Option<f32>,
    pub arms: Option<f32>,
    pub legs: Option<f32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetPlacementAssetReq {
    pub asset_id: String,
}

impl Service {
    pub fn generate_rig_profile(&self, asset_id: String) -> ApiResult {
        let state = self.bus.state();
        let asset =
            state.library.get(&asset_id).ok_or_else(|| ApiError::from(ragatta_bus::DispatchError::Rejected(ReconcileError::UnknownAsset(asset_id.clone()))))?;
        if asset.source_uri.starts_with("builtin:") {
            return Err(ApiError::bad(format!("asset `{asset_id}` is a builtin and has no glTF skeleton")));
        }
        let profile = generate_scoped_profile(Path::new(&asset.source_uri), &asset.joint_nodes(), asset.source_node.as_deref()).map_err(ApiError::bad)?;
        let missing = profile.missing_core_bones.clone();
        let mapped_count = profile.bones.len();
        let source_uri = asset.source_uri.clone();
        let content_hash = asset.content_hash.clone();
        let bone_map = asset.legacy_map.clone();
        self.dispatch_with(|state| {
            let current = state.library.get(&asset_id).ok_or_else(|| ReconcileError::UnknownAsset(asset_id.clone()))?;
            if current.source_uri != source_uri || current.content_hash != content_hash || current.legacy_map != bone_map {
                return Err(ReconcileError::Invalid(format!("asset `{asset_id}` changed while its rig profile was generated; retry generation")));
            }
            Ok(Diff::SetRigProfile { asset_id: asset_id.clone(), profile: profile.clone() })
        })?;
        Ok(json!({
            "assetId": asset_id,
            "mappedBones": mapped_count,
            "missingCoreBones": missing,
            "rigProfile": profile,
        }))
    }

    pub fn check_canonical_fk(&self, r: CheckCanonicalFkReq) -> ApiResult {
        let state = self.bus.state();
        let asset = state
            .library
            .get(&r.asset_id)
            .ok_or_else(|| ApiError::from(ragatta_bus::DispatchError::Rejected(ReconcileError::UnknownAsset(r.asset_id.clone()))))?;
        let profile =
            asset.rig_profile.as_ref().ok_or_else(|| ApiError::bad(format!("asset `{}` has no rigProfile; run generate_rig_profile first", r.asset_id)))?;
        let skel = extract_skeleton(Path::new(&asset.source_uri)).map_err(ApiError::bad)?;
        let threshold = r.threshold_deg.unwrap_or(2.0);

        if let Some(clip_id) = &r.clip_id {
            let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
            let clip = scene.canonical_clips.get(clip_id).ok_or_else(|| ApiError::bad(format!("unknown canonical clip `{clip_id}`")))?;
            if r.all_frames {
                let mut worst_err = 0.0_f32;
                let mut worst_time = 0.0_f32;
                let mut all_passed = true;
                let mut unwrapped = clip.clone();
                unwrapped.looping = false;
                for &t in &clip.sample_times_sec {
                    let pose = unwrapped.sample(t);
                    let rep = check_canonical_fk(&skel, profile, &pose, threshold).map_err(ApiError::bad)?;
                    if !rep.passed {
                        all_passed = false;
                    }
                    if rep.max_error_deg > worst_err {
                        worst_err = rep.max_error_deg;
                        worst_time = t;
                    }
                }
                return Ok(json!({
                    "passed": all_passed,
                    "thresholdDeg": threshold,
                    "frameCount": clip.sample_times_sec.len(),
                    "maxErrorDeg": worst_err,
                    "worstTimeSec": worst_time,
                    "missingCoreBones": profile.missing_core_bones,
                }));
            }
            let pose = clip.sample(r.time_sec.unwrap_or(0.0));
            let rep: FkCheckReport = check_canonical_fk(&skel, profile, &pose, threshold).map_err(ApiError::bad)?;
            return serde_json::to_value(rep).map_err(|e| ApiError::new(500, "serialization", e.to_string()));
        }

        let pose = if let Some(p) = r.pose {
            p
        } else if let Some(s013) = &r.s013_pose {
            CanonicalPose::from_s013_json("inline", "Inline", s013).map_err(ApiError::bad)?
        } else if let Some(pid) = &r.pose_id {
            let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
            scene.canonical_poses.get(pid).cloned().ok_or_else(|| ApiError::bad(format!("unknown canonical pose `{pid}`")))?
        } else {
            CanonicalPose { id: "t-pose".into(), label: "T-Pose".into(), ..Default::default() }
        };

        let rep = check_canonical_fk(&skel, profile, &pose, threshold).map_err(ApiError::bad)?;
        serde_json::to_value(rep).map_err(|e| ApiError::new(500, "serialization", e.to_string()))
    }

    pub fn upsert_canonical_pose(&self, id: String, r: UpsertCanonicalPoseReq) -> ApiResult {
        let pose = if let Some(mut p) = r.pose {
            p.id = id.clone();
            if let Some(l) = r.label {
                p.label = l;
            }
            p
        } else if let Some(s013) = &r.s013_pose {
            CanonicalPose::from_s013_json(&id, r.label.unwrap_or_else(|| id.clone()), s013).map_err(ApiError::bad)?
        } else {
            return Err(ApiError::bad("provide either `pose` or `s013_pose`"));
        };
        self.dispatch(Diff::UpsertCanonicalPose { pose: pose.clone() })?;
        Ok(json!({ "pose": pose }))
    }

    pub fn import_canonical_clip(&self, r: ImportCanonicalClipReq) -> ApiResult {
        let clip = import_canonical_clip(Path::new(&r.path), r.clip_id.clone(), r.animation_name.as_deref(), r.label, r.looping, &Default::default())
            .map_err(ApiError::bad)?;
        self.dispatch(Diff::UpsertCanonicalClip { clip: clip.clone() })?;
        Ok(json!({ "clip": clip }))
    }

    pub fn rebake_character(&self, asset_id: String, r: RebakeCharacterReq) -> ApiResult {
        let state = self.bus.state();
        let asset = state
            .library
            .get(&asset_id)
            .ok_or_else(|| ApiError::from(ragatta_bus::DispatchError::Rejected(ReconcileError::UnknownAsset(asset_id.clone()))))?
            .clone();
        let asm_ovr = state.active_scene().and_then(|s| s.assembly_overrides.get(&asset_id)).cloned();
        let proportions = Proportions { height: r.height.unwrap_or(1.0), arms: r.arms.unwrap_or(1.0), legs: r.legs.unwrap_or(1.0) };
        let res = rebake_character(&self.blobs, self.blobs.root(), &asset, proportions, asm_ovr.as_ref()).map_err(|error| match error {
            ragatta_capture::rebake::RebakeError::Invalid(message) => ApiError::bad(message),
            ragatta_capture::rebake::RebakeError::Storage(message) => ApiError::new(500, "rebakeStorage", message),
        })?;
        self.dispatch(Diff::ImportAsset { asset: res.asset.clone() })?;
        Ok(json!({
            "asset": res.asset,
            "ibmMaxResidual": res.ibm_max_residual,
            "cacheHit": res.cache_hit,
        }))
    }

    pub fn set_placement_asset(&self, placement_id: String, r: SetPlacementAssetReq) -> ApiResult {
        let scene_id = self.bus.state().active_scene_id.clone().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        self.dispatch(Diff::SetPlacementAsset { scene_id, placement_id: placement_id.clone(), asset_id: r.asset_id.clone() })?;
        Ok(json!({ "placementId": placement_id, "assetId": r.asset_id }))
    }
}
