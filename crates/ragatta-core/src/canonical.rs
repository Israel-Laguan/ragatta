//! Canonical humanoid skeleton v1 (T-090): renderer-independent bone contract,
//! quaternion pose/clip math, S-013 Euler JSON import, `RigProfile` retargeting,
//! and independent FK verification.
//!
//! Coordinate convention: right-handed, `+X` subject-left, `+Y` up, `+Z` forward.
//! In T-pose every canonical bone has identity `[0, 0, 0, 1]` local and world rotation.

use crate::model::Vec3Arr;
use glam::{EulerRot, Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Normalized XYZW quaternion `[x, y, z, w]`.
pub type QuatArr = [f32; 4];

pub const CANONICAL_POSE_PREFIX: &str = "canonical:pose/";
pub const CANONICAL_CLIP_PREFIX: &str = "canonical:clip/";

pub fn parse_canonical_pose_id(selection: &str) -> Option<&str> {
    selection.strip_prefix(CANONICAL_POSE_PREFIX)
}

pub fn parse_canonical_clip_id(selection: &str) -> Option<&str> {
    selection.strip_prefix(CANONICAL_CLIP_PREFIX)
}

/// VRM 1.0 humanoid bone set using S-013/S-015 crosswalk names.
/// 17 required core bones + optional eyes and 30 finger phalanges.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CanonicalBone {
    #[serde(rename = "pelvis")]
    Pelvis,
    #[serde(rename = "spine")]
    Spine,
    #[serde(rename = "chest")]
    Chest,
    #[serde(rename = "neck")]
    Neck,
    #[serde(rename = "head")]
    Head,
    #[serde(rename = "upper_arm.L")]
    LeftUpperArm,
    #[serde(rename = "forearm.L")]
    LeftForearm,
    #[serde(rename = "hand.L")]
    LeftHand,
    #[serde(rename = "upper_arm.R")]
    RightUpperArm,
    #[serde(rename = "forearm.R")]
    RightForearm,
    #[serde(rename = "hand.R")]
    RightHand,
    #[serde(rename = "thigh.L")]
    LeftThigh,
    #[serde(rename = "shin.L")]
    LeftShin,
    #[serde(rename = "foot.L")]
    LeftFoot,
    #[serde(rename = "thigh.R")]
    RightThigh,
    #[serde(rename = "shin.R")]
    RightShin,
    #[serde(rename = "foot.R")]
    RightFoot,
    // Optional eyes
    #[serde(rename = "eye.L")]
    LeftEye,
    #[serde(rename = "eye.R")]
    RightEye,
    // Optional left fingers
    #[serde(rename = "thumb_proximal.L")]
    LeftThumbProximal,
    #[serde(rename = "thumb_intermediate.L")]
    LeftThumbIntermediate,
    #[serde(rename = "thumb_distal.L")]
    LeftThumbDistal,
    #[serde(rename = "index_proximal.L")]
    LeftIndexProximal,
    #[serde(rename = "index_intermediate.L")]
    LeftIndexIntermediate,
    #[serde(rename = "index_distal.L")]
    LeftIndexDistal,
    #[serde(rename = "middle_proximal.L")]
    LeftMiddleProximal,
    #[serde(rename = "middle_intermediate.L")]
    LeftMiddleIntermediate,
    #[serde(rename = "middle_distal.L")]
    LeftMiddleDistal,
    #[serde(rename = "ring_proximal.L")]
    LeftRingProximal,
    #[serde(rename = "ring_intermediate.L")]
    LeftRingIntermediate,
    #[serde(rename = "ring_distal.L")]
    LeftRingDistal,
    #[serde(rename = "little_proximal.L")]
    LeftLittleProximal,
    #[serde(rename = "little_intermediate.L")]
    LeftLittleIntermediate,
    #[serde(rename = "little_distal.L")]
    LeftLittleDistal,
    // Optional right fingers
    #[serde(rename = "thumb_proximal.R")]
    RightThumbProximal,
    #[serde(rename = "thumb_intermediate.R")]
    RightThumbIntermediate,
    #[serde(rename = "thumb_distal.R")]
    RightThumbDistal,
    #[serde(rename = "index_proximal.R")]
    RightIndexProximal,
    #[serde(rename = "index_intermediate.R")]
    RightIndexIntermediate,
    #[serde(rename = "index_distal.R")]
    RightIndexDistal,
    #[serde(rename = "middle_proximal.R")]
    RightMiddleProximal,
    #[serde(rename = "middle_intermediate.R")]
    RightMiddleIntermediate,
    #[serde(rename = "middle_distal.R")]
    RightMiddleDistal,
    #[serde(rename = "ring_proximal.R")]
    RightRingProximal,
    #[serde(rename = "ring_intermediate.R")]
    RightRingIntermediate,
    #[serde(rename = "ring_distal.R")]
    RightRingDistal,
    #[serde(rename = "little_proximal.R")]
    RightLittleProximal,
    #[serde(rename = "little_intermediate.R")]
    RightLittleIntermediate,
    #[serde(rename = "little_distal.R")]
    RightLittleDistal,
}

