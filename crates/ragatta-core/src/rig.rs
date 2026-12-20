//! Bone sockets (T-057) and semantic lookAt/aimAt (T-062).
//! A socket on a parent placement drives another placement's root from one of the parent's evaluated joints. `lookAt` turns a
//! head/neck chain and `aimAt` one limb bone toward a world point or another placement's bone. The body transform is never
//! touched. The renderer applies them after pose, variation and clip evaluation, in `order` (targets and parents first); this
//! module only holds the contract and its renderer-free validation.

use crate::diff::ReconcileError;
use crate::model::{AssetDef, AssetId, Placement, PlacementId, PlacementOverride, SceneDoc, Vec3Arr};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// How a socket's `offset_m` is interpreted (T-094).
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SocketOffsetMode {
    #[default]
    Metric,
    BoneLength,
    HeadSize,
}

impl SocketOffsetMode {
    pub fn is_default(&self) -> bool {
        *self == Self::Metric
    }
}

/// Attach placement `placement_id` to `joint` of the placement holding this socket. `offset_m` is in metres along the joint's
/// axes (independent of the rig's scale) or scaled by canonical bone length / head size; `rot_deg` is Euler XYZ degrees after the joint's rotation.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Socket {
    /// Canonical bone name (mapped through the asset's `boneMap`) or a recorded node name.
    pub joint: String,
    pub placement_id: PlacementId,
    #[serde(default)]
    pub offset_m: Vec3Arr,
    #[serde(default)]
    pub rot_deg: Vec3Arr,
    #[serde(default, skip_serializing_if = "SocketOffsetMode::is_default")]
    pub offset_mode: SocketOffsetMode,
}

/// Limb for analytic 2-bone IK and grounding (F-036).
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum ContactLimb {
    LeftHand,
    RightHand,
    LeftFoot,
    RightFoot,
}

impl ContactLimb {
    /// `(upper_bone, mid_bone, end_bone)` canonical crosswalk names.
    pub fn chain_bones(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::LeftHand => ("upper_arm.L", "forearm.L", "hand.L"),
            Self::RightHand => ("upper_arm.R", "forearm.R", "hand.R"),
            Self::LeftFoot => ("thigh.L", "shin.L", "foot.L"),
            Self::RightFoot => ("thigh.R", "shin.R", "foot.R"),
        }
    }

    pub fn is_foot(self) -> bool {
        matches!(self, Self::LeftFoot | Self::RightFoot)
    }
}

/// Persistent hand/foot contact constraint solved via grounding + analytic 2-bone IK (F-036).
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContactConstraint {
    pub limb: ContactLimb,
    pub target: RigTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pole: Option<Vec3Arr>,
    #[serde(default = "one")]
    pub weight: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor_y: Option<f32>,
}

/// Analytic 2-bone IK solver. Returns `(upper_world_delta, mid_world_delta, clamped, degenerate)`.
pub fn solve_two_bone_ik(
    root_pos: glam::Vec3,
    mid_pos: glam::Vec3,
    end_pos: glam::Vec3,
    target_pos: glam::Vec3,
    pole_dir: glam::Vec3,
) -> (glam::Quat, glam::Quat, bool, bool) {
    use glam::Quat;
    let u = mid_pos - root_pos;
    let l = end_pos - mid_pos;
    let l1 = u.length();
    let l2 = l.length();
    if l1 < 1e-4 || l2 < 1e-4 {
        return (Quat::IDENTITY, Quat::IDENTITY, false, true);
    }
    let to_target = target_pos - root_pos;
    let raw_dist = to_target.length();
    if raw_dist < 1e-4 {
        return (Quat::IDENTITY, Quat::IDENTITY, true, true);
    }
    let min_reach = (l1 - l2).abs() + 1e-4;
    let max_reach = l1 + l2 - 1e-4;
    let (dist, clamped) = if raw_dist < min_reach {
        (min_reach, true)
    } else if raw_dist > max_reach {
        (max_reach, true)
    } else {
        (raw_dist, false)
    };

    let dir = to_target / raw_dist;
    let pole = (pole_dir - dir * pole_dir.dot(dir)).normalize_or_zero();
    let bend_normal = if pole.length_squared() > 1e-6 { dir.cross(pole).normalize() } else { dir.any_orthonormal_vector() };

    let cos_a = ((l1 * l1 + dist * dist - l2 * l2) / (2.0 * l1 * dist)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
    let bend_perp = bend_normal.cross(dir).normalize();
    let desired_mid = root_pos + dir * (l1 * cos_a) + bend_perp * (l1 * sin_a);
    let desired_end = root_pos + dir * dist;

    let upper_delta = Quat::from_rotation_arc(u.normalize(), (desired_mid - root_pos).normalize()).normalize();
    let rotated_l = upper_delta * l;
    let mid_delta = Quat::from_rotation_arc(rotated_l.normalize(), (desired_end - desired_mid).normalize()).normalize();
    (upper_delta, mid_delta, clamped, false)
}

/// A world point `[x, y, z]`, or `"placement:bone"`: a bone of another placement, evaluated at the rendered frame.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum RigTarget {
    Point(Vec3Arr),
    Bone(String),
}

