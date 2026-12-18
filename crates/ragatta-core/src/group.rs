//! Scene groups (F-017): one level deep, a group holds placements and has its own transform.
//! A placement's `transform` stays local to its group; the world transform is `group.transform` applied to it.
//! Cut-anchor overrides and `placement_path` beats also work in that local space, so moving a group moves them along.
//! shortcut: non-uniform group scale over a rotated member is composed as component-wise scale (no shear), upgrade if that shows up.

use crate::diff::{ReconcileError, SideEffect};
use crate::model::{GroupDef, GroupId, PlacementId, SceneDoc, Transform3D, Vec3Arr};

/// `local_of` divides by the group scale; below this it can overflow.
const MIN_SCALE: f32 = 1e-6;

/// Within ~5e-4 rad (0.03 degrees) of +-90 the matrix entries are f32 noise divided by a ~0 cosine, so Z folds into X
/// (an error of that order). Farther out the exact angles are kept: at 89.8 degrees folding would exceed 1e-3.
const GIMBAL_COS: f32 = 5e-4;

type Mat3 = [[f32; 3]; 3];

fn mul(a: &Mat3, b: &Mat3) -> Mat3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

fn transpose(m: &Mat3) -> Mat3 {
    std::array::from_fn(|i| std::array::from_fn(|j| m[j][i]))
}

fn apply(m: &Mat3, v: Vec3Arr) -> Vec3Arr {
    std::array::from_fn(|i| (0..3).map(|k| m[i][k] * v[k]).sum())
}

/// Euler XYZ radians (Bevy's `EulerRot::XYZ`: `R = Rx * Ry * Rz`) to a rotation matrix.
fn rot_matrix(r: Vec3Arr) -> Mat3 {
    let ((sa, ca), (sb, cb), (sc, cc)) = (r[0].sin_cos(), r[1].sin_cos(), r[2].sin_cos());
    [[cb * cc, -cb * sc, sb], [sa * sb * cc + ca * sc, -sa * sb * sc + ca * cc, -sa * cb], [-ca * sb * cc + sa * sc, ca * sb * sc + sa * cc, ca * cb]]
}

fn euler(m: &Mat3) -> Vec3Arr {
    let sb = m[0][2].clamp(-1.0, 1.0);
    // Singular only when cos(b) is ~0; testing sin(b) would fold a still-resolvable Z away within ~0.3 degrees of 90.
    if m[0][0].hypot(m[0][1]) < GIMBAL_COS {
        // Gimbal lock: fold the rotation into X.
        [(m[1][0] * sb).atan2(m[1][1]), sb.asin(), 0.0]
    } else {
        [(-m[1][2]).atan2(m[2][2]), sb.asin(), (-m[0][1]).atan2(m[0][0])]
    }
}

impl Transform3D {
    /// `self` is the parent: the child's transform as seen from the world.
    pub fn compose(&self, child: &Transform3D) -> Transform3D {
        let rp = rot_matrix(self.rot);
        let scaled: Vec3Arr = std::array::from_fn(|i| self.scale[i] * child.pos[i]);
        let moved = apply(&rp, scaled);
        Transform3D {
            pos: std::array::from_fn(|i| self.pos[i] + moved[i]),
            rot: euler(&mul(&rp, &rot_matrix(child.rot))),
            scale: std::array::from_fn(|i| self.scale[i] * child.scale[i]),
        }
    }

    /// The local transform that `compose`s under `self` to `world`. `self.scale` must be non-zero (groups are validated).
    pub fn local_of(&self, world: &Transform3D) -> Transform3D {
        let rt = transpose(&rot_matrix(self.rot));
        let rel = apply(&rt, std::array::from_fn(|i| world.pos[i] - self.pos[i]));
        Transform3D {
            pos: std::array::from_fn(|i| rel[i] / self.scale[i]),
            rot: euler(&mul(&rt, &rot_matrix(world.rot))),
            scale: std::array::from_fn(|i| world.scale[i] / self.scale[i]),
        }
    }
}

impl Transform3D {
    /// T-056: this world transform turned about world +Y only, so `forward` (local axis, after scale) points horizontally at
    /// `target`. Position, scale and the tilt relative to the horizon are kept; the `rot` components themselves change, picked
    /// as the Euler triple nearest the current one so that a cut interpolating between them stays upright.
    /// `None` when the target or the turned forward has no horizontal extent.
    pub fn yawed_to(&self, forward: Vec3Arr, target: Vec3Arr) -> Option<Transform3D> {
        let r = rot_matrix(self.rot);
        // As `compose` does: scale first (a mirrored axis flips the facing), then rotate.
        let f = apply(&r, std::array::from_fn(|i| self.scale[i] * forward[i]));
        let (dx, dz) = (target[0] - self.pos[0], target[2] - self.pos[2]);
        if dx.hypot(dz) < 1e-4 || f[0].hypot(f[2]) < 1e-4 {
            return None;
        }
        let delta = dx.atan2(dz) - f[0].atan2(f[2]);
        Some(Transform3D { rot: rot_near(euler(&mul(&rot_matrix([0.0, delta, 0.0]), &r)), self.rot), ..self.clone() })
    }
}

