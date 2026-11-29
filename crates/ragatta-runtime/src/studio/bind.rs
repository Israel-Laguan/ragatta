//! Reset a skinned rig's joints to its bind pose. Many exports leave the joint nodes in an animation frame
//! (a walk cycle, say), so a pose table applied "on top of the rest pose" starts from the wrong place.

use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;
use std::collections::{HashMap, HashSet};

/// Global matrix of `e` computed from local transforms, with the joints in `bind` already at their new globals.
/// Reads `Transform`, never the cached `GlobalTransform`, which is stale until the next propagation.
fn global(world: &World, bind: &HashMap<Entity, Mat4>, e: Entity) -> Mat4 {
    if let Some(m) = bind.get(&e) {
        return *m;
    }
    let local = world.get::<Transform>(e).map_or(Mat4::IDENTITY, |t| t.to_matrix());
    world.get::<ChildOf>(e).map_or(local, |c| global(world, bind, c.parent()) * local)
}

/// Sets every joint's local transform so the skeleton matches the inverse bind matrices of the skinned meshes under `entities`.
/// Bevy skins with `joint_global * IBM` and ignores the mesh node's own transform, so at bind `joint_global = frame * inverse(IBM)`,
/// where `frame` is the space the IBMs are written in: the parent of the skeleton's root joint. The mesh node plays no part.
/// Each root joint gets its own frame. shortcut: a skeleton whose root hangs under a joint of another skin is resolved in skin
/// order, so list the parent skin first; that layout (a prop rig attached to a character) has not been needed yet.
pub(super) fn reset_to_bind_pose(world: &mut World, entities: &[Entity]) {
    let skins: Vec<SkinnedMesh> = entities.iter().filter_map(|&e| world.get::<SkinnedMesh>(e).cloned()).collect();
    let mut bind: HashMap<Entity, Mat4> = HashMap::new();
    for skin in &skins {
        let Some(ibms) = world.resource::<Assets<SkinnedMeshInverseBindposes>>().get(&skin.inverse_bindposes) else { continue };
        let joints: HashSet<Entity> = skin.joints.iter().copied().collect();
        // The root of a joint is its topmost joint ancestor (a plain node may sit between joints, so walk every ancestor).
        let root_of = |j: Entity| {
            let ancestors = std::iter::successors(world.get::<ChildOf>(j).map(|c| c.parent()), |&e| world.get::<ChildOf>(e).map(|c| c.parent()));
            ancestors.filter(|e| joints.contains(e)).last().unwrap_or(j)
        };
        let mut frames: HashMap<Entity, Mat4> = HashMap::new();
        let mut new_binds = Vec::new();
        for (&joint, ibm) in skin.joints.iter().zip(ibms.iter()) {
            let root = root_of(joint);
            let frame = *frames.entry(root).or_insert_with(|| world.get::<ChildOf>(root).map_or(Mat4::IDENTITY, |c| global(world, &bind, c.parent())));
            new_binds.push((joint, frame * ibm.inverse()));
        }
        bind.extend(new_binds);
    }
    let locals: Vec<(Entity, Transform)> = bind
        .iter()
        .map(|(&joint, &g)| {
            let parent_global = world.get::<ChildOf>(joint).map_or(Mat4::IDENTITY, |c| global(world, &bind, c.parent()));
            (joint, Transform::from_matrix(parent_global.inverse() * g))
        })
        .collect();
    for (joint, local) in locals {
        if let Some(mut t) = world.get_mut::<Transform>(joint) {
            *t = local;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STALE: Transform =
        Transform { translation: Vec3::new(5.0, 5.0, 5.0), rotation: Quat::from_xyzw(0.0, 0.0, 0.479_425_5, 0.877_582_6), scale: Vec3::ONE };

    /// A skinned mesh over `joints` whose IBMs put joint `i` at `y[i]` in the frame space.
    fn skin(world: &mut World, mesh_at: Vec3, joints: Vec<Entity>, y: &[f32]) -> Entity {
        let ibms: Vec<Mat4> = y.iter().map(|&y| Mat4::from_translation(Vec3::Y * y).inverse()).collect();
        let handle = world.resource_mut::<Assets<SkinnedMeshInverseBindposes>>().add(SkinnedMeshInverseBindposes::from(ibms));
        world.spawn((GlobalTransform::from(Transform::from_translation(mesh_at)), SkinnedMesh { inverse_bindposes: handle, joints })).id()
    }

    fn world() -> World {
        let mut w = World::new();
        w.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
        w
    }

    fn at(world: &World, e: Entity, expected: Vec3) {
        let t = world.get::<Transform>(e).unwrap();
        assert!(t.translation.abs_diff_eq(expected, 1e-4) && t.rotation.abs_diff_eq(Quat::IDENTITY, 1e-4), "{t:?}, want {expected}");
    }

    #[test]
    fn joints_snap_to_the_bind_pose_from_the_inverse_bind_matrices() {
        let mut w = world();
        let root = w.spawn((STALE, GlobalTransform::default())).id();
        let child = w.spawn((STALE, GlobalTransform::default(), ChildOf(root))).id();
        let mesh = skin(&mut w, Vec3::ZERO, vec![root, child], &[1.0, 2.0]);
        reset_to_bind_pose(&mut w, &[mesh, root, child]);
        at(&w, root, Vec3::Y);
        at(&w, child, Vec3::Y);
    }

    #[test]
    fn the_mesh_nodes_own_transform_does_not_move_the_joints() {
        let mut w = world();
        let root = w.spawn((STALE, GlobalTransform::default())).id();
        let mesh = skin(&mut w, Vec3::new(5.0, 0.0, 0.0), vec![root], &[1.0]);
        reset_to_bind_pose(&mut w, &[mesh, root]);
        at(&w, root, Vec3::Y);
    }

    #[test]
    fn a_non_joint_parent_between_joints_uses_its_post_reset_global() {
        let mut w = world();
        // joint A -> plain node S (local +1 y) -> joint B. Bind: A at y=1, B at y=3, so B's local is 3 - (1 + 1) = 1.
        let a = w.spawn((STALE, GlobalTransform::from(Transform::from_xyz(10.0, 0.0, 0.0)))).id();
        let s = w.spawn((Transform::from_xyz(0.0, 1.0, 0.0), GlobalTransform::from(Transform::from_xyz(11.0, 1.0, 0.0)), ChildOf(a))).id();
        let b = w.spawn((STALE, GlobalTransform::default(), ChildOf(s))).id();
        let mesh = skin(&mut w, Vec3::ZERO, vec![a, b], &[1.0, 3.0]);
        reset_to_bind_pose(&mut w, &[mesh, a, b]);
        at(&w, a, Vec3::Y);
        at(&w, b, Vec3::Y);
    }

    #[test]
    fn the_frame_is_the_parent_of_the_root_joint() {
        let mut w = world();
        let armature = w.spawn((Transform::from_xyz(7.0, 0.0, 0.0).with_scale(Vec3::splat(2.0)), GlobalTransform::default())).id();
        let root = w.spawn((STALE, GlobalTransform::default(), ChildOf(armature))).id();
        let mesh = skin(&mut w, Vec3::ZERO, vec![root], &[1.0]);
        reset_to_bind_pose(&mut w, &[mesh, root]);
        // IBMs are written in the armature's space, so the joint's local transform there is the IBM inverse itself.
        at(&w, root, Vec3::Y);
    }

    #[test]
    fn each_root_joint_uses_its_own_parent_frame() {
        let mut w = world();
        let left = w.spawn((Transform::from_xyz(10.0, 0.0, 0.0), GlobalTransform::default())).id();
        let right = w.spawn((Transform::from_xyz(-10.0, 0.0, 0.0), GlobalTransform::default())).id();
        let a = w.spawn((STALE, GlobalTransform::default(), ChildOf(left))).id();
        let b = w.spawn((STALE, GlobalTransform::default(), ChildOf(right))).id();
        let mesh = skin(&mut w, Vec3::ZERO, vec![a, b], &[1.0, 1.0]);
        reset_to_bind_pose(&mut w, &[mesh, a, b]);
        // Both IBMs put the joint at y=1 in the space of its own root's parent, so both locals are +y regardless of the 20 m between parents.
        at(&w, a, Vec3::Y);
        at(&w, b, Vec3::Y);
    }
}