impl CanonicalBone {
    /// The 17 required core humanoid bones.
    pub const CORE_BONES: [Self; 17] = [
        Self::Pelvis,
        Self::Spine,
        Self::Chest,
        Self::Neck,
        Self::Head,
        Self::LeftUpperArm,
        Self::LeftForearm,
        Self::LeftHand,
        Self::RightUpperArm,
        Self::RightForearm,
        Self::RightHand,
        Self::LeftThigh,
        Self::LeftShin,
        Self::LeftFoot,
        Self::RightThigh,
        Self::RightShin,
        Self::RightFoot,
    ];

    pub fn is_core(self) -> bool {
        Self::CORE_BONES.contains(&self)
    }

    pub fn parent(self) -> Option<Self> {
        use CanonicalBone::*;
        Some(match self {
            Pelvis => return None,
            Spine => Pelvis,
            Chest => Spine,
            Neck => Chest,
            Head => Neck,
            LeftUpperArm | RightUpperArm => Chest,
            LeftForearm => LeftUpperArm,
            LeftHand => LeftForearm,
            RightForearm => RightUpperArm,
            RightHand => RightForearm,
            LeftThigh | RightThigh => Pelvis,
            LeftShin => LeftThigh,
            LeftFoot => LeftShin,
            RightShin => RightThigh,
            RightFoot => RightShin,
            LeftEye | RightEye => Head,
            LeftThumbProximal | LeftIndexProximal | LeftMiddleProximal | LeftRingProximal | LeftLittleProximal => LeftHand,
            LeftThumbIntermediate => LeftThumbProximal,
            LeftThumbDistal => LeftThumbIntermediate,
            LeftIndexIntermediate => LeftIndexProximal,
            LeftIndexDistal => LeftIndexIntermediate,
            LeftMiddleIntermediate => LeftMiddleProximal,
            LeftMiddleDistal => LeftMiddleIntermediate,
            LeftRingIntermediate => LeftRingProximal,
            LeftRingDistal => LeftRingIntermediate,
            LeftLittleIntermediate => LeftLittleProximal,
            LeftLittleDistal => LeftLittleIntermediate,
            RightThumbProximal | RightIndexProximal | RightMiddleProximal | RightRingProximal | RightLittleProximal => RightHand,
            RightThumbIntermediate => RightThumbProximal,
            RightThumbDistal => RightThumbIntermediate,
            RightIndexIntermediate => RightIndexProximal,
            RightIndexDistal => RightIndexIntermediate,
            RightMiddleIntermediate => RightMiddleProximal,
            RightMiddleDistal => RightMiddleIntermediate,
            RightRingIntermediate => RightRingProximal,
            RightRingDistal => RightRingIntermediate,
            RightLittleIntermediate => RightLittleProximal,
            RightLittleDistal => RightLittleIntermediate,
        })
    }