impl RigTarget {
    /// `(placement, bone)` of a bone target.
    pub fn bone(&self) -> Option<(&str, &str)> {
        match self {
            Self::Point(_) => None,
            Self::Bone(s) => s.split_once(':'),
        }
    }
}

/// Turn `joints` (root first) so the placement's forward axis points at `target`; each joint takes an equal share of the turn,
/// scaled by `weight` (0 leaves the pose, 1 looks straight at the target).
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LookAt {
    pub target: RigTarget,
    #[serde(default = "look_joints")]
    pub joints: Vec<String>,
    #[serde(default = "one")]
    pub weight: f32,
}

/// Rotate one bone so its local `axis` (`+X`, `-X`, `+Y`, `-Y`, `+Z`, `-Z`) points at `target`. One bone, no IK.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AimAt {
    pub joint: String,
    pub target: RigTarget,
    #[serde(default = "plus_y")]
    pub axis: String,
}

fn look_joints() -> Vec<String> {
    vec!["neck".into(), "head".into()]
}
fn one() -> f32 {
    1.0
}
fn plus_y() -> String {
    "+Y".into()
}

/// Unit vector of an axis name.
pub fn axis_vec(axis: &str) -> Option<Vec3Arr> {
    let (sign, i) = match axis.as_bytes() {
        [s @ (b'+' | b'-'), a] => (if *s == b'+' { 1.0 } else { -1.0 }, b"XYZ".iter().position(|c| c == a)?),
        _ => return None,
    };
    let mut v = [0.0; 3];
    v[i] = sign;
    Some(v)
}

/// Keeps an explicit `null` apart from an omitted field: omitted is `None`, `null` is `Some(None)`.
pub(crate) fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

impl PlacementOverride {
    /// Applies this override's rig fields to `p` (an anchor's `null` clears the base value).
    pub fn apply_rig(&self, p: &mut Placement) {
        if let Some(s) = &self.sockets {
            p.sockets = s.clone();
        }
        if let Some(l) = &self.look_at {
            p.look_at = l.clone();
        }
        if let Some(a) = &self.aim_at {
            p.aim_at = a.clone();
        }
        if let Some(c) = &self.contacts {
            p.contacts = c.clone();
        }
    }
}

/// Placement ids with targets and socket parents before their dependents. Errors on a dependency cycle.
pub fn order<'a>(placements: impl IntoIterator<Item = &'a Placement>) -> Result<Vec<&'a str>, String> {
    let all: BTreeMap<&str, &Placement> = placements.into_iter().map(|p| (p.id.as_str(), p)).collect();
    // id -> what must be evaluated before it.
    let mut needs: BTreeMap<&str, BTreeSet<&str>> = all.keys().map(|&id| (id, BTreeSet::new())).collect();
    for (&id, p) in &all {
        for s in &p.sockets {
            if let Some(n) = needs.get_mut(s.placement_id.as_str()) {
                n.insert(id);
            }
        }
        let targets = p.look_at.iter().map(|l| &l.target).chain(p.aim_at.iter().map(|a| &a.target)).chain(p.contacts.iter().map(|c| &c.target));
        for (target, _) in targets.filter_map(RigTarget::bone) {
            if all.contains_key(target) {
                needs.get_mut(id).expect("every id").insert(target);
            }
        }
    }
    let mut out = Vec::with_capacity(all.len());
    while !needs.is_empty() {
        let ready: Vec<&str> = needs.iter().filter(|(_, n)| n.is_empty()).map(|(&id, _)| id).collect();
        if ready.is_empty() {
            let stuck: Vec<&str> = needs.keys().copied().collect();
            return Err(format!("rig dependency cycle among placements {}", stuck.join(", ")));
        }
        for id in ready {
            needs.remove(id);
            needs.values_mut().for_each(|n| {
                n.remove(id);
            });
            out.push(all[id].id.as_str());
        }
    }
    Ok(out)
}

