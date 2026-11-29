//! Reset a skinned rig's joints to its bind pose. Many exports leave the joint nodes in an animation frame
//! (a walk cycle, say), so a pose table applied "on top of the rest pose" starts from the wrong place.

use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;
use std::collections::HashMap;

/// Sets every joint's local transform so the skeleton matches the inverse bind matrices of the skinned meshes under `entities`.
/// Joint bind-pose global = mesh global * inverse(IBM) (glTF skinning: jointMatrix = inverse(mesh) * joint * IBM = identity at bind).
pub(super) fn reset_to_bind_pose(world: &mut World, entities: &[Entity]) {
    let skins: Vec<(Mat4, SkinnedMesh)> =
        entities.iter().filter_map(|&e| Some((world.get::<GlobalTransform>(e)?.to_matrix(), world.get::<SkinnedMesh>(e)?.clone()))).collect();
    let mut bind: HashMap<Entity, Mat4> = HashMap::new();
    for (mesh_global, skin) in &skins {
        let Some(ibms) = world.resource::<Assets<SkinnedMeshInverseBindposes>>().get(&skin.inverse_bindposes) else { continue };
        for (joint, ibm) in skin.joints.iter().zip(ibms.iter()) {
            bind.insert(*joint, *mesh_global * ibm.inverse());
        }
    }
    for (&joint, &global) in &bind {
        let parent = world.get::<ChildOf>(joint).map(|c| c.parent());
        let parent_global =
            parent.and_then(|p| bind.get(&p).copied().or_else(|| world.get::<GlobalTransform>(p).map(|g| g.to_matrix()))).unwrap_or(Mat4::IDENTITY);
        if let Some(mut t) = world.get_mut::<Transform>(joint) {
            *t = Transform::from_matrix(parent_global.inverse() * global);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joints_snap_to_the_bind_pose_from_the_inverse_bind_matrices() {
        let mut world = World::new();
        world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
        let wrong = Transform::from_rotation(Quat::from_rotation_z(1.0)).with_translation(Vec3::new(5.0, 5.0, 5.0));
        let root = world.spawn((wrong, GlobalTransform::default())).id();
        let child = world.spawn((wrong, GlobalTransform::default(), ChildOf(root))).id();
        // Bind pose: root at y=1, child at y=2 (model space).
        let ibms = vec![Mat4::from_translation(Vec3::Y).inverse(), Mat4::from_translation(Vec3::Y * 2.0).inverse()];
        let handle = world.resource_mut::<Assets<SkinnedMeshInverseBindposes>>().add(SkinnedMeshInverseBindposes::from(ibms));
        let mesh = world.spawn((GlobalTransform::default(), SkinnedMesh { inverse_bindposes: handle, joints: vec![root, child] })).id();

        reset_to_bind_pose(&mut world, &[mesh, root, child]);

        let (r, c) = (world.get::<Transform>(root).unwrap(), world.get::<Transform>(child).unwrap());
        assert!(r.translation.abs_diff_eq(Vec3::Y, 1e-5) && r.rotation.abs_diff_eq(Quat::IDENTITY, 1e-5), "root: {r:?}");
        assert!(c.translation.abs_diff_eq(Vec3::Y, 1e-5) && c.rotation.abs_diff_eq(Quat::IDENTITY, 1e-5), "child local is relative to its parent: {c:?}");
    }
}