    pub fn crosswalk_name(self) -> &'static str {
        use CanonicalBone::*;
        match self {
            Pelvis => "pelvis",
            Spine => "spine",
            Chest => "chest",
            Neck => "neck",
            Head => "head",
            LeftUpperArm => "upper_arm.L",
            LeftForearm => "forearm.L",
            LeftHand => "hand.L",
            RightUpperArm => "upper_arm.R",
            RightForearm => "forearm.R",
            RightHand => "hand.R",
            LeftThigh => "thigh.L",
            LeftShin => "shin.L",
            LeftFoot => "foot.L",
            RightThigh => "thigh.R",
            RightShin => "shin.R",
            RightFoot => "foot.R",
            LeftEye => "eye.L",
            RightEye => "eye.R",
            LeftThumbProximal => "thumb_proximal.L",
            LeftThumbIntermediate => "thumb_intermediate.L",
            LeftThumbDistal => "thumb_distal.L",
            LeftIndexProximal => "index_proximal.L",
            LeftIndexIntermediate => "index_intermediate.L",
            LeftIndexDistal => "index_distal.L",
            LeftMiddleProximal => "middle_proximal.L",
            LeftMiddleIntermediate => "middle_intermediate.L",
            LeftMiddleDistal => "middle_distal.L",
            LeftRingProximal => "ring_proximal.L",
            LeftRingIntermediate => "ring_intermediate.L",
            LeftRingDistal => "ring_distal.L",
            LeftLittleProximal => "little_proximal.L",
            LeftLittleIntermediate => "little_intermediate.L",
            LeftLittleDistal => "little_distal.L",
            RightThumbProximal => "thumb_proximal.R",
            RightThumbIntermediate => "thumb_intermediate.R",
            RightThumbDistal => "thumb_distal.R",
            RightIndexProximal => "index_proximal.R",
            RightIndexIntermediate => "index_intermediate.R",
            RightIndexDistal => "index_distal.R",
            RightMiddleProximal => "middle_proximal.R",
            RightMiddleIntermediate => "middle_intermediate.R",
            RightMiddleDistal => "middle_distal.R",
            RightRingProximal => "ring_proximal.R",
            RightRingIntermediate => "ring_intermediate.R",
            RightRingDistal => "ring_distal.R",
            RightLittleProximal => "little_proximal.R",
            RightLittleIntermediate => "little_intermediate.R",
            RightLittleDistal => "little_distal.R",
        }
    }

    pub fn vrm_name(self) -> &'static str {
        use CanonicalBone::*;
        match self {
            Pelvis => "hips",
            Spine => "spine",
            Chest => "chest",
            Neck => "neck",
            Head => "head",
            LeftUpperArm => "leftUpperArm",
            LeftForearm => "leftLowerArm",
            LeftHand => "leftHand",
            RightUpperArm => "rightUpperArm",
            RightForearm => "rightLowerArm",
            RightHand => "rightHand",
            LeftThigh => "leftUpperLeg",
            LeftShin => "leftLowerLeg",
            LeftFoot => "leftFoot",
            RightThigh => "rightUpperLeg",
            RightShin => "rightLowerLeg",
            RightFoot => "rightFoot",
            LeftEye => "leftEye",
            RightEye => "rightEye",
            LeftThumbProximal => "leftThumbMetacarpal",
            LeftThumbIntermediate => "leftThumbProximal",
            LeftThumbDistal => "leftThumbDistal",
            LeftIndexProximal => "leftIndexProximal",
            LeftIndexIntermediate => "leftIndexIntermediate",
            LeftIndexDistal => "leftIndexDistal",
            LeftMiddleProximal => "leftMiddleProximal",
            LeftMiddleIntermediate => "leftMiddleIntermediate",
            LeftMiddleDistal => "leftMiddleDistal",
            LeftRingProximal => "leftRingProximal",
            LeftRingIntermediate => "leftRingIntermediate",
            LeftRingDistal => "leftRingDistal",
            LeftLittleProximal => "leftLittleProximal",
            LeftLittleIntermediate => "leftLittleIntermediate",
            LeftLittleDistal => "leftLittleDistal",
            RightThumbProximal => "rightThumbMetacarpal",
            RightThumbIntermediate => "rightThumbProximal",
            RightThumbDistal => "rightThumbDistal",
            RightIndexProximal => "rightIndexProximal",
            RightIndexIntermediate => "rightIndexIntermediate",
            RightIndexDistal => "rightIndexDistal",
            RightMiddleProximal => "rightMiddleProximal",
            RightMiddleIntermediate => "rightMiddleIntermediate",
            RightMiddleDistal => "rightMiddleDistal",
            RightRingProximal => "rightRingProximal",
            RightRingIntermediate => "rightRingIntermediate",
            RightRingDistal => "rightRingDistal",
            RightLittleProximal => "rightLittleProximal",
            RightLittleIntermediate => "rightLittleIntermediate",
            RightLittleDistal => "rightLittleDistal",
        }
    }

    /// Parses either S-013/S-015 crosswalk names (`upper_arm.L`) or VRM 1.0 names (`leftUpperArm`).
    pub fn from_str_any(s: &str) -> Option<Self> {
        use CanonicalBone::*;
        match s {
            "pelvis" | "hips" => Some(Pelvis),
            "spine" => Some(Spine),
            "chest" | "upperChest" => Some(Chest),
            "neck" => Some(Neck),
            "head" => Some(Head),
            "upper_arm.L" | "leftUpperArm" => Some(LeftUpperArm),
            "forearm.L" | "leftLowerArm" => Some(LeftForearm),
            "hand.L" | "leftHand" => Some(LeftHand),
            "upper_arm.R" | "rightUpperArm" => Some(RightUpperArm),
            "forearm.R" | "rightLowerArm" => Some(RightForearm),
            "hand.R" | "rightHand" => Some(RightHand),
            "thigh.L" | "leftUpperLeg" => Some(LeftThigh),
            "shin.L" | "leftLowerLeg" => Some(LeftShin),
            "foot.L" | "leftFoot" => Some(LeftFoot),
            "thigh.R" | "rightUpperLeg" => Some(RightThigh),
            "shin.R" | "rightLowerLeg" => Some(RightShin),
            "foot.R" | "rightFoot" => Some(RightFoot),
            "eye.L" | "leftEye" => Some(LeftEye),
            "eye.R" | "rightEye" => Some(RightEye),
            "thumb_proximal.L" | "leftThumbMetacarpal" => Some(LeftThumbProximal),
            "thumb_intermediate.L" | "leftThumbProximal" => Some(LeftThumbIntermediate),
            "thumb_distal.L" | "leftThumbDistal" => Some(LeftThumbDistal),
            "index_proximal.L" | "leftIndexProximal" => Some(LeftIndexProximal),
            "index_intermediate.L" | "leftIndexIntermediate" => Some(LeftIndexIntermediate),
            "index_distal.L" | "leftIndexDistal" => Some(LeftIndexDistal),
            "middle_proximal.L" | "leftMiddleProximal" => Some(LeftMiddleProximal),
            "middle_intermediate.L" | "leftMiddleIntermediate" => Some(LeftMiddleIntermediate),
            "middle_distal.L" | "leftMiddleDistal" => Some(LeftMiddleDistal),
            "ring_proximal.L" | "leftRingProximal" => Some(LeftRingProximal),
            "ring_intermediate.L" | "leftRingIntermediate" => Some(LeftRingIntermediate),
            "ring_distal.L" | "leftRingDistal" => Some(LeftRingDistal),
            "little_proximal.L" | "leftLittleProximal" => Some(LeftLittleProximal),
            "little_intermediate.L" | "leftLittleIntermediate" => Some(LeftLittleIntermediate),
            "little_distal.L" | "leftLittleDistal" => Some(LeftLittleDistal),
            "thumb_proximal.R" | "rightThumbMetacarpal" => Some(RightThumbProximal),
            "thumb_intermediate.R" | "rightThumbProximal" => Some(RightThumbIntermediate),
            "thumb_distal.R" | "rightThumbDistal" => Some(RightThumbDistal),
            "index_proximal.R" | "rightIndexProximal" => Some(RightIndexProximal),
            "index_intermediate.R" | "rightIndexIntermediate" => Some(RightIndexIntermediate),
            "index_distal.R" | "rightIndexDistal" => Some(RightIndexDistal),
            "middle_proximal.R" | "rightMiddleProximal" => Some(RightMiddleProximal),
            "middle_intermediate.R" | "rightMiddleIntermediate" => Some(RightMiddleIntermediate),
            "middle_distal.R" | "rightMiddleDistal" => Some(RightMiddleDistal),
            "ring_proximal.R" | "rightRingProximal" => Some(RightRingProximal),
            "ring_intermediate.R" | "rightRingIntermediate" => Some(RightRingIntermediate),
            "ring_distal.R" | "rightRingDistal" => Some(RightRingDistal),
            "little_proximal.R" | "rightLittleProximal" => Some(RightLittleProximal),
            "little_intermediate.R" | "rightLittleIntermediate" => Some(RightLittleIntermediate),
            "little_distal.R" | "rightLittleDistal" => Some(RightLittleDistal),
            _ => None,
        }
    }

    /// Canonical anatomical bone direction in T-pose (`+X` left, `+Y` up, `+Z` forward).
    pub fn canonical_direction(self) -> Vec3 {
        use CanonicalBone::*;
        match self {
            Pelvis | Spine | Chest | Neck | Head => Vec3::Y,
            LeftUpperArm
            | LeftForearm
            | LeftHand
            | LeftThumbProximal
            | LeftThumbIntermediate
            | LeftThumbDistal
            | LeftIndexProximal
            | LeftIndexIntermediate
            | LeftIndexDistal
            | LeftMiddleProximal
            | LeftMiddleIntermediate
            | LeftMiddleDistal
            | LeftRingProximal
            | LeftRingIntermediate
            | LeftRingDistal
            | LeftLittleProximal
            | LeftLittleIntermediate
            | LeftLittleDistal => Vec3::X,
            RightUpperArm
            | RightForearm
            | RightHand
            | RightThumbProximal
            | RightThumbIntermediate
            | RightThumbDistal
            | RightIndexProximal
            | RightIndexIntermediate
            | RightIndexDistal
            | RightMiddleProximal
            | RightMiddleIntermediate
            | RightMiddleDistal
            | RightRingProximal
            | RightRingIntermediate
            | RightRingDistal
            | RightLittleProximal
            | RightLittleIntermediate
            | RightLittleDistal => Vec3::NEG_X,
            LeftThigh | LeftShin | RightThigh | RightShin => Vec3::NEG_Y,
            LeftFoot | RightFoot | LeftEye | RightEye => Vec3::Z,
        }
    }
}