fn has_joint(asset: &AssetDef, joint: &str) -> bool {
    asset.legacy_map.contains_key(joint)
        || asset.nodes.iter().any(|n| n.name == joint)
        || asset.rig_profile.as_ref().is_some_and(|rp| crate::canonical::CanonicalBone::from_str_any(joint).is_some_and(|b| rp.bones.contains_key(&b)))
}

/// Checks one placement set: every reference resolves, values are in range, and there is no cycle.
fn check(placements: &BTreeMap<&str, Placement>, library: &BTreeMap<AssetId, AssetDef>, at: &str) -> Result<(), String> {
    let joint = |p: &Placement, j: &str, what: &str| -> Result<(), String> {
        if j.trim().is_empty() {
            return Err(format!("placement `{}`{at}: {what} joint name is empty", p.id));
        }
        // An unknown asset is already reported elsewhere (or may come back): only a known rig can reject a joint.
        match library.get(&p.asset_id) {
            Some(a) if !has_joint(a, j) => Err(format!("placement `{}`{at}: {what} joint `{j}` is not in asset `{}`'s boneMap or nodes", p.id, a.id)),
            _ => Ok(()),
        }
    };
    let target = |p: &Placement, t: &RigTarget, what: &str| -> Result<(), String> {
        match t {
            RigTarget::Point(v) if v.iter().all(|x| x.is_finite()) => Ok(()),
            RigTarget::Point(_) => Err(format!("placement `{}`{at}: {what} target must be finite", p.id)),
            RigTarget::Bone(s) => {
                let (pid, bone) = t.bone().ok_or_else(|| format!("placement `{}`{at}: {what} target `{s}` must be [x,y,z] or \"placement:bone\"", p.id))?;
                if pid == p.id {
                    return Err(format!("placement `{}`{at}: {what} cannot target its own bone", p.id));
                }
                let other = placements.get(pid).ok_or_else(|| format!("placement `{}`{at}: {what} target placement `{pid}` is not in the scene", p.id))?;
                joint(other, bone, &format!("{what} target"))
            }
        }
    };
    let mut parent_of: BTreeMap<&str, &str> = BTreeMap::new();
    for p in placements.values() {
        for s in &p.sockets {
            joint(p, &s.joint, "socket")?;
            if s.placement_id == p.id {
                return Err(format!("placement `{}`{at}: a socket cannot hold its own placement", p.id));
            }
            if !placements.contains_key(s.placement_id.as_str()) {
                return Err(format!("placement `{}`{at}: socket placement `{}` is not in the scene", p.id, s.placement_id));
            }
            if !s.offset_m.iter().chain(&s.rot_deg).all(|v| v.is_finite()) {
                return Err(format!("placement `{}`{at}: socket offset and rotation must be finite", p.id));
            }
            if let Some(other) = parent_of.insert(&s.placement_id, &p.id) {
                return Err(format!("placement `{}`{at} is socketed to both `{other}` and `{}`", s.placement_id, p.id));
            }
        }
        if let Some(l) = &p.look_at {
            if l.joints.is_empty() {
                return Err(format!("placement `{}`{at}: lookAt needs at least one joint", p.id));
            }
            l.joints.iter().try_for_each(|j| joint(p, j, "lookAt"))?;
            if !l.weight.is_finite() || !(0.0..=1.0).contains(&l.weight) {
                return Err(format!("placement `{}`{at}: lookAt weight must be in 0..=1", p.id));
            }
            target(p, &l.target, "lookAt")?;
        }
        if let Some(a) = &p.aim_at {
            joint(p, &a.joint, "aimAt")?;
            if axis_vec(&a.axis).is_none() {
                return Err(format!("placement `{}`{at}: aimAt axis `{}` must be one of +X -X +Y -Y +Z -Z", p.id, a.axis));
            }
            target(p, &a.target, "aimAt")?;
        }
    }
    order(placements.values()).map(drop).map_err(|e| format!("{e}{at}"))
}