/// The Euler XYZ triple for the same rotation as `rot` that is nearest `near` component-wise: either of the two equivalent
/// branches (`[a, b, c]` and `[a+pi, pi-b, c+pi]`), each angle shifted by whole turns. Cuts interpolate components linearly,
/// so a far branch makes an in-between frame tumble even though both endpoints are right.
pub fn rot_near(rot: Vec3Arr, near: Vec3Arr) -> Vec3Arr {
    use std::f32::consts::{PI, TAU};
    let wrap = |a: f32, n: f32| a - ((a - n) / TAU).round() * TAU;
    let fit = |e: Vec3Arr| -> Vec3Arr { std::array::from_fn(|i| wrap(e[i], near[i])) };
    let (a, b) = (fit(rot), fit([rot[0] + PI, PI - rot[1], rot[2] + PI]));
    let dist = |e: &Vec3Arr| (0..3).map(|i| (e[i] - near[i]).abs()).sum::<f32>();
    if dist(&b) < dist(&a) { b } else { a }
}

impl SceneDoc {
    /// Copy a placement half a metre along world X, retaining its group and local rotation/scale.
    pub fn placement_copy(&self, source: &crate::Placement, id: String) -> crate::Placement {
        let mut copy = source.clone();
        copy.id = id;
        // A prop has one socket parent, so a standalone copy holds none (its lookAt/aimAt targets are kept).
        copy.sockets.clear();
        let mut world = self.placement_world_transform(source);
        world.pos[0] += 0.5;
        copy.transform.pos = match source.group.as_ref().and_then(|g| self.groups.get(g)) {
            Some(g) => g.transform.local_of(&world).pos,
            None => world.pos,
        };
        copy
    }

    /// The placement's transform in world space (its own when it is ungrouped or its group is missing).
    pub fn world_transform(&self, placement_id: &str) -> Option<Transform3D> {
        self.placements.get(placement_id).map(|p| self.placement_world_transform(p))
    }

    fn placement_world_transform(&self, p: &crate::Placement) -> Transform3D {
        match p.group.as_ref().and_then(|g| self.groups.get(g)) {
            Some(g) => g.transform.compose(&p.transform),
            None => p.transform.clone(),
        }
    }
}

pub(crate) fn validate_group(g: &GroupDef) -> Result<(), ReconcileError> {
    let t = &g.transform;
    if !t.pos.iter().chain(&t.rot).chain(&t.scale).all(|v| v.is_finite()) || t.scale.iter().any(|v| v.abs() < MIN_SCALE) {
        return Err(ReconcileError::Invalid(format!("group `{}`: transform must be finite with a scale of at least {MIN_SCALE} in magnitude", g.id)));
    }
    crate::pose::validate_variation(g.pose_variation.as_ref())
}

/// Every placement's group must exist (load and Upsert paths).
pub(crate) fn check_membership(scene: &SceneDoc) -> Result<(), ReconcileError> {
    match scene.placements.values().filter_map(|p| p.group.as_ref()).find(|g| !scene.groups.contains_key(*g)) {
        Some(g) => Err(ReconcileError::UnknownGroup(g.clone())),
        None => Ok(()),
    }
}

pub(crate) fn upsert(scene: &mut SceneDoc, group: GroupDef) -> Result<Vec<SideEffect>, ReconcileError> {
    validate_group(&group)?;
    scene.groups.insert(group.id.clone(), group);
    Ok(vec![SideEffect::RebuildProjection])
}

