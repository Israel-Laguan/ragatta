//! T-057 sockets and T-062 lookAt/aimAt, applied once per projection after every pose, variation and clip has been evaluated.
//! Placements are solved in `ragatta_core::rig::order` (targets and socket parents first). World matrices are composed from
//! local `Transform`s, never the cached `GlobalTransform`, so an edit earlier in this pass is seen by the ones after it.

use super::util::{descendants, euler_deg};
use super::*;
use ragatta_core::rig::{RigTarget, axis_vec, order};
use ragatta_core::{AimAt, LookAt, Socket};

/// Set by `spawn_content` when a projected placement has a socket, lookAt or aimAt; taken by the rig pass.
#[derive(Resource)]
pub(super) struct RigPending;

/// Below this distance (metres) a target gives no direction.
const DEGENERATE_M: f32 = 1e-4;

fn global(world: &World, e: Entity) -> Mat4 {
    let local = world.get::<Transform>(e).map_or(Mat4::IDENTITY, |t| t.to_matrix());
    world.get::<ChildOf>(e).map_or(local, |c| global(world, c.parent()) * local)
}

fn rotation_of(m: Mat4) -> Quat {
    m.to_scale_rotation_translation().1
}

/// The node behind canonical `joint` of the placement rooted at `root` (unmapped names are node names, as for landmarks).
fn joint(world: &World, root: Entity, placed: &Placed, joint: &str) -> Result<Entity, RuntimeError> {
    let node = placed.bone_map.get(joint).map_or(joint, BoneTarget::node);
    descendants(world, root)
        .into_iter()
        .find(|&e| world.get::<Name>(e).is_some_and(|n| n.as_str() == node))
        .ok_or_else(|| RuntimeError::Asset(format!("placement `{}`: the model has no node `{node}` for joint `{joint}`", placed.id)))
}

/// Turns `e` by world rotation `r` about its own origin.
fn rotate_world(world: &mut World, e: Entity, r: Quat) {
    let parent = world.get::<ChildOf>(e).map_or(Quat::IDENTITY, |c| rotation_of(global(world, c.parent())));
    if let Some(mut t) = world.get_mut::<Transform>(e) {
        // shortcut: exact for uniform scale up the chain (rigs and unit scales are); revisit for a non-uniformly scaled parent.
        t.rotation = ((parent.inverse() * r * parent) * t.rotation).normalize();
    }
}

fn target_pos(world: &World, roots: &HashMap<String, (Entity, Placed)>, who: &str, what: &str, t: &RigTarget) -> Result<Vec3, RuntimeError> {
    match t {
        RigTarget::Point(p) => Ok(Vec3::from(*p)),
        RigTarget::Bone(s) => {
            let unresolved = || RuntimeError::Asset(format!("placement `{who}`: {what} target `{s}` is not in the frame"));
            let (pid, bone) = t.bone().ok_or_else(unresolved)?;
            let (root, placed) = roots.get(pid).ok_or_else(unresolved)?;
            Ok(global(world, joint(world, *root, placed, bone)?).w_axis.truncate())
        }
    }
}

/// Unit direction from `from` to `to`, or an error naming the placement when they coincide.
fn direction(who: &str, what: &str, from: Vec3, to: Vec3) -> Result<Vec3, RuntimeError> {
    let d = to - from;
    if !d.is_finite() || d.length() < DEGENERATE_M {
        return Err(RuntimeError::Asset(format!("placement `{who}`: degenerate {what} target (it sits on the joint)")));
    }
    Ok(d.normalize())
}

fn look(world: &mut World, roots: &HashMap<String, (Entity, Placed)>, root: Entity, placed: &Placed, l: &LookAt) -> Result<(), RuntimeError> {
    let joints = l.joints.iter().map(|j| joint(world, root, placed, j)).collect::<Result<Vec<_>, _>>()?;
    let last = *joints.last().expect("validated: at least one joint");
    let forward = (rotation_of(global(world, root)) * placed.forward).normalize_or_zero();
    let to = target_pos(world, roots, &placed.id, "lookAt", &l.target)?;
    let d = direction(&placed.id, "lookAt", global(world, last).w_axis.truncate(), to)?;
    if forward == Vec3::ZERO {
        return Err(RuntimeError::Asset(format!("placement `{}`: lookAt has no forward axis", placed.id)));
    }
    // Assumes the posed head faces the body's forward axis; each joint takes an equal share, so the last ends up turned by R^weight.
    let share = Quat::IDENTITY.slerp(Quat::from_rotation_arc(forward, d), l.weight / joints.len() as f32);
    for e in joints {
        rotate_world(world, e, share);
    }
    Ok(())
}

fn aim(world: &mut World, roots: &HashMap<String, (Entity, Placed)>, root: Entity, placed: &Placed, a: &AimAt) -> Result<(), RuntimeError> {
    let e = joint(world, root, placed, &a.joint)?;
    let axis = axis_vec(&a.axis).ok_or_else(|| RuntimeError::Asset(format!("placement `{}`: aimAt axis `{}`", placed.id, a.axis)))?;
    let g = global(world, e);
    let current = (rotation_of(g) * Vec3::from(axis)).normalize_or_zero();
    if current == Vec3::ZERO {
        return Err(RuntimeError::Asset(format!("placement `{}`: degenerate aimAt axis", placed.id)));
    }
    let to = target_pos(world, roots, &placed.id, "aimAt", &a.target)?;
    let d = direction(&placed.id, "aimAt", g.w_axis.truncate(), to)?;
    rotate_world(world, e, Quat::from_rotation_arc(current, d));
    Ok(())
}