/// Canonical pose: normalized local quaternions relative to T-pose + hip-height-normalized root translation.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanonicalPose {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub rotations: BTreeMap<CanonicalBone, QuatArr>,
    #[serde(default)]
    pub root_translation_hip_units: Vec3Arr,
}

impl CanonicalPose {
    /// Imports an S-013 Euler XYZ degree pose JSON (`docs/spikes/pose.example.json`) into normalized quaternions.
    pub fn from_s013_json(id: impl Into<String>, label: impl Into<String>, value: &serde_json::Value) -> Result<Self, String> {
        let id = id.into();
        let label = label.into();
        let bones = value.get("bones").and_then(|b| b.as_object()).ok_or_else(|| "S-013 pose JSON must contain a `bones` object".to_string())?;
        let unit_scale = match value.get("units").and_then(|u| u.as_str()) {
            None | Some("deg") => 1.0_f32.to_radians(),
            Some("rad") => 1.0,
            Some(other) => return Err(format!("unsupported S-013 units `{other}`")),
        };
        let mut rotations = BTreeMap::new();
        for (name, arr) in bones {
            let bone = CanonicalBone::from_str_any(name).ok_or_else(|| format!("unknown S-013 bone `{name}`"))?;
            let xyz = arr.as_array().filter(|a| a.len() == 3).ok_or_else(|| format!("bone `{name}` must be [x, y, z]"))?;
            let x = xyz[0].as_f64().ok_or_else(|| format!("bone `{name}`: non-numeric x"))? as f32 * unit_scale;
            let y = xyz[1].as_f64().ok_or_else(|| format!("bone `{name}`: non-numeric y"))? as f32 * unit_scale;
            let z = xyz[2].as_f64().ok_or_else(|| format!("bone `{name}`: non-numeric z"))? as f32 * unit_scale;
            let q = Quat::from_euler(EulerRot::XYZ, x, y, z).normalize();
            rotations.insert(bone, q.to_array());
        }
        let pose = Self { id, label, rotations, root_translation_hip_units: [0.0; 3] };
        pose.validate()?;
        Ok(pose)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("canonical pose id must not be empty".into());
        }
        if !self.root_translation_hip_units.iter().all(|v| v.is_finite()) {
            return Err(format!("canonical pose `{}`: rootTranslationHipUnits must be finite", self.id));
        }
        for (bone, q) in &self.rotations {
            let length_squared = Quat::from_array(*q).length_squared();
            if !q.iter().all(|v| v.is_finite()) || !length_squared.is_finite() || length_squared < 1e-6 {
                return Err(format!("canonical pose `{}`: invalid quaternion on `{}`", self.id, bone.crosswalk_name()));
            }
        }
        Ok(())
    }
}