/// Validates the base placements and every cut anchor's merged placements of `scene`.
pub(crate) fn validate(scene: &SceneDoc, library: &BTreeMap<AssetId, AssetDef>) -> Result<(), ReconcileError> {
    let base: BTreeMap<&str, Placement> = scene.placements.iter().map(|(id, p)| (id.as_str(), p.clone())).collect();
    check(&base, library, "").map_err(ReconcileError::Invalid)?;
    for cut in &scene.cuts {
        for (name, anchor) in [("start", &cut.start), ("end", &cut.end)] {
            if !anchor.placements.values().any(PlacementOverride::has_rig) {
                continue;
            }
            let mut merged = base.clone();
            for (id, o) in &anchor.placements {
                if let Some(p) = merged.get_mut(id.as_str()) {
                    o.apply_rig(p);
                }
            }
            check(&merged, library, &format!(" (cut `{}` {name})", cut.id)).map_err(ReconcileError::Invalid)?;
        }
    }
    Ok(())
}

impl PlacementOverride {
    pub fn has_rig(&self) -> bool {
        self.sockets.is_some() || self.look_at.is_some() || self.aim_at.is_some() || self.contacts.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CameraDef, CutAnchor, CutDef};
    use serde_json::json;

    fn lib() -> BTreeMap<AssetId, AssetDef> {
        let rig: AssetDef = serde_json::from_value(json!({
            "id": "RIG", "name": "rig", "sourceUri": "rig.glb",
            "boneMap": { "hand.R": "Hand_R", "neck": "Neck", "head": "Head", "upper_arm.R": "Arm_R" }
        }))
        .unwrap();
        let prop: AssetDef = serde_json::from_value(json!({ "id": "BOX", "name": "box", "sourceUri": "builtin:box" })).unwrap();
        [("RIG".to_string(), rig), ("BOX".to_string(), prop)].into()
    }

    fn scene(placements: serde_json::Value) -> SceneDoc {
        serde_json::from_value(json!({ "schemaVersion": 1, "id": "s", "name": "s", "placements": placements })).unwrap()
    }

    fn cast() -> serde_json::Value {
        json!({
            "a": { "id": "a", "assetId": "RIG", "sockets": [{ "joint": "hand.R", "placementId": "gun" }] },
            "b": { "id": "b", "assetId": "RIG" },
            "gun": { "id": "gun", "assetId": "BOX" }
        })
    }

    fn err(s: &SceneDoc) -> String {
        match validate(s, &lib()) {
            Err(ReconcileError::Invalid(m)) => m,
            other => panic!("expected an invalid scene, got {other:?}"),
        }
    }

    #[test]
    fn contract_defaults_and_round_trips() {
        let mut v = cast();
        v["b"]["lookAt"] = json!({ "target": "a:head" });
        v["b"]["aimAt"] = json!({ "joint": "upper_arm.R", "target": [1, 2, 3] });
        let s = scene(v);
        let b = &s.placements["b"];
        assert_eq!(b.look_at.as_ref().unwrap().joints, ["neck", "head"]);
        assert_eq!(b.look_at.as_ref().unwrap().weight, 1.0);
        assert_eq!(b.aim_at.as_ref().unwrap().axis, "+Y");
        assert_eq!(b.aim_at.as_ref().unwrap().target, RigTarget::Point([1.0, 2.0, 3.0]));
        assert_eq!(s.placements["a"].sockets[0].offset_m, [0.0; 3]);
        let back: SceneDoc = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        // A placement without rig fields writes none of them.
        let gun = serde_json::to_value(&s.placements["gun"]).unwrap();
        assert!(gun.get("sockets").is_none() && gun.get("lookAt").is_none() && gun.get("aimAt").is_none());
        validate(&s, &lib()).unwrap();
        assert_eq!(axis_vec("-Z"), Some([0.0, 0.0, -1.0]));
        assert_eq!(axis_vec("Z"), None);
    }

