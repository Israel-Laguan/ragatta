//! Named poses of a library asset (T-052): create or edit one through `Diff::UpsertPose`, so it is validated against the
//! rig and undoable. Edits are scene-local poses (T-065): they shadow the library pose of the same id, are saved with the
//! session by `save_session` (or autosave), and are never written back to the library file.

use super::{ApiResult, Service};
use ragatta_core::{Diff, NamedPose, ReconcileError};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct UpsertPoseReq {
    /// Defaults to the pose's current label (kept by `replace` too), or its id for a new pose.
    pub label: Option<String>,
    /// bone name -> local Euler XYZ degrees (names go through the asset's `boneMap`). Listed bones are set; other bones keep
    /// their value. A `null` value removes that bone's override.
    #[serde(default)]
    pub bone_overrides: BTreeMap<String, Option<[f32; 3]>>,
    /// Added to the translation of the model's root node, in that node's local space (the file's units, not necessarily metres).
    pub root_offset: Option<[f32; 3]>,
    /// One of the asset's clips: the pose is that clip's skeleton with the bone overrides on top.
    pub source_clip: Option<String>,
    /// With `source_clip`: freeze the clip at this time. Omitted: a new or replaced pose keeps playing; an edit that changes
    /// `source_clip` to another clip unfreezes it; any other edit keeps the pose's current value.
    pub sample_time_sec: Option<f32>,
    /// true: start from an empty pose instead of the current one (this is how to clear `source_clip`, `sample_time_sec` or `root_offset`).
    #[serde(default)]
    pub replace: bool,
}

impl Service {
    pub fn upsert_pose(&self, asset_id: String, pose_id: String, r: UpsertPoseReq) -> ApiResult {
        let mut saved = None;
        self.dispatch_with(|state| {
            let asset = state.library.get(&asset_id).ok_or_else(|| ReconcileError::UnknownAsset(asset_id.clone()))?;
            let scene = state.active_scene().ok_or(ReconcileError::NoActiveScene)?;
            // The scene's pose, else the library pose it will shadow.
            let stored = scene.pose(asset, &pose_id);
            let old = stored.filter(|_| !r.replace);
            let mut bones = old.map(|p| p.legacy_euler.clone()).unwrap_or_default();
            for (bone, v) in &r.bone_overrides {
                match v {
                    Some(v) => bones.insert(bone.clone(), *v),
                    None => bones.remove(bone),
                };
            }
            let pose = NamedPose {
                id: pose_id.clone(),
                label: r.label.clone().or_else(|| stored.map(|p| p.label.clone())).unwrap_or_else(|| pose_id.clone()),
                source_clip: r.source_clip.clone().or_else(|| old.and_then(|p| p.source_clip.clone())),
                // A new clip must not inherit the old clip's frozen time.
                sample_time_sec: r
                    .sample_time_sec
                    .or_else(|| old.filter(|p| r.source_clip.is_none() || r.source_clip == p.source_clip).and_then(|p| p.sample_time_sec)),
                legacy_euler: bones,
                euler_hints: old.map(|p| p.euler_hints.clone()).unwrap_or_default(),
                rotations: old.map(|p| p.rotations.clone()).unwrap_or_default(),
                node_rotations: old.map(|p| p.node_rotations.clone()).unwrap_or_default(),
                root_offset: r.root_offset.or_else(|| old.map(|p| p.root_offset)).unwrap_or_default(),
            };
            let mut pose = pose;
            for key in r.bone_overrides.keys() {
                let node = asset.legacy_map.get(key).map_or(key.as_str(), |t| t.node());
                pose.euler_hints.remove(key);
                if let Some(b) = asset.resolve_joint(node) {
                    pose.rotations.remove(&b);
                }
                pose.node_rotations.remove(node);
            }
            pose.upgrade(asset).map_err(ReconcileError::Invalid)?;
            let mut json = serde_json::to_value(&pose).map_err(|e| ReconcileError::Invalid(e.to_string()))?;
            json["boneOverrides"] = json!(pose.euler_overrides(asset));
            saved = Some(json);
            Ok(Diff::UpsertPose { asset_id: asset_id.clone(), pose })
        })?;
        Ok(json!({ "assetId": asset_id, "pose": saved }))
    }
}