fn yes() -> bool {
    true
}

/// Canonical animation clip: deterministic sampled quaternion tracks + hip-height-normalized root motion.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanonicalClip {
    pub id: String,
    #[serde(default)]
    pub label: String,
    pub duration_sec: f32,
    pub sample_times_sec: Vec<f32>,
    pub bone_tracks: BTreeMap<CanonicalBone, Vec<QuatArr>>,
    #[serde(default)]
    pub root_translation_hip_units: Vec<Vec3Arr>,
    #[serde(default = "yes")]
    pub looping: bool,
}

impl CanonicalClip {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("canonical clip id must not be empty".into());
        }
        if !self.duration_sec.is_finite() || self.duration_sec < 0.0 {
            return Err(format!("canonical clip `{}`: durationSec must be finite and >= 0", self.id));
        }
        if self.sample_times_sec.is_empty() {
            return Err(format!("canonical clip `{}`: sampleTimesSec must not be empty", self.id));
        }
        if !self.sample_times_sec.iter().all(|t| t.is_finite()) || self.sample_times_sec.windows(2).any(|w| w[1] < w[0]) {
            return Err(format!("canonical clip `{}`: sampleTimesSec must be finite and non-decreasing", self.id));
        }
        let n = self.sample_times_sec.len();
        if !self.root_translation_hip_units.is_empty() && self.root_translation_hip_units.len() != n {
            return Err(format!("canonical clip `{}`: rootTranslationHipUnits length must match sampleTimesSec", self.id));
        }
        for v in &self.root_translation_hip_units {
            if !v.iter().all(|x| x.is_finite()) {
                return Err(format!("canonical clip `{}`: non-finite root translation", self.id));
            }
        }
        for (bone, track) in &self.bone_tracks {
            if track.len() != n {
                return Err(format!("canonical clip `{}`: track `{}` length {} != {n}", self.id, bone.crosswalk_name(), track.len()));
            }
            for q in track {
                let length_squared = Quat::from_array(*q).length_squared();
                if !q.iter().all(|v| v.is_finite()) || !length_squared.is_finite() || length_squared < 1e-6 {
                    return Err(format!("canonical clip `{}`: invalid quaternion in track `{}`", self.id, bone.crosswalk_name()));
                }
            }
        }
        Ok(())
    }

    /// Deterministic time sampling with shortest-path quaternion slerp and linear root interpolation.
    pub fn sample(&self, time_sec: f32) -> CanonicalPose {
        let times = &self.sample_times_sec;
        if times.is_empty() {
            return CanonicalPose { id: self.id.clone(), label: self.label.clone(), ..Default::default() };
        }
        let t = if !time_sec.is_finite() {
            0.0
        } else if self.looping && self.duration_sec > 0.0 {
            time_sec.rem_euclid(self.duration_sec)
        } else {
            time_sec.clamp(times[0], *times.last().unwrap_or(&times[0]))
        };
        let (i0, i1, alpha) = if times.len() == 1 || t <= times[0] {
            (0, 0, 0.0)
        } else if t >= *times.last().unwrap() {
            let last = times.len() - 1;
            (last, last, 0.0)
        } else {
            let idx = times.partition_point(|&x| x <= t).saturating_sub(1);
            let next = (idx + 1).min(times.len() - 1);
            let dt = times[next] - times[idx];
            let alpha = if dt > 1e-8 { ((t - times[idx]) / dt).clamp(0.0, 1.0) } else { 0.0 };
            (idx, next, alpha)
        };
        let mut rotations = BTreeMap::new();
        for (&bone, track) in &self.bone_tracks {
            let q0 = Quat::from_array(track[i0]).normalize();
            let mut q1 = Quat::from_array(track[i1]).normalize();
            if q0.dot(q1) < 0.0 {
                q1 = -q1;
            }
            rotations.insert(bone, q0.slerp(q1, alpha).normalize().to_array());
        }
        let root_translation_hip_units = if self.root_translation_hip_units.is_empty() {
            [0.0; 3]
        } else {
            let a = Vec3::from(self.root_translation_hip_units[i0]);
            let b = Vec3::from(self.root_translation_hip_units[i1]);
            a.lerp(b, alpha).to_array()
        };
        CanonicalPose { id: self.id.clone(), label: self.label.clone(), rotations, root_translation_hip_units }
    }
}