    #[test]
    fn rejects_unresolved_references_and_bad_values() {
        // `path` is a JSON pointer into `cast()`; the field it names is replaced (or added) with `value`.
        let bad = |path: &str, value: serde_json::Value| {
            let mut v = cast();
            let (parent, key) = path.rsplit_once('/').unwrap();
            match v.pointer_mut(parent).unwrap() {
                serde_json::Value::Array(a) => a[key.parse::<usize>().unwrap()] = value,
                o => o[key] = value,
            }
            err(&scene(v))
        };
        assert!(bad("/a/sockets/0/placementId", json!("nope")).contains("socket placement `nope`"));
        assert!(bad("/a/sockets", json!([{ "joint": "hand.R", "placementId": "gun" }, { "joint": "neck", "placementId": "gun" }])).contains("both"));
        assert!(bad("/a/sockets/0/joint", json!("tail")).contains("joint `tail`"));
        assert!(bad("/a/sockets/0/placementId", json!("a")).contains("its own"));
        assert!(bad("/b/sockets", json!([{ "joint": "hand.R", "placementId": "gun" }])).contains("both"));
        assert!(bad("/b/lookAt", json!({ "target": "b:head" })).contains("own bone"));
        assert!(bad("/b/lookAt", json!({ "target": "zz:head" })).contains("`zz`"));
        assert!(bad("/b/lookAt", json!({ "target": "a:tail" })).contains("joint `tail`"));
        assert!(bad("/b/lookAt", json!({ "target": "a" })).contains("placement:bone"));
        assert!(bad("/b/lookAt", json!({ "target": [0, 1, 0], "weight": 1.5 })).contains("weight"));
        assert!(bad("/b/lookAt", json!({ "target": [0, 1, 0], "joints": [] })).contains("at least one"));
        assert!(bad("/b/aimAt", json!({ "joint": "upper_arm.R", "target": [0, 1, 0], "axis": "+W" })).contains("axis"));
        // A rig field on a placement of an unknown asset is not judged by joints.
        let mut v = cast();
        v["b"]["assetId"] = json!("GONE");
        v["b"]["aimAt"] = json!({ "joint": "anything", "target": [0, 1, 0] });
        validate(&scene(v), &lib()).unwrap();
    }

    #[test]
    fn rejects_dependency_cycles_and_orders_dependencies_first() {
        // a holds the gun and b aims at a's hand: a comes first. a then looking at b closes a loop.
        let mut v = cast();
        v["b"]["aimAt"] = json!({ "joint": "upper_arm.R", "target": "a:hand.R" });
        let ok = scene(v.clone());
        let order = order(ok.placements.values()).unwrap();
        let pos = |id: &str| order.iter().position(|o| *o == id).unwrap();
        assert!(pos("a") < pos("gun") && pos("a") < pos("b"));
        v["a"]["lookAt"] = json!({ "target": "b:head" });
        assert!(err(&scene(v)).contains("cycle"));
        // Socket loop: a holds b, b holds a.
        let mut v = cast();
        v["b"]["sockets"] = json!([{ "joint": "hand.R", "placementId": "a" }]);
        v["a"]["sockets"] = json!([{ "joint": "hand.R", "placementId": "b" }]);
        assert!(err(&scene(v)).contains("cycle"));
    }

    #[test]
    fn cut_anchors_set_clear_and_fall_back() {
        let mut s = scene(cast());
        s.placements.get_mut("b").unwrap().look_at = Some(LookAt { target: RigTarget::Point([0.0, 1.6, 2.0]), joints: look_joints(), weight: 1.0 });
        let anchor = |placements: serde_json::Value| CutAnchor {
            camera: CameraDef::default(),
            placements: serde_json::from_value(placements).unwrap(),
            lights: Default::default(),
        };
        s.cuts.push(CutDef {
            id: "c".into(),
            order: 1,
            name: "c".into(),
            duration_frames: 3,
            deterministic_seed: 0,
            start: anchor(json!({ "a": { "sockets": [] }, "b": { "lookAt": null } })),
            end: anchor(json!({ "b": { "aimAt": { "joint": "upper_arm.R", "target": "a:hand.R" } } })),
            beats: vec![],
        });
        validate(&s, &lib()).unwrap();
        // Overrides survive a round trip, an explicit null included.
        let back: SceneDoc = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        assert_eq!(s.cuts[0].start.placements["b"].look_at, Some(None));
        let state =
            crate::model::AppState { active_scene_id: Some("s".into()), scenes: [("s".into(), s.clone())].into(), library: lib(), ..Default::default() };
        let at = |frame| crate::sequence::state_at(&state, "c", frame).unwrap().scenes["s"].placements.clone();
        let (start, end) = (at(0), at(2));
        assert!(start["a"].sockets.is_empty(), "[] clears the socket at the start anchor");
        assert!(start["b"].look_at.is_none(), "null clears the base lookAt at the start anchor");
        assert_eq!(end["a"].sockets, s.placements["a"].sockets, "an anchor without the field falls back to the base");
        assert!(end["b"].look_at.is_some() && end["b"].aim_at.is_some());
        let mut live = state.clone();
        live.active_cut_id = Some("c".into());
        let eff = live.effective_placements();
        assert!(eff.iter().find(|p| p.id == "b").unwrap().look_at.is_none());
        // A cycle that exists only at one anchor is still rejected.
        s.cuts[0].end.placements.insert("a".into(), serde_json::from_value(json!({ "lookAt": { "target": "b:head" } })).unwrap());
        assert!(err(&s).contains("cut `c` end"));
    }
}
