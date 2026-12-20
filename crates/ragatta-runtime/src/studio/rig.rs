//! T-057 sockets and T-062 lookAt/aimAt, applied once per projection after every pose, variation and clip has been evaluated.
//! Placements are solved in `ragatta_core::rig::order` (targets and socket parents first). World matrices are composed from
//! local `Transform`s, never the cached `GlobalTransform`, so an edit earlier in this pass is seen by the ones after it.

use super::util::{descendants, euler_deg};
use super::*;
use ragatta_capture::frame::ContactObservation;
use ragatta_core::rig::{RigTarget, SocketOffsetMode, axis_vec, order, solve_two_bone_ik};
use ragatta_core::{AimAt, CanonicalBone, ContactConstraint, LookAt, Socket};

/// Set by `spawn_content` when a projected placement has a socket, lookAt, aimAt or contacts; taken by the rig pass.
#[derive(Resource)]
pub(super) struct RigPending;

/// Achieved contact positions and residuals recorded by `apply()` (F-036).
#[derive(Component, Clone, Default)]
pub(super) struct SolvedContacts(pub Vec<ContactObservation>);

/// Below this distance (metres) a target gives no direction.
const DEGENERATE_M: f32 = 1e-4;
/// lookAt passes: each re-aims from where the previous one left the last joint (a neck turn moves the head).
const LOOK_PASSES: usize = 8;

/// The last lookAt joint's gaze in its own space, captured at rest (before poses and clips land): the direction that maps to
/// the asset's forward axis when the rig stands in its rest pose. lookAt turns this, so a posed head turn is corrected too.
#[derive(Component)]
pub(super) struct RestGaze(Vec3);

/// Records `RestGaze` for a placement with a lookAt. A missing joint is left for the rig pass to report.
pub(super) fn capture_rest_gaze(world: &mut World, root: Entity) {
    let Some(placed) = world.get::<Placed>(root).cloned() else { return };
    let Some(last) = placed.placement.look_at.as_ref().and_then(|l| l.joints.last()).and_then(|j| joint(world, root, &placed, j).ok()) else { return };
    let forward = global(world, root).transform_vector3(placed.forward);
    let local = global(world, last).inverse().transform_vector3(forward);
    world.entity_mut(root).insert(RestGaze(local));
}

fn global(world: &World, e: Entity) -> Mat4 {
    let local = world.get::<Transform>(e).map_or(Mat4::IDENTITY, |t| t.to_matrix());
    world.get::<ChildOf>(e).map_or(local, |c| global(world, c.parent()) * local)
}

/// The node behind canonical `joint` of the placement rooted at `root` (unmapped names are node names, as for landmarks).
fn joint(world: &World, root: Entity, placed: &Placed, joint: &str) -> Result<Entity, RuntimeError> {
    let node = placed
        .bone_map
        .get(joint)
        .map(BoneTarget::node)
        .or_else(|| {
            placed.rig_profile.as_ref().and_then(|rp| CanonicalBone::from_str_any(joint).and_then(|b| rp.bones.get(&b).map(|bp| bp.node_name.as_str())))
        })
        .unwrap_or(joint);
    descendants(world, root)
        .into_iter()
        .find(|&e| world.get::<Name>(e).is_some_and(|n| n.as_str() == node))
        .ok_or_else(|| RuntimeError::Asset(format!("placement `{}`: the model has no node `{node}` for joint `{joint}`", placed.id)))
}

