//! Scene-local poses (T-065) and seeded standing variation (T-063).
//! A scene's `poseOverrides` shadow library poses of the same id, so pose edits travel with the session file and never touch
//! the library. A `poseVariation` on a placement or group adds deterministic per-joint Euler offsets on top of whatever the
//! placement shows (a pose, a clip, or the rest pose); clip sample times are not touched.

use crate::diff::{ReconcileError, SideEffect};
use crate::model::{AppState, AssetDef, AssetId, NamedPose, Placement, SceneDoc, Vec3Arr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Largest allowed `maxDeg`: a bigger offset would wrap past a half turn.
pub const MAX_VARIATION_DEG: f32 = 180.0;

/// Seeded random offsets for some joints: each listed joint gets an independent signed offset in `-maxDeg..=maxDeg` on each
/// local axis, drawn from `seed` and the placement's id (so reordering a crowd keeps every placement's result).
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PoseVariation {
    pub seed: u64,
    /// Degrees, in `0..=180`.
    pub max_deg: f32,
    /// Canonical bone names (mapped through each asset's `boneMap`); a joint a rig does not have is skipped.
    pub joints: Vec<String>,
}

impl PoseVariation {
    pub fn validate(&self) -> Result<(), String> {
        if !self.max_deg.is_finite() || !(0.0..=MAX_VARIATION_DEG).contains(&self.max_deg) {
            return Err(format!("poseVariation: maxDeg must be finite and in 0..={MAX_VARIATION_DEG}"));
        }
        if self.joints.iter().any(|j| j.trim().is_empty()) {
            return Err("poseVariation: joint names must not be empty".into());
        }
        Ok(())
    }

    /// Joint -> Euler XYZ degrees for `placement_id`. `layer` keeps a group's and a placement's offsets independent when they
    /// share a seed.
    pub fn offsets(&self, layer: &str, placement_id: &str) -> BTreeMap<String, Vec3Arr> {
        self.joints.iter().map(|j| (j.clone(), std::array::from_fn(|axis| unit(self.seed, [layer, placement_id, j], axis as u64) * self.max_deg))).collect()
    }
}

/// A stable value in `-1..1` (std's hashers may change between Rust releases; a saved scene must render the same later).
fn unit(seed: u64, parts: [&str; 3], axis: u64) -> f32 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325; // FNV-1a
    for b in parts.iter().flat_map(|p| p.bytes().chain([0])) {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    let mut z = h ^ seed.rotate_left(29) ^ axis.wrapping_mul(0x9e37_79b9_7f4a_7c15); // splitmix64 finalizer
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

impl SceneDoc {
    /// Pose `id` of `asset`: this scene's override, else the library's.
    pub fn pose<'a>(&'a self, asset: &'a AssetDef, id: &str) -> Option<&'a NamedPose> {
        self.pose_overrides.get(&asset.id).and_then(|m| m.get(id)).or_else(|| asset.poses.get(id))
    }

    /// `AssetDef::plays_clip` with this scene's pose overrides and canonical clips.
    pub fn plays_clip(&self, asset: &AssetDef, selection: &str) -> bool {
        if let Some(id) = crate::canonical::parse_canonical_clip_id(selection) {
            return self.canonical_clips.contains_key(id);
        }
        asset.plays_clip_with(self.pose(asset, selection), selection)
    }

    /// Pose ids a placement of `asset` can select: library and scene poses, then clips.
    pub fn pose_ids<'a>(&'a self, asset: &'a AssetDef) -> impl Iterator<Item = &'a String> {
        let scene = self.pose_overrides.get(&asset.id).into_iter().flat_map(|m| m.keys()).filter(|id| !asset.poses.contains_key(*id));
        asset.poses.keys().chain(scene).chain(&asset.clips)
    }

    /// Canonical joint -> summed offsets of `p`'s group variation and its own.
    pub fn pose_variation(&self, p: &Placement) -> BTreeMap<String, Vec3Arr> {
        let group = p.group.as_ref().and_then(|g| self.groups.get(g)).and_then(|g| g.pose_variation.as_ref()).map(|v| v.offsets("group", &p.id));
        let own = p.pose_variation.as_ref().map(|v| v.offsets("placement", &p.id));
        let mut out = BTreeMap::new();
        for (joint, r) in group.into_iter().chain(own).flatten() {
            let e: &mut Vec3Arr = out.entry(joint).or_default();
            (0..3).for_each(|i| e[i] += r[i]);
        }
        out
    }
}

pub(crate) fn validate_variation(v: Option<&PoseVariation>) -> Result<(), ReconcileError> {
    v.map_or(Ok(()), |v| v.validate().map_err(ReconcileError::Invalid))
}

/// Checks a scene pose against its asset the way a library pose is checked (finite values, rig conflicts, clip membership).
fn check_pose(asset: &AssetDef, pose: &NamedPose) -> Result<(), ReconcileError> {
    let finite = pose.root_offset.iter().chain(pose.legacy_euler.values().flatten()).chain(pose.sample_time_sec.iter()).all(|v| v.is_finite());
    if !finite {
        return Err(ReconcileError::Invalid(format!("pose `{}`: non-finite value", pose.id)));
    }
    let mut probe = AssetDef { poses: BTreeMap::new(), ..asset.clone() };
    probe.poses.insert(pose.id.clone(), pose.clone());
    probe.validate_rigging().map_err(ReconcileError::Invalid)
}

/// Every scene pose of a known asset must pass `check_pose`; poses of a missing asset are kept (the asset may come back).
pub(crate) fn validate_scene_poses(scene: &SceneDoc, library: &BTreeMap<AssetId, AssetDef>) -> Result<(), ReconcileError> {
    for (asset_id, poses) in &scene.pose_overrides {
        if let Some(asset) = library.get(asset_id) {
            check_poses(asset, poses)?;
        }
    }
    Ok(())
}

/// `Diff::ImportAsset`: scene poses kept for this asset id must still fit the incoming asset (its clips and rig), or a
/// saved scene would stop loading.
pub(crate) fn validate_import(s: &AppState, asset: &AssetDef) -> Result<(), ReconcileError> {
    s.scenes.values().filter_map(|scene| scene.pose_overrides.get(&asset.id)).try_for_each(|poses| check_poses(asset, poses))
}

fn check_poses(asset: &AssetDef, poses: &BTreeMap<String, NamedPose>) -> Result<(), ReconcileError> {
    for (id, pose) in poses {
        if *id != pose.id {
            return Err(ReconcileError::Invalid(format!("poseOverrides `{}`: key `{id}` differs from pose id `{}`", asset.id, pose.id)));
        }
        check_pose(asset, pose)?;
    }
    Ok(())
}

/// `Diff::UpsertPose`: the pose lands in the active scene; the library is never written.
pub(crate) fn upsert(s: &mut AppState, asset_id: AssetId, mut pose: NamedPose) -> Result<Vec<SideEffect>, ReconcileError> {
    let asset = s.library.get(&asset_id).ok_or_else(|| ReconcileError::UnknownAsset(asset_id.clone()))?;
    pose.upgrade(asset).map_err(ReconcileError::Invalid)?;
    check_pose(asset, &pose)?;
    let scene_id = s.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
    let scene = s.scenes.get_mut(&scene_id).ok_or(ReconcileError::NoActiveScene)?;
    scene.pose_overrides.entry(asset_id).or_default().insert(pose.id.clone(), pose);
    Ok(vec![SideEffect::RebuildProjection])
}

impl AssetDef {
    pub fn resolve_joint(&self, name: &str) -> Option<crate::CanonicalBone> {
        let profile = self.rig_profile.as_ref()?;
        crate::CanonicalBone::from_str_any(name)
            .filter(|b| profile.bones.contains_key(b))
            .or_else(|| profile.bones.iter().find(|(_, b)| b.node_name == name).map(|(b, _)| *b))
    }

    pub fn joint_nodes(&self) -> BTreeMap<String, crate::BoneTarget> {
        let mut nodes = self.legacy_map.clone();
        if let Some(profile) = &self.rig_profile {
            for (&bone, bp) in &profile.bones {
                nodes.entry(bone.crosswalk_name().into()).or_insert_with(|| crate::BoneTarget::Node(bp.node_name.clone()));
            }
        }
        nodes
    }

    pub fn upgrade_poses(&mut self) -> Result<(), String> {
        self.validate_rigging()?;
        if self.rig_profile.is_none() {
            return Ok(());
        }
        let mut poses = self.poses.clone();
        for pose in poses.values_mut() {
            pose.upgrade(self)?;
        }
        self.poses = poses;
        Ok(())
    }
}

impl NamedPose {
    /// A clip layer multiplies the existing joint rotation on the right. Conjugating
    /// through R_bone converts just that delta, without replacing the underlying clip.
    pub fn upgrade(&mut self, asset: &AssetDef) -> Result<(), String> {
        use glam::{EulerRot, Quat};
        let Some(profile) = &asset.rig_profile else { return Ok(()) };
        for (name, degrees) in std::mem::take(&mut self.legacy_euler) {
            self.euler_hints.insert(name.clone(), degrees);
            let target = asset.legacy_map.get(&name);
            let node = target.map_or(name.as_str(), |t| t.node());
            let [x, y, z] = target.map_or(degrees, |t| t.apply(degrees)).map(f32::to_radians);
            let raw = Quat::from_euler(EulerRot::XYZ, x, y, z);
            let clash = if let Some(b) = asset.resolve_joint(node) {
                let r = Quat::from_array(profile.bones[&b].corrected_rest_frame).normalize();
                self.rotations.insert(b, (r * raw * r.inverse()).normalize().to_array()).is_some()
            } else {
                self.node_rotations.insert(node.into(), raw.to_array()).is_some()
            };
            if clash {
                return Err(format!("pose {}: duplicate node {node}", self.id));
            }
        }
        Ok(())
    }

    /// Recover the original angle convention only while it still describes the stored rotation.
    pub fn euler_overrides(&self, asset: &AssetDef) -> BTreeMap<String, crate::Vec3Arr> {
        use glam::{EulerRot, Quat};
        let mut result = self.legacy_euler.clone();
        let mut local = self.local_deltas(asset);
        for (key, &angles) in &self.euler_hints {
            let target = asset.legacy_map.get(key);
            let node = target.map_or(key.as_str(), |t| t.node());
            let resolved = asset.resolve_joint(node).and_then(|b| asset.rig_profile.as_ref()?.bones.get(&b)).map_or(node, |b| b.node_name.as_str());
            let [x, y, z] = target.map_or(angles, |t| t.apply(angles)).map(f32::to_radians);
            let q = Quat::from_euler(EulerRot::XYZ, x, y, z);
            if local.get(resolved).is_some_and(|v| q.dot(Quat::from_array(*v).normalize()).abs() > 0.999999) {
                local.remove(resolved);
                result.insert(key.clone(), angles);
            }
        }
        for (node, q) in local {
            let (x, y, z) = Quat::from_array(q).normalize().to_euler(EulerRot::XYZ);
            let key = asset.resolve_joint(&node).map_or(node, |b| b.crosswalk_name().to_string());
            result.insert(key, [x, y, z].map(f32::to_degrees));
        }
        result
    }

    pub fn local_deltas(&self, asset: &AssetDef) -> BTreeMap<String, crate::QuatArr> {
        let mut nodes = self.node_rotations.clone();
        if let Some(profile) = &asset.rig_profile {
            for (b, q) in &self.rotations {
                if let Some(bp) = profile.bones.get(b) {
                    let r = glam::Quat::from_array(bp.corrected_rest_frame).normalize();
                    nodes.insert(bp.node_name.clone(), (r.inverse() * glam::Quat::from_array(*q) * r).normalize().to_array());
                }
            }
        }
        nodes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(seed: u64, joints: &[&str]) -> PoseVariation {
        PoseVariation { seed, max_deg: 10.0, joints: joints.iter().map(|j| j.to_string()).collect() }
    }

    #[test]
    fn offsets_are_repeatable_bounded_and_vary_by_id_seed_and_layer() {
        let a = v(7, &["head", "neck"]);
        let one = a.offsets("placement", "p1");
        assert_eq!(one, a.offsets("placement", "p1"));
        assert_ne!(one, a.offsets("placement", "p2"));
        assert_ne!(one, v(8, &["head", "neck"]).offsets("placement", "p1"));
        assert_ne!(one, a.offsets("group", "p1"));
        assert!(one.values().flatten().all(|d| d.abs() <= 10.0));
        // Axes are independent draws.
        assert!(one.values().all(|r| r[0] != r[1] && r[1] != r[2]));
    }

    #[test]
    fn offsets_spread_over_the_whole_range() {
        let a = PoseVariation { seed: 1, max_deg: 1.0, joints: vec!["head".into()] };
        let draws: Vec<f32> = (0..400).flat_map(|i| a.offsets("placement", &format!("p{i}"))["head"]).collect();
        let neg = draws.iter().filter(|d| **d < 0.0).count();
        assert!((500..700).contains(&neg), "signs are balanced: {neg}/1200 negative");
        assert!(draws.iter().any(|d| *d > 0.9) && draws.iter().any(|d| *d < -0.9));
    }

    #[test]
    fn validation_rejects_bad_ranges_and_names() {
        assert!(v(1, &["head"]).validate().is_ok());
        assert!(PoseVariation { max_deg: f32::NAN, ..v(1, &["head"]) }.validate().is_err());
        assert!(PoseVariation { max_deg: 181.0, ..v(1, &["head"]) }.validate().is_err());
        assert!(PoseVariation { max_deg: -1.0, ..v(1, &["head"]) }.validate().is_err());
        assert!(v(1, &[" "]).validate().is_err());
    }
}