/// Per-bone rest frame and geometric calibration stored in a `RigProfile`.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoneProfile {
    pub node_name: String,
    pub node_index: usize,
    pub rest_world_rot: QuatArr,
    /// `R_bone` in canonical space: `C_b * W_b^c`.
    pub corrected_rest_frame: QuatArr,
    /// `R_parent` in canonical space (includes any intermediate unmapped glTF nodes).
    pub corrected_parent_frame: QuatArr,
    pub tpose_correction_world: QuatArr,
    pub length_m: f32,
    pub rest_direction_local: Vec3Arr,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_direction_local: Option<Vec3Arr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_translation_basis: Option<Box<[[f32; 3]; 3]>>,
}

/// Auto-generated per-asset canonical rig profile (T-091).
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RigProfile {
    pub version: u32,
    pub model_to_canonical_rot: QuatArr,
    pub hip_height_m: f32,
    pub head_size_m: f32,
    pub sole_offset_l_m: f32,
    pub sole_offset_r_m: f32,
    #[serde(default)]
    pub missing_core_bones: Vec<CanonicalBone>,
    pub bones: BTreeMap<CanonicalBone, BoneProfile>,
}

impl RigProfile {
    /// Converts canonical local rotation `q` to raw glTF local rotation: `q_raw = R_parent^-1 * q * R_bone`.
    pub fn to_raw_local_rotation(&self, bone: CanonicalBone, q_canon: Quat) -> Option<Quat> {
        let bp = self.bones.get(&bone)?;
        let r_parent = Quat::from_array(bp.corrected_parent_frame).normalize();
        let r_bone = Quat::from_array(bp.corrected_rest_frame).normalize();
        Some((r_parent.inverse() * q_canon * r_bone).normalize())
    }

