//! Authoritative, renderer-free data model (docs/architecture.md §2).
//! Wire format is camelCase to match `docs/schemas/scene-manifest.example.json`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type AssetId = String;
pub type SceneId = String;
pub type PlacementId = String;
pub type CutId = String;
pub type GroupId = String;
pub type Vec3Arr = [f32; 3];

fn is_zero3(v: &Vec3Arr) -> bool {
    *v == [0.0; 3]
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Transform3D {
    pub pos: Vec3Arr,
    /// Euler XYZ radians.
    pub rot: Vec3Arr,
    pub scale: Vec3Arr,
}

impl Default for Transform3D {
    fn default() -> Self {
        Self { pos: [0.0; 3], rot: [0.0; 3], scale: [1.0; 3] }
    }
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoneTag {
    pub id: String,
    pub bone_name: String,
    pub shape: String,
    pub color_hex: String,
    pub offset: Vec3Arr,
    pub scale: Vec3Arr,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum InstancingMode {
    #[default]
    CloneSkinned,
    InstancedStatic,
    InstancedSkinned,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MemoryEstimate {
    pub geometry_bytes: u64,
    pub texture_bytes: u64,
    pub skinning_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Bounds3 {
    pub min: Vec3Arr,
    pub max: Vec3Arr,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssetNode {
    pub name: String,
    pub index: usize,
    #[serde(default)]
    pub selectable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_index: Option<usize>,
    #[serde(default)]
    pub mesh_names: Vec<String>,
    #[serde(default)]
    pub armature_names: Vec<String>,
    #[serde(default)]
    pub bounds: Option<Bounds3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grounding_bounds: Option<Bounds3>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NamedPose {
    pub id: String,
    pub label: String,
    /// One of the asset's `clips`: the pose is that clip's skeleton with `boneOverrides` layered on top. Without
    /// `sampleTimeSec` the clip keeps playing (the placement's `animTimeSec`, advancing through a cut); with it, the clip is
    /// frozen at that time.
    #[serde(default)]
    pub source_clip: Option<String>,
    #[serde(default)]
    pub sample_time_sec: Option<f32>,
    /// Joint name -> local Euler XYZ rotation in degrees, applied on top of the bind pose.
    #[serde(default, alias = "boneOverrides", skip_serializing_if = "BTreeMap::is_empty")]
    pub legacy_euler: BTreeMap<String, Vec3Arr>,
    /// Original Euler branch for additive variation and v1 responses. Quaternions remain authoritative.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub euler_hints: BTreeMap<String, Vec3Arr>,
    /// Canonical quaternion deltas over the sampled clip or bind pose.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rotations: BTreeMap<crate::CanonicalBone, crate::QuatArr>,
    /// Non-humanoid nodes and joints outside the canonical set.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub node_rotations: BTreeMap<String, crate::QuatArr>,
    /// Translation added to the model root (asset units), e.g. to drop hips to seat height.
    #[serde(default)]
    pub root_offset: Vec3Arr,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum AssetKind {
    Character,
    Environment,
    #[default]
    Prop,
    Vehicle,
}

/// A rig's node for a canonical bone: a plain node name, or a name plus a per-axis sign and axis order for rigs whose local axes
/// are flipped or permuted (e.g. a 180 degree bind rotation on the legs, or flexion about local Z). The rotation written for
/// the node is `out[i] = canonical[axes[i]] * sign[i]`. Bind-pose differences beyond that (T-pose vs A-pose arms) need their own pose values.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum BoneTarget {
    Node(String),
    Mapped {
        node: String,
        #[serde(default = "unit_sign")]
        sign: Vec3Arr,
        #[serde(default = "identity_axes")]
        axes: [usize; 3],
    },
}

fn unit_sign() -> Vec3Arr {
    [1.0; 3]
}

fn identity_axes() -> [usize; 3] {
    [0, 1, 2]
}

impl BoneTarget {
    pub fn node(&self) -> &str {
        match self {
            Self::Node(n) | Self::Mapped { node: n, .. } => n,
        }
    }
    /// Maps a canonical Euler triple to this rig's local axes.
    pub fn apply(&self, rot: Vec3Arr) -> Vec3Arr {
        match self {
            Self::Node(_) => rot,
            // `validate_rigging` rejects non-permutations at import; the clamp only keeps a hand-built value from panicking.
            Self::Mapped { sign, axes, .. } => std::array::from_fn(|i| rot[axes[i].min(2)] * sign[i]),
        }
    }
}

impl AssetDef {
    /// True when `selection` keeps playing over time: a baked clip, or a clip pose without `sampleTimeSec` (T-051).
    pub fn plays_clip(&self, selection: &str) -> bool {
        self.plays_clip_with(self.poses.get(selection), selection)
    }

    /// `plays_clip` where `pose` is what `selection` resolves to (a scene's pose override may shadow the library pose).
    pub fn plays_clip_with(&self, pose: Option<&NamedPose>, selection: &str) -> bool {
        match pose {
            Some(pose) => pose.source_clip.is_some() && pose.sample_time_sec.is_none(),
            None => self.clips.iter().any(|c| c == selection),
        }
    }

    /// Rejects rigging data that would silently misbehave: `axes` that are not a permutation of 0..3, two bones driving one node,
    /// and poses whose bone names resolve to the same node (the later rotation would overwrite the earlier one).
    pub fn validate_rigging(&self) -> Result<(), String> {
        let mut targets: BTreeMap<&str, &str> = BTreeMap::new();
        for (bone, t) in &self.legacy_map {
            if let BoneTarget::Mapped { axes, sign, .. } = t {
                let mut a = *axes;
                a.sort_unstable();
                if a != [0, 1, 2] {
                    return Err(format!("bone map `{bone}`: axes {axes:?} must be a permutation of [0, 1, 2]"));
                }
                if !sign.iter().all(|s| *s == -1.0 || *s == 1.0) {
                    return Err(format!("bone map `{bone}`: sign {sign:?} must contain only -1 or 1"));
                }
            }
            if t.node().is_empty() {
                return Err(format!("bone map `{bone}`: empty node name"));
            }
            if let Some(other) = targets.insert(t.node(), bone) {
                return Err(format!("bone map: `{other}` and `{bone}` both drive node `{}`", t.node()));
            }
        }
        for pose in self.poses.values() {
            if let Some(c) = pose.source_clip.as_ref().filter(|c| !self.clips.contains(c)) {
                return Err(format!("pose `{}`: sourceClip `{c}` is not one of the asset's clips", pose.id));
            }
            let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
            for q in pose.rotations.values().chain(pose.node_rotations.values()) {
                let len = glam::Quat::from_array(*q).length_squared();
                if !len.is_finite() || len < 1e-6 {
                    return Err(format!("pose {}: invalid rotation", pose.id));
                }
            }
            for bone in pose.rotations.keys() {
                let bp =
                    self.rig_profile.as_ref().and_then(|p| p.bones.get(bone)).ok_or_else(|| format!("pose {}: unmapped {}", pose.id, bone.crosswalk_name()))?;
                if let Some(other) = seen.insert(&bp.node_name, bone.crosswalk_name()) {
                    return Err(format!("pose {}: {other} and {} drive {}", pose.id, bone.crosswalk_name(), bp.node_name));
                }
            }
            for bone in pose.legacy_euler.keys().chain(pose.node_rotations.keys()) {
                let node = self.legacy_map.get(bone).map_or(bone.as_str(), BoneTarget::node);
                if let Some(other) = seen.insert(node, bone) {
                    return Err(format!("pose `{}`: bones `{other}` and `{bone}` resolve to the same node `{node}`", pose.id));
                }
            }
        }
        Ok(())
    }
}

/// Credit owed to the author of a third-party asset (CC-BY and similar).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Attribution {
    pub author: String,
    pub license: String,
    pub source_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssetDef {
    /// Free-text note for humans (JSON has no comments); written back on save.
    #[serde(rename = "$comment", default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub id: AssetId,
    #[serde(default)]
    pub kind: AssetKind,
    pub name: String,
    /// `.glb`/`.gltf` path, or a procedural proxy: `builtin:room` (floor + back wall) or `builtin:box` (unit cube on y=0, sized by the placement's scale).
    pub source_uri: String,
    /// Named top-level node to keep when the file holds several models.
    #[serde(default)]
    pub source_node: Option<String>,
    /// The point of the model, in metres at placement scale 1, that lands on the placement's position (T-049). Packs bake their
    /// origin far from the item (a tile's vertices, a ground level in the file); the offset is applied before the placement's
    /// rotation and scale, so a turned or scaled placement still pivots on the same point.
    #[serde(default, skip_serializing_if = "is_zero3")]
    pub pivot: Vec3Arr,
    /// Multiplier converting the file's units to metres.
    #[serde(default = "one")]
    pub unit_scale: f32,
    #[serde(default)]
    pub content_hash: String,
    #[serde(default)]
    pub instancing_mode: InstancingMode,
    #[serde(default)]
    pub memory_estimate: MemoryEstimate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Bounds3>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<AssetNode>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub clip_durations_sec: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward_axis: Option<Vec3Arr>,
    #[serde(default)]
    pub material_slots: BTreeMap<String, String>,
    #[serde(default)]
    pub poses: BTreeMap<String, NamedPose>,
    /// Canonical (Rigify-style) bone name -> this rig's node, so one pose table serves rigs that name joints differently.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(alias = "boneMap")]
    pub legacy_map: BTreeMap<String, BoneTarget>,
    /// Start from the skin's bind pose instead of the joint nodes' stored transforms (for exports that leave an animation frame there).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset_to_bind_pose: bool,
    #[serde(default)]
    /// Baked clip ids: each is the name of a glTF animation (an unnamed one is `clip<index>`); the list may be partial or reordered.
    pub clips: Vec<String>,
    /// Morph target names present on the rendered glTF scene (`mesh.extras.targetNames`, fallback `target<index>`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub morph_targets: Vec<String>,
    #[serde(default)]
    pub bone_tags: Vec<BoneTag>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribution: Option<Attribution>,
    /// Slots and variants of an assembled character (T-069); placements choose per slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assembly: Option<crate::assembly::CharacterAssemblyDef>,
    /// Auto-generated canonical rig profile (T-091); optional for backward compatibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig_profile: Option<crate::canonical::RigProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Placement {
    pub id: PlacementId,
    pub asset_id: AssetId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_id: Option<crate::CharacterId>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub transform: Transform3D,
    #[serde(default)]
    pub pose_or_anim: Option<String>,
    #[serde(default)]
    pub anim_time_sec: Option<f32>,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub material_overrides: BTreeMap<String, String>,
    /// Assembly slot (or material slot) -> variant worn by this placement; unset slots wear the first variant (T-069).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub assembly_choices: BTreeMap<String, String>,
    /// Morph target name (or `target<index>`) -> weight, applied to base and rebound garment meshes (T-089).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub morph_weights: BTreeMap<String, f32>,
    #[serde(default)]
    pub active_tags: Vec<String>,
    /// Group this placement belongs to; `transform` is then local to the group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<GroupId>,
    /// Seeded joint offsets on top of the pose or clip (T-063), added to the group's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose_variation: Option<crate::pose::PoseVariation>,
    /// Placements attached to this one's joints (T-057).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sockets: Vec<crate::rig::Socket>,
    /// Head/neck chain turned toward a target after the pose (T-062).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_at: Option<crate::rig::LookAt>,
    /// One limb bone aimed at a target after the pose (T-062).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim_at: Option<crate::rig::AimAt>,
    /// Persistent hand/foot contact constraints solved via grounding + 2-bone IK (F-036).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contacts: Vec<crate::rig::ContactConstraint>,
}

/// A named transform that holds placements (one level deep: groups do not nest).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GroupDef {
    pub id: GroupId,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub transform: Transform3D,
    /// A hidden group hides its members, whatever their own `visible`.
    #[serde(default = "yes")]
    pub visible: bool,
    /// Seeded joint offsets for every member, drawn per member id and added to the member's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose_variation: Option<crate::pose::PoseVariation>,
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CameraDef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub pos: Vec3Arr,
    pub target: Vec3Arr,
    #[serde(default)]
    pub roll_deg: f32,
    pub focal_length_mm: f32,
    #[serde(default = "full_frame_height")]
    pub sensor_height_mm: f32,
}

fn full_frame_height() -> f32 {
    24.0
}

impl Default for CameraDef {
    fn default() -> Self {
        Self {
            id: "photo".into(),
            name: "Photo-Mode".into(),
            pos: [0.0, 1.6, 5.0],
            target: [0.0, 1.0, 0.0],
            roll_deg: 0.0,
            focal_length_mm: 50.0,
            sensor_height_mm: 24.0,
        }
    }
}

impl CameraDef {
    /// Vertical field of view from the optical model: `2·atan(sensor_h / 2f)`.
    pub fn vertical_fov_rad(&self) -> f32 {
        2.0 * (self.sensor_height_mm / (2.0 * self.focal_length_mm)).atan()
    }
}

/// Sparse per-cut override of a placement.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlacementOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Transform3D>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose_or_anim: Option<String>,
    /// Absolute clip time sampled at this cut anchor. When either anchor supplies a time, cut evaluation interpolates
    /// between the two anchor times, falling back to the base placement's time at an omitted anchor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anim_time_sec: Option<f32>,
    /// Sockets at this anchor; `[]` removes the base sockets here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sockets: Option<Vec<crate::rig::Socket>>,
    /// lookAt at this anchor; `null` removes the base lookAt here, omitted falls back to it.
    #[serde(default, deserialize_with = "crate::rig::present", skip_serializing_if = "Option::is_none")]
    pub look_at: Option<Option<crate::rig::LookAt>>,
    /// aimAt at this anchor; `null` removes the base aimAt here, omitted falls back to it.
    #[serde(default, deserialize_with = "crate::rig::present", skip_serializing_if = "Option::is_none")]
    pub aim_at: Option<Option<crate::rig::AimAt>>,
    /// Contacts at this anchor; `[]` removes the base contacts here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contacts: Option<Vec<crate::rig::ContactConstraint>>,
    /// Morph target weights at this anchor; omitted falls back to the base placement, `{}` clears them here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub morph_weights: Option<BTreeMap<String, f32>>,
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CutAnchor {
    pub camera: CameraDef,
    #[serde(default)]
    pub placements: BTreeMap<PlacementId, PlacementOverride>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lights: BTreeMap<String, LightOverride>,
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LightOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intensity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_hex: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CutAnchorMode {
    #[default]
    Start,
    End,
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CutDef {
    pub id: CutId,
    pub order: u32,
    pub name: String,
    pub duration_frames: u32,
    pub deterministic_seed: u64,
    pub start: CutAnchor,
    pub end: CutAnchor,
    #[serde(default)]
    #[cfg_attr(feature = "schemars", schemars(with = "Vec<serde_json::Value>"))]
    pub beats: Vec<crate::beat::CutBeat>,
}

impl CutDef {
    pub fn anchor(&self, mode: CutAnchorMode) -> &CutAnchor {
        match mode {
            CutAnchorMode::Start => &self.start,
            CutAnchorMode::End => &self.end,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum RenderPassMode {
    #[default]
    #[serde(alias = "pbr")]
    PbrLit,
    #[serde(alias = "cel")]
    CelOutline,
    #[serde(alias = "depth")]
    Depth,
    #[serde(alias = "mask")]
    SemanticMask,
}

impl RenderPassMode {
    /// Short name used in file names and accepted by `--pass`: pbr | cel | depth | mask.
    pub fn tag(self) -> &'static str {
        match self {
            Self::PbrLit => "pbr",
            Self::CelOutline => "cel",
            Self::Depth => "depth",
            Self::SemanticMask => "mask",
        }
    }
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LightDef {
    pub id: String,
    /// `directional` | `point`
    pub kind: String,
    pub color_hex: String,
    pub intensity: f32,
    pub pos: Vec3Arr,
    #[serde(default)]
    pub target: Vec3Arr,
    #[serde(default)]
    pub cast_shadow: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SceneDoc {
    /// Free-text note for humans (JSON has no comments); written back on save.
    #[serde(rename = "$comment", default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(deserialize_with = "crate::scene_version")]
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub character_overrides: BTreeMap<crate::CharacterId, crate::CharacterDef>,
    pub id: SceneId,
    pub name: String,
    #[serde(default = "default_fps")]
    pub fps: u32,
    #[serde(default = "default_width")]
    pub render_width: u32,
    #[serde(default = "default_height")]
    pub render_height: u32,
    #[serde(default)]
    pub render_pass: RenderPassMode,
    #[serde(default)]
    pub placements: BTreeMap<PlacementId, Placement>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<GroupId, GroupDef>,
    #[serde(default)]
    pub lights: BTreeMap<String, LightDef>,
    #[serde(default)]
    pub cuts: Vec<CutDef>,
    /// Shared actions (T-061): id -> ordered `placement_path` beats, played by cut `action_ref` beats on the cut's own timing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub actions: BTreeMap<String, Vec<crate::beat::CutBeat>>,
    /// Scene-local poses (T-065): asset id -> pose id -> pose. They shadow the library pose of the same id and are saved with
    /// the scene; the library file is never written.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pose_overrides: BTreeMap<AssetId, BTreeMap<String, NamedPose>>,
    /// Scene-local assemblies (T-069): asset id -> assembly. They shadow the asset's library assembly, are saved with the scene
    /// and checked against `license_allowlist` when it loads.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub assembly_overrides: BTreeMap<AssetId, crate::assembly::CharacterAssemblyDef>,
    /// Reusable canonical poses (T-090/T-092), selected via `canonical:pose/<id>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub canonical_poses: BTreeMap<String, crate::canonical::CanonicalPose>,
    /// Reusable canonical clips (T-092), selected via `canonical:clip/<id>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub canonical_clips: BTreeMap<String, crate::canonical::CanonicalClip>,
    /// Licences an assembly may use (T-069); `None` means CC0-1.0 and CC-BY-4.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_allowlist: Option<Vec<String>>,
    /// The cut selected when this scene was last saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_cut_id: Option<CutId>,
}

impl SceneDoc {
    /// A full copy of cut `id` (anchors, beats, samples) as `new_id`, or the first free `<id>_<n>`, ordered after the last cut.
    /// `None` when `id` is unknown, the id is taken or empty, or no order remains.
    pub fn cut_copy(&self, id: &str, new_id: Option<String>) -> Option<CutDef> {
        let free = |c: &str| !c.trim().is_empty() && !self.cuts.iter().any(|cut| cut.id == c);
        let new_id = new_id.unwrap_or_else(|| (1..).map(|n| format!("{id}_{n}")).find(|c| free(c)).expect("unbounded"));
        let order = self.cuts.iter().map(|cut| cut.order).max().unwrap_or(0).checked_add(1)?;
        let source = self.cuts.iter().find(|cut| cut.id == id)?;
        free(&new_id).then(|| CutDef { id: new_id, order, ..source.clone() })
    }
}

fn default_fps() -> u32 {
    24
}
fn default_width() -> u32 {
    1280
}
fn default_height() -> u32 {
    720
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum StudioMode {
    AssetStudio,
    #[default]
    SceneCompositor,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    pub schema_version: u32,
    pub mode: StudioMode,
    pub library: BTreeMap<AssetId, AssetDef>,
    #[serde(default)]
    pub characters: BTreeMap<crate::CharacterId, crate::CharacterDef>,
    /// Derived for the active scene by the compiler. Never save local cache paths into a session.
    #[serde(skip)]
    pub compiled: BTreeMap<PlacementId, AssetDef>,
    pub scenes: BTreeMap<SceneId, SceneDoc>,
    pub active_scene_id: Option<SceneId>,
    pub active_cut_id: Option<CutId>,
    pub active_anchor: CutAnchorMode,
    /// Live Photo-Mode camera (free-move or synced to a Cut anchor).
    pub active_camera: CameraDef,
    pub render_pass: RenderPassMode,
    /// Particles live at the rendered frame; filled by `state_at` from `particles` beats, never saved.
    #[serde(skip)]
    pub particles: Vec<crate::particles::Particle>,
}

impl AppState {
    pub fn active_scene(&self) -> Option<&SceneDoc> {
        self.scenes.get(self.active_scene_id.as_ref()?)
    }

    pub fn active_cut(&self) -> Option<&CutDef> {
        let id = self.active_cut_id.as_ref()?;
        self.active_scene()?.cuts.iter().find(|c| &c.id == id)
    }

    /// Scene placements with the active cut anchor's overrides merged in, in id order, in world space (group transforms applied).
    pub fn effective_placements(&self) -> Vec<Placement> {
        let Some(scene) = self.active_scene() else { return Vec::new() };
        let anchor = self.active_cut().map(|c| c.anchor(self.active_anchor));
        scene
            .placements
            .values()
            .map(|p| {
                let mut p = p.clone();
                self.apply_character(scene, &mut p);
                if let Some(o) = anchor.and_then(|a| a.placements.get(&p.id)) {
                    if let Some(v) = o.visible {
                        p.visible = v;
                    }
                    if let Some(t) = &o.transform {
                        p.transform = t.clone();
                    }
                    if let Some(pose) = &o.pose_or_anim {
                        p.pose_or_anim = Some(pose.clone());
                    }
                    if let Some(time) = o.anim_time_sec {
                        p.anim_time_sec = Some(time);
                    }
                    if let Some(m) = &o.morph_weights {
                        if p.character_id.is_some() {
                            if let Some(asset) = self.library.get(&p.asset_id) {
                                p.morph_weights.extend(crate::sequence::canonical_morph_weights(m, &asset.morph_targets));
                            }
                        } else {
                            p.morph_weights = m.clone();
                        }
                    }
                    o.apply_rig(&mut p);
                }
                if let Some(g) = p.group.as_ref().and_then(|g| scene.groups.get(g)) {
                    p.transform = g.transform.compose(&p.transform);
                    p.visible &= g.visible;
                }
                p
            })
            .collect()
    }
}