/// Move a placement into a group (or out with `None`), keeping its world transform.
pub(crate) fn set_group(scene: &mut SceneDoc, placement_id: &PlacementId, group_id: Option<GroupId>) -> Result<Vec<SideEffect>, ReconcileError> {
    if let Some(g) = group_id.as_ref().filter(|g| !scene.groups.contains_key(*g)) {
        return Err(ReconcileError::UnknownGroup(g.clone()));
    }
    let world = scene.world_transform(placement_id).ok_or_else(|| ReconcileError::UnknownPlacement(placement_id.clone()))?;
    let old = scene.placements[placement_id].group.as_ref().and_then(|g| scene.groups.get(g)).map(|g| g.transform.clone());
    let new = group_id.as_ref().and_then(|g| scene.groups.get(g)).map(|g| g.transform.clone());
    let rebase = |local: &Transform3D| {
        let world = old.as_ref().map_or_else(|| local.clone(), |g| g.compose(local));
        new.as_ref().map_or(world.clone(), |g| g.local_of(&world))
    };
    let local = new.as_ref().map_or_else(|| world.clone(), |g| g.local_of(&world));
    if !(local.pos.iter().chain(&local.rot).chain(&local.scale)).all(|v| v.is_finite()) {
        return Err(ReconcileError::Invalid(format!("placement `{placement_id}`: transform is not finite in that group")));
    }
    // Cut-anchor overrides are group-local too: re-express them so the placement does not jump in a cut.
    // Validate every result before the first write, so a rejected rebase leaves the scene untouched.
    let finite = |t: &Transform3D| t.pos.iter().chain(&t.rot).chain(&t.scale).all(|v| v.is_finite());
    let mut rebased = vec![];
    for (i, cut) in scene.cuts.iter().enumerate() {
        for (end, anchor) in [&cut.start, &cut.end].into_iter().enumerate() {
            if let Some(t) = anchor.placements.get(placement_id).and_then(|o| o.transform.as_ref()) {
                let t = rebase(t);
                if !finite(&t) {
                    return Err(ReconcileError::Invalid(format!("placement `{placement_id}`: cut `{}` override is not finite in that group", cut.id)));
                }
                rebased.push((i, end, t));
            }
        }
    }
    for (i, end, t) in rebased {
        let cut = &mut scene.cuts[i];
        let anchor = if end == 0 { &mut cut.start } else { &mut cut.end };
        if let Some(slot) = anchor.placements.get_mut(placement_id).and_then(|o| o.transform.as_mut()) {
            *slot = t;
        }
    }
    let p = scene.placements.get_mut(placement_id).expect("checked above");
    p.group = group_id;
    p.transform = local;
    Ok(vec![SideEffect::SyncPlacement { placement_id: placement_id.clone() }])
}

/// Delete a group with its members, or ungroup them (they keep their world transform).
pub(crate) fn remove(scene: &mut SceneDoc, group_id: &GroupId, delete_members: bool) -> Result<Vec<SideEffect>, ReconcileError> {
    if !scene.groups.contains_key(group_id) {
        return Err(ReconcileError::UnknownGroup(group_id.clone()));
    }
    let members: Vec<PlacementId> = scene.placements.values().filter(|p| p.group.as_ref() == Some(group_id)).map(|p| p.id.clone()).collect();
    let mut fx = vec![SideEffect::RebuildProjection];
    for id in members {
        if delete_members {
            scene.placements.remove(&id);
            fx.push(SideEffect::DespawnPlacement { placement_id: id });
        } else {
            set_group(scene, &id, None)?;
        }
    }
    scene.groups.remove(group_id);
    Ok(fx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heading(t: &Transform3D, forward: Vec3Arr) -> f32 {
        let f = apply(&rot_matrix(t.rot), forward);
        f[0].atan2(f[2])
    }

    #[test]
    fn yawed_to_turns_only_about_world_y() {
        let t = Transform3D { pos: [1.0, 0.5, 1.0], rot: [0.2, 0.7, 0.0], scale: [2.0; 3] };
        let turned = t.yawed_to([0.0, 0.0, 1.0], [1.0, 9.0, -3.0]).unwrap();
        // Forward now points at -Z (the target's horizontal direction); its pitch out of the XZ plane is unchanged.
        assert!((heading(&turned, [0.0, 0.0, 1.0]).abs() - std::f32::consts::PI).abs() < 1e-4);
        let pitch = |t: &Transform3D| apply(&rot_matrix(t.rot), [0.0, 0.0, 1.0])[1];
        assert!((pitch(&turned) - pitch(&t)).abs() < 1e-5);
        assert_eq!((turned.pos, turned.scale), (t.pos, t.scale));
        // A +X forward axis faces the target with that axis.
        let side = Transform3D::default().yawed_to([1.0, 0.0, 0.0], [0.0, 0.0, 5.0]).unwrap();
        assert!(heading(&side, [1.0, 0.0, 0.0]).abs() < 1e-5);
        // Turning to face -Z from rest is a pure yaw in the components too, so interpolation from [0,0,0] stays upright.
        let back = Transform3D::default().yawed_to([0.0, 0.0, 1.0], [0.0, 0.0, -5.0]).unwrap();
        assert!(back.rot[0].abs() < 1e-5 && back.rot[2].abs() < 1e-5 && (back.rot[1].abs() - std::f32::consts::PI).abs() < 1e-5, "{:?}", back.rot);
        // A mirrored Z scale already faces -Z: facing +Z needs a half turn.
        let mirrored = Transform3D { scale: [1.0, 1.0, -1.0], ..Default::default() };
        let turned = mirrored.yawed_to([0.0, 0.0, 1.0], [0.0, 0.0, 5.0]).unwrap();
        assert!((turned.rot[1].abs() - std::f32::consts::PI).abs() < 1e-5, "{:?}", turned.rot);
        // Straight above, or a vertical forward: no heading to turn to.
        assert!(t.yawed_to([0.0, 0.0, 1.0], [1.0, 3.0, 1.0]).is_none());
        assert!(Transform3D::default().yawed_to([0.0, 1.0, 0.0], [5.0, 0.0, 0.0]).is_none());
    }
}