/// Turns `e` about its own origin so world direction `from`, carried by `e` or a descendant, points along `to`. Solved in the
/// parent's space, so a non-uniformly scaled parent still ends up with the world directions aligned.
fn turn(world: &mut World, e: Entity, from: Vec3, to: Vec3) {
    let inv = world.get::<ChildOf>(e).map_or(Mat4::IDENTITY, |c| global(world, c.parent()).inverse());
    let (a, b) = (inv.transform_vector3(from).normalize_or_zero(), inv.transform_vector3(to).normalize_or_zero());
    if let (false, false, Some(mut t)) = (a == Vec3::ZERO, b == Vec3::ZERO, world.get_mut::<Transform>(e)) {
        t.rotation = (Quat::from_rotation_arc(a, b) * t.rotation).normalize();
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
    // Without a rest capture (a root not spawned by the glTF pass), the evaluated head is taken to face the body's forward axis.
    let local = match world.get::<RestGaze>(root) {
        Some(g) => g.0,
        None => global(world, last).inverse().transform_vector3(global(world, root).transform_vector3(placed.forward)),
    };
    let gaze = |world: &World| global(world, last).transform_vector3(local).normalize_or_zero();
    let start = gaze(world);
    if start == Vec3::ZERO {
        return Err(RuntimeError::Asset(format!("placement `{}`: lookAt has no forward axis", placed.id)));
    }
    let to = target_pos(world, roots, &placed.id, "lookAt", &l.target)?;
    for _ in 0..LOOK_PASSES {
        let d = direction(&placed.id, "lookAt", global(world, last).w_axis.truncate(), to)?;
        // `weight` of the way from the evaluated gaze to the target, seen from where the last joint is now.
        let goal = Quat::IDENTITY.slerp(Quat::from_rotation_arc(start, d), l.weight) * start;
        // Each joint takes an equal share of what remains; the last one closes the gap.
        for (i, &e) in joints.iter().enumerate() {
            let g = gaze(world);
            let step = Quat::IDENTITY.slerp(Quat::from_rotation_arc(g, goal), 1.0 / (joints.len() - i) as f32);
            turn(world, e, g, step * g);
        }
    }
    Ok(())
}

fn aim(world: &mut World, roots: &HashMap<String, (Entity, Placed)>, root: Entity, placed: &Placed, a: &AimAt) -> Result<(), RuntimeError> {
    let e = joint(world, root, placed, &a.joint)?;
    let axis = axis_vec(&a.axis).ok_or_else(|| RuntimeError::Asset(format!("placement `{}`: aimAt axis `{}`", placed.id, a.axis)))?;
    let g = global(world, e);
    let current = g.transform_vector3(Vec3::from(axis)).normalize_or_zero();
    if current == Vec3::ZERO {
        return Err(RuntimeError::Asset(format!("placement `{}`: degenerate aimAt axis", placed.id)));
    }
    let to = target_pos(world, roots, &placed.id, "aimAt", &a.target)?;
    let d = direction(&placed.id, "aimAt", g.w_axis.truncate(), to)?;
    turn(world, e, current, d);
    Ok(())
}

/// Puts the child's root on the joint: offsets in metres (or scaled by canonical bone length / head size), the child keeping its own scale and pivot.
fn attach(world: &mut World, root: Entity, placed: &Placed, s: &Socket, child: (Entity, &Placed)) -> Result<(), RuntimeError> {
    let joint_entity = joint(world, root, placed, &s.joint)?;
    let selected_node_name = world.get::<Name>(joint_entity).map(|name| name.as_str());
    let (_, jr, jt) = global(world, joint_entity).to_scale_rotation_translation();
    let (frame_rot, offset_vec) = match s.offset_mode {
        SocketOffsetMode::Metric => (jr, Vec3::from(s.offset_m)),
        SocketOffsetMode::BoneLength | SocketOffsetMode::HeadSize => {
            let placement_scale = Vec3::from(placed.placement.transform.scale);
            let avg_scale = ((placement_scale.x.abs() + placement_scale.y.abs() + placement_scale.z.abs()) / 3.0).max(1e-4) * placed.unit_scale;
            let bone = CanonicalBone::from_str_any(&s.joint);
            let prof_bone = placed.rig_profile.as_ref().and_then(|profile| {
                bone.and_then(|canonical| profile.bones.get(&canonical))
                    .or_else(|| profile.bones.values().find(|entry| Some(entry.node_name.as_str()) == selected_node_name))
            });
            let (canon_rot, dim) = if let Some(prof) = &placed.rig_profile {
                let r_bone = prof_bone.map(|bp| Quat::from_array(bp.corrected_rest_frame).normalize()).unwrap_or(Quat::IDENTITY);
                let canon_q = (jr * r_bone.inverse()).normalize();
                let d = match s.offset_mode {
                    SocketOffsetMode::HeadSize => prof.head_size_m,
                    SocketOffsetMode::BoneLength => prof_bone.map(|bp| bp.length_m).unwrap_or(prof.head_size_m),
                    SocketOffsetMode::Metric => 1.0,
                };
                (canon_q, d * avg_scale)
            } else {
                (jr, avg_scale)
            };
            (canon_rot, Vec3::from(s.offset_m) * dim)
        }
    };
    // T-066: the socket places a sprite; the camera still turns it.
    let rotation = world.get::<super::sprite::Billboard>(child.0).map_or(frame_rot * euler_deg(s.rot_deg), |b| b.0);
    if let Some(mut t) = world.get_mut::<Transform>(child.0) {
        t.rotation = rotation;
        t.translation = jt + frame_rot * offset_vec - rotation * child.1.pivot;
    }
    Ok(())
}

/// Moves a placement so its lowest active foot sole reaches its floor before world-space rig targets are solved.
fn ground(world: &mut World, root: Entity, placed: &Placed, contacts: &[ContactConstraint]) {
    let placement_scale = Vec3::from(placed.placement.transform.scale);
    let avg_scale = ((placement_scale.x.abs() + placement_scale.y.abs() + placement_scale.z.abs()) / 3.0).max(1e-4) * placed.unit_scale;
    let sole_l = placed.rig_profile.as_ref().map_or(0.06, |p| p.sole_offset_l_m) * avg_scale;
    let sole_r = placed.rig_profile.as_ref().map_or(0.06, |p| p.sole_offset_r_m) * avg_scale;
    let mut shift = None;
    for contact in contacts {
        if contact.limb.is_foot()
            && let Some(floor_y) = contact.floor_y
            && let Ok(end) = joint(world, root, placed, contact.limb.chain_bones().2)
        {
            let sole_offset = if matches!(contact.limb, ragatta_core::ContactLimb::LeftFoot) { sole_l } else { sole_r };
            let required_shift = floor_y - (global(world, end).w_axis.y - sole_offset);
            shift = Some(shift.map_or(required_shift, |current: f32| current.max(required_shift)));
        }
    }
    if let Some(dy) = shift
        && let Some(mut transform) = world.get_mut::<Transform>(root)
    {
        transform.translation.y += dy;
    }
}

/// Applies analytic 2-bone IK for `contacts` (F-036) after root grounding and look/aim solving.
fn solve_contacts(
    world: &mut World,
    roots: &HashMap<String, (Entity, Placed)>,
    root: Entity,
    placed: &Placed,
    contacts: &[ContactConstraint],
) -> Result<Vec<ContactObservation>, RuntimeError> {
    if contacts.is_empty() {
        return Ok(Vec::new());
    }
    let placement_scale = Vec3::from(placed.placement.transform.scale);
    let avg_scale = ((placement_scale.x.abs() + placement_scale.y.abs() + placement_scale.z.abs()) / 3.0).max(1e-4) * placed.unit_scale;
    let sole_l = placed.rig_profile.as_ref().map_or(0.06, |p| p.sole_offset_l_m) * avg_scale;
    let sole_r = placed.rig_profile.as_ref().map_or(0.06, |p| p.sole_offset_r_m) * avg_scale;

    // Solve every constraint, then report achieved positions from the final pose.
    let mut solved = Vec::with_capacity(contacts.len());
    for c in contacts {
        let (u_name, m_name, e_name) = c.limb.chain_bones();
        let u_e = joint(world, root, placed, u_name)?;
        let m_e = joint(world, root, placed, m_name)?;
        let e_e = joint(world, root, placed, e_name)?;

        let mut target_pos = target_pos(world, roots, &placed.id, "contact", &c.target)?;
        if let Some(fy) = c.floor_y
            && c.limb.is_foot()
        {
            target_pos.y = fy;
        }
        let sole_off = if c.limb.is_foot() { if matches!(c.limb, ragatta_core::ContactLimb::LeftFoot) { sole_l } else { sole_r } } else { 0.0 };
        let joint_target = target_pos + Vec3::Y * sole_off;

        let u_pos = global(world, u_e).w_axis.truncate();
        let m_pos = global(world, m_e).w_axis.truncate();
        let e_pos = global(world, e_e).w_axis.truncate();
        let root_rot = global(world, root).to_scale_rotation_translation().1;
        let default_pole = if c.limb.is_foot() { root_rot * Vec3::Z } else { root_rot * Vec3::NEG_Z };
        let pole_dir = c.pole.map(Vec3::from).unwrap_or(default_pole);

        let (upper_delta, mid_delta, clamped, degenerate) = solve_two_bone_ik(u_pos, m_pos, e_pos, joint_target, pole_dir);
        let w = c.weight.clamp(0.0, 1.0);
        if !degenerate && w > 0.0 {
            let u_parent_inv = world.get::<ChildOf>(u_e).map_or(Quat::IDENTITY, |ch| global(world, ch.parent()).to_scale_rotation_translation().1.inverse());
            let u_delta_local = (u_parent_inv * Quat::IDENTITY.slerp(upper_delta, w) * u_parent_inv.inverse()).normalize();
            if let Some(mut t) = world.get_mut::<Transform>(u_e) {
                t.rotation = (u_delta_local * t.rotation).normalize();
            }
            let m_parent_inv = world.get::<ChildOf>(m_e).map_or(Quat::IDENTITY, |ch| global(world, ch.parent()).to_scale_rotation_translation().1.inverse());
            let m_delta_local = (m_parent_inv * Quat::IDENTITY.slerp(mid_delta, w) * m_parent_inv.inverse()).normalize();
            if let Some(mut t) = world.get_mut::<Transform>(m_e) {
                t.rotation = (m_delta_local * t.rotation).normalize();
            }
        }
        solved.push((c.limb, e_e, target_pos, sole_off, clamped, degenerate));
    }
    Ok(solved
        .into_iter()
        .map(|(limb, end, target_pos, sole_off, clamped, degenerate)| {
            let achieved_pos = global(world, end).w_axis.truncate() - Vec3::Y * sole_off;
            ContactObservation {
                limb,
                target_pos: target_pos.to_array(),
                achieved_pos: achieved_pos.to_array(),
                residual_m: (achieved_pos - target_pos).length(),
                clamped,
                degenerate,
            }
        })
        .collect())
}

/// Solves every projected placement's lookAt, then aimAt, then moves its socketed children, in dependency order.
/// A socket whose child is not projected (hidden, or outside a silhouette pass) is skipped.
pub(super) fn apply(world: &mut World) -> Result<(), RuntimeError> {
    let roots: HashMap<String, (Entity, Placed)> = world.query::<(Entity, &Placed)>().iter(world).map(|(e, p)| (p.id.clone(), (e, p.clone()))).collect();
    let placements: Vec<&Placement> = roots.values().map(|(_, p)| &p.placement).collect();
    let ids: Vec<String> = order(placements).map_err(RuntimeError::Asset)?.into_iter().map(str::to_string).collect();
    let subset = world.remove_resource::<super::effects::RigSubset>();
    for id in ids {
        if subset.as_ref().is_some_and(|s| !s.0.contains(&id)) {
            continue;
        }
        let (root, placed) = &roots[&id];
        if !placed.placement.contacts.is_empty() {
            ground(world, *root, placed, &placed.placement.contacts);
        }
        if let Some(l) = &placed.placement.look_at {
            look(world, &roots, *root, placed, l)?;
        }
        if let Some(a) = &placed.placement.aim_at {
            aim(world, &roots, *root, placed, a)?;
        }
        if !placed.placement.contacts.is_empty() {
            let solved = solve_contacts(world, &roots, *root, placed, &placed.placement.contacts)?;
            world.entity_mut(*root).insert(SolvedContacts(solved));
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
    use std::f32::consts::FRAC_PI_2;

    fn rotation_of(m: Mat4) -> Quat {
        m.to_scale_rotation_translation().1
    }

    fn pos(world: &World, e: Entity) -> Vec3 {
        global(world, e).w_axis.truncate()
    }

    fn placed(id: &str, placement: Placement, bones: &[(&str, &str)]) -> Placed {
        Placed {
            id: id.into(),
            landmarks: vec![],
            pivot: Vec3::ZERO,
            forward: Vec3::Z,
            bone_map: bones.iter().map(|(b, n)| (b.to_string(), BoneTarget::Node(n.to_string()))).collect(),
            rig_profile: None,
            unit_scale: 1.0,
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
    fn a_socketed_sprite_follows_the_joint_but_keeps_facing_the_camera() {
        let mut world = World::new();
        let p = placement("a", serde_json::json!({ "sockets": [{ "joint": "hand", "placementId": "fx", "rotDeg": [0.0, 90.0, 0.0] }] }));
        rig(&mut world, Quat::from_rotation_y(1.0), p);
        let facing = Quat::from_rotation_x(0.3);
        let fx = world.spawn((Transform::default(), super::super::sprite::Billboard(facing), placed("fx", placement("fx", serde_json::json!({})), &[]))).id();
        world.flush();
        apply(&mut world).unwrap();
        let t = world.get::<Transform>(fx).unwrap();
        assert!((t.translation - Vec3::new(0.0, 1.5, 0.0)).length() < 1e-4, "on the hand: {}", t.translation);
        assert_eq!(t.rotation, facing, "the socket's rotation does not turn a sprite");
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

    #[test]
    fn look_aims_from_the_moved_head_and_corrects_a_posed_head_turn() {
        // The neck tilt moves the head, so the direction must be re-solved from the head's new position.
        let mut world = World::new();
        let p = placement("a", serde_json::json!({ "lookAt": { "target": [0.0, 2.5, 1.0], "joints": ["arm", "hand"] } }));
        let (_, _, hand) = rig(&mut world, Quat::IDENTITY, p);
        apply(&mut world).unwrap();
        let gaze = rotation_of(global(&world, hand)) * Vec3::Z;
        let want = (Vec3::new(0.0, 2.5, 1.0) - pos(&world, hand)).normalize();
        assert!(gaze.dot(want) > 0.9999, "gaze {gaze} vs direction to the target {want}");

        // A pose turned the head a quarter turn after the rest capture; weight 1 still looks straight ahead at the target.
        let look = |weight: f32| {
            let mut world = World::new();
            let p = placement("a", serde_json::json!({ "lookAt": { "target": [0.0, 1.5, 5.0], "joints": ["hand"], "weight": weight } }));
            let (root, _, hand) = rig(&mut world, Quat::IDENTITY, p);
            capture_rest_gaze(&mut world, root);
            world.get_mut::<Transform>(hand).unwrap().rotation = Quat::from_rotation_y(FRAC_PI_2);
            apply(&mut world).unwrap();
            rotation_of(global(&world, hand)) * Vec3::Z
        };
        assert!(look(1.0).dot(Vec3::Z) > 0.9999, "the posed head is turned back to the target: {}", look(1.0));
        assert!(look(0.0).dot(Vec3::X) > 0.9999, "weight 0 keeps the posed head: {}", look(0.0));
    }

    #[test]
    fn aim_keeps_world_alignment_under_a_non_uniformly_scaled_parent() {
        let mut world = World::new();
        let p = placement("a", serde_json::json!({ "aimAt": { "joint": "arm", "target": [1.0, 2.0, 0.0], "axis": "+Y" } }));
        let (root, arm, hand) = rig(&mut world, Quat::IDENTITY, p);
        world.get_mut::<Transform>(root).unwrap().scale = Vec3::new(2.0, 1.0, 1.0);
        apply(&mut world).unwrap();
        let along = (pos(&world, hand) - pos(&world, arm)).normalize();
        assert!(along.dot(Vec3::new(1.0, 1.0, 0.0).normalize()) > 0.9999, "the arm points at the target: {along}");
    }
}