    /// Converts hip-height-normalized canonical root translation into the pelvis parent's glTF space.
    pub fn root_translation_in_parent(&self, root_hip_units: Vec3Arr) -> Option<Vec3> {
        let world_canon = Vec3::from(root_hip_units) * self.hip_height_m;
        if let Some(basis) = &self.bones.get(&CanonicalBone::Pelvis)?.parent_translation_basis {
            return Some(Mat3::from_cols_array_2d(basis) * world_canon);
        }
        let bp = self.bones.get(&CanonicalBone::Pelvis)?;
        let r_parent = Quat::from_array(bp.corrected_parent_frame).normalize();
        Some(r_parent.inverse() * world_canon)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("unsupported RigProfile version {}", self.version));
        }
        if !self.hip_height_m.is_finite() || self.hip_height_m <= 0.0 {
            return Err("RigProfile: hipHeightM must be finite and > 0".into());
        }
        if !self.head_size_m.is_finite() || self.head_size_m <= 0.0 {
            return Err("RigProfile: headSizeM must be finite and > 0".into());
        }
        let model_length_squared = Quat::from_array(self.model_to_canonical_rot).length_squared();
        if !self.model_to_canonical_rot.iter().all(|v| v.is_finite()) || !model_length_squared.is_finite() || model_length_squared < 1e-6 {
            return Err("RigProfile: invalid modelToCanonicalRot".into());
        }
        for (bone, bp) in &self.bones {
            if bp.node_name.trim().is_empty() {
                return Err(format!("RigProfile: bone `{}` has empty nodeName", bone.crosswalk_name()));
            }
            for q in [bp.rest_world_rot, bp.corrected_rest_frame, bp.corrected_parent_frame, bp.tpose_correction_world] {
                let length_squared = Quat::from_array(q).length_squared();
                if !q.iter().all(|v| v.is_finite()) || !length_squared.is_finite() || length_squared < 1e-6 {
                    return Err(format!("RigProfile: invalid quaternion on `{}`", bone.crosswalk_name()));
                }
            }
            if let Some(basis) = &bp.parent_translation_basis
                && (!basis.iter().flatten().all(|v| v.is_finite()) || Mat3::from_cols_array_2d(basis).determinant().abs() < 1e-8)
            {
                return Err(format!("RigProfile: invalid parentTranslationBasis on `{}`", bone.crosswalk_name()));
            }
            if !bp.length_m.is_finite() || bp.length_m < 0.0 {
                return Err(format!("RigProfile: invalid lengthM on `{}`", bone.crosswalk_name()));
            }
        }
        let missing: Vec<_> = CanonicalBone::CORE_BONES.into_iter().filter(|bone| !self.bones.contains_key(bone)).collect();
        if missing != self.missing_core_bones {
            return Err("RigProfile: missingCoreBones must list exactly the core bones absent from bones".into());
        }
        Ok(())
    }
}