/// Puts the child's root on the joint: offsets in metres along the joint's axes, the child keeping its own scale and pivot.
fn attach(world: &mut World, root: Entity, placed: &Placed, s: &Socket, child: (Entity, &Placed)) -> Result<(), RuntimeError> {
    let (_, jr, jt) = global(world, joint(world, root, placed, &s.joint)?).to_scale_rotation_translation();
    let rotation = jr * euler_deg(s.rot_deg);
    if let Some(mut t) = world.get_mut::<Transform>(child.0) {
        t.rotation = rotation;
        t.translation = jt + jr * Vec3::from(s.offset_m) - rotation * child.1.pivot;
    }
    Ok(())
}

/// Solves every projected placement's lookAt, then aimAt, then moves its socketed children, in dependency order.
/// A socket whose child is not projected (hidden, or outside a silhouette pass) is skipped.
pub(super) fn apply(world: &mut World) -> Result<(), RuntimeError> {
    let roots: HashMap<String, (Entity, Placed)> = world.query::<(Entity, &Placed)>().iter(world).map(|(e, p)| (p.id.clone(), (e, p.clone()))).collect();
    let placements: Vec<&Placement> = roots.values().map(|(_, p)| &p.placement).collect();
    let ids: Vec<String> = order(placements).map_err(RuntimeError::Asset)?.into_iter().map(str::to_string).collect();
    for id in ids {
        let (root, placed) = &roots[&id];
        if let Some(l) = &placed.placement.look_at {
            look(world, &roots, *root, placed, l)?;
        }
        if let Some(a) = &placed.placement.aim_at {
            aim(world, &roots, *root, placed, a)?;
        }
        for s in &placed.placement.sockets {
            if let Some((child, cp)) = roots.get(&s.placement_id) {
                attach(world, *root, placed, s, (*child, cp))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(id: &str, placement: Placement, bones: &[(&str, &str)]) -> Placed {
        Placed {
            id: id.into(),
            landmarks: vec![],
            pivot: Vec3::ZERO,
            forward: Vec3::Z,
            bone_map: bones.iter().map(|(b, n)| (b.to_string(), BoneTarget::Node(n.to_string()))).collect(),
            placement,
        }
    }

    fn placement(id: &str, v: serde_json::Value) -> Placement {
        let mut v = v;
        v["id"] = id.into();
        v["assetId"] = "A".into();
        serde_json::from_value(v).unwrap()
    }

    /// Root (turned 90 degrees about Y) -> Arm at (0,1,0) pointing +Y -> Hand at the arm's +Y 0.5.
    fn rig(world: &mut World, root_rot: Quat, p: Placement) -> (Entity, Entity, Entity) {
        let root = world.spawn((Transform::from_rotation(root_rot), placed("a", p, &[("arm", "Arm"), ("hand", "Hand")]))).id();
        let arm = world.spawn((Name::new("Arm"), Transform::from_xyz(0.0, 1.0, 0.0), ChildOf(root))).id();
        let hand = world.spawn((Name::new("Hand"), Transform::from_xyz(0.0, 0.5, 0.0), ChildOf(arm))).id();
        world.flush();
        (root, arm, hand)
    }

    #[test]
    fn aim_points_the_axis_and_sockets_follow_the_solved_joint() {
        let mut world = World::new();
        let p = placement(
            "a",
            serde_json::json!({
                "aimAt": { "joint": "arm", "target": [3.0, 1.0, 0.0], "axis": "+Y" },
                "sockets": [{ "joint": "hand", "placementId": "gun", "offsetM": [0.0, 0.1, 0.0] }]
            }),
        );
        let (root, _, hand) = rig(&mut world, Quat::from_rotation_y(1.0), p);
        let gun = world.spawn((Transform::from_scale(Vec3::splat(2.0)), placed("gun", placement("gun", serde_json::json!({})), &[]))).id();
        world.flush();
        apply(&mut world).unwrap();
        let hand_at = global(&world, hand).w_axis.truncate();
        assert!((hand_at - Vec3::new(0.5, 1.0, 0.0)).length() < 1e-4, "the arm points at +X: {hand_at}");
        let g = world.get::<Transform>(gun).unwrap();
        assert!((g.translation - Vec3::new(0.6, 1.0, 0.0)).length() < 1e-4, "the gun sits 0.1 m further along the hand: {}", g.translation);
        assert_eq!(g.scale, Vec3::splat(2.0), "the prop keeps its own scale");
        assert_eq!(world.get::<Transform>(root).unwrap().rotation, Quat::from_rotation_y(1.0), "the body is not turned");
    }

    #[test]
    fn look_turns_the_chain_toward_the_target_and_rejects_a_target_on_the_joint() {
        let mut world = World::new();
        let p = placement("a", serde_json::json!({ "lookAt": { "target": [-5.0, 1.5, 0.0], "joints": ["arm", "hand"] } }));
        let (_, arm, hand) = rig(&mut world, Quat::IDENTITY, p);
        apply(&mut world).unwrap();
        // Forward +Z turned to -X: R is a quarter turn about +Y, split over two joints.
        let r = rotation_of(global(&world, hand));
        assert!((r * Vec3::Z - Vec3::NEG_X).length() < 1e-3, "the last joint faces the target: {}", r * Vec3::Z);
        assert!((rotation_of(global(&world, arm)) * Vec3::Z - Vec3::new(-1.0, 0.0, 1.0).normalize()).length() < 1e-3);

        let mut world = World::new();
        let p = placement("a", serde_json::json!({ "lookAt": { "target": [0.0, 1.5, 0.0], "joints": ["hand"] } }));
        rig(&mut world, Quat::IDENTITY, p);
        assert!(matches!(apply(&mut world), Err(RuntimeError::Asset(m)) if m.contains("degenerate")));
    }
}