/// Per-bone result from independent FK verification.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BoneFkError {
    pub bone: CanonicalBone,
    pub node_name: String,
    pub angular_error_deg: f32,
    pub expected_dir: Vec3Arr,
    pub actual_dir: Vec3Arr,
}

/// Overall FK verification report for a `RigProfile` + `CanonicalPose`.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FkCheckReport {
    pub passed: bool,
    pub threshold_deg: f32,
    pub max_error_deg: f32,
    pub missing_core_bones: Vec<CanonicalBone>,
    pub bones: Vec<BoneFkError>,
}

/// Evaluates canonical world rotations for all 17 core bones from a `CanonicalPose`.
pub fn evaluate_canonical_world_rotations(pose: &CanonicalPose) -> BTreeMap<CanonicalBone, Quat> {
    let mut world = BTreeMap::new();
    for bone in CanonicalBone::CORE_BONES {
        let local = pose.rotations.get(&bone).map(|q| Quat::from_array(*q).normalize()).unwrap_or(Quat::IDENTITY);
        let parent_world = bone.parent().and_then(|p| world.get(&p)).copied().unwrap_or(Quat::IDENTITY);
        world.insert(bone, (parent_world * local).normalize());
    }
    world
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s013_import_and_clip_sampling_are_deterministic() {
        let s013 = serde_json::json!({
            "version": 1,
            "units": "deg",
            "bones": {
                "leftUpperArm": [35.0, 0.0, 45.0],
                "spine": [5.0, 0.0, 0.0]
            }
        });
        let pose = CanonicalPose::from_s013_json("sit", "Sit", &s013).unwrap();
        assert_eq!(pose.rotations.len(), 2);
        let q = Quat::from_array(pose.rotations[&CanonicalBone::LeftUpperArm]);
        assert!((q.length() - 1.0).abs() < 1e-5);

        let clip = CanonicalClip {
            id: "walk".into(),
            label: "Walk".into(),
            duration_sec: 1.0,
            sample_times_sec: vec![0.0, 1.0],
            bone_tracks: [(CanonicalBone::Spine, vec![[0.0, 0.0, 0.0, 1.0], Quat::from_rotation_x(1.0).to_array()])].into(),
            root_translation_hip_units: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            looping: true,
        };
        let half = clip.sample(0.5);
        let wrapped = clip.sample(1.5);
        assert_eq!(half, wrapped);
        assert!((half.root_translation_hip_units[2] - 0.5).abs() < 1e-5);
    }
}
