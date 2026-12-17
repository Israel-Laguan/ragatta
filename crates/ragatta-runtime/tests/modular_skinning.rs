//! S-015 proof test: headless Bevy 0.20 verification of modular skinned mesh rebinding
//! (Option B) and single-glTF slot visibility toggling (Option A).

use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;
use std::collections::HashMap;

/// Rebinds a garment `SkinnedMesh` to a base skeleton's live joint entities, validating that
/// every garment joint name exists on the base skeleton and its IBM matches within `ibm_tolerance`.
/// Leaves both skeletons untouched on error.
fn rebind_skinned_mesh(
    world: &mut World,
    base_joints_by_name: &HashMap<String, Entity>,
    base_ibms_by_name: &HashMap<String, Mat4>,
    garment_mesh: Entity,
    ibm_tolerance: f32,
) -> Result<(), String> {
    let skin = world.get::<SkinnedMesh>(garment_mesh).ok_or_else(|| "garment entity has no SkinnedMesh".to_string())?.clone();
    let garment_ibms: Vec<Mat4> = world
        .resource::<Assets<SkinnedMeshInverseBindposes>>()
        .get(&skin.inverse_bindposes)
        .ok_or_else(|| "garment inverse bindposes missing".to_string())?
        .iter()
        .copied()
        .collect();

    if skin.joints.len() != garment_ibms.len() {
        return Err("garment joints and IBM lengths differ".to_string());
    }

    let mut rebound_joints = Vec::with_capacity(skin.joints.len());
    for (&garment_joint, garment_ibm) in skin.joints.iter().zip(garment_ibms.iter()) {
        let name = world.get::<Name>(garment_joint).ok_or_else(|| format!("garment joint {garment_joint:?} has no Name"))?.as_str().to_string();
        let base_joint = *base_joints_by_name.get(&name).ok_or_else(|| format!("missing base joint `{name}`"))?;
        let base_ibm = base_ibms_by_name.get(&name).ok_or_else(|| format!("missing base IBM for `{name}`"))?;
        if !garment_ibm.abs_diff_eq(*base_ibm, ibm_tolerance) {
            return Err(format!("IBM mismatch on joint `{name}` beyond tolerance {ibm_tolerance}"));
        }
        rebound_joints.push(base_joint);
    }

    let old_joints = skin.joints.clone();
    world.get_mut::<SkinnedMesh>(garment_mesh).unwrap().joints = rebound_joints;
    let still_referenced: std::collections::HashSet<Entity> = world.query::<&SkinnedMesh>().iter(world).flat_map(|s| s.joints.iter().copied()).collect();
    for old_joint in old_joints {
        if !still_referenced.contains(&old_joint) && world.get_entity(old_joint).is_ok() {
            world.entity_mut(old_joint).despawn();
        }
    }
    Ok(())
}

fn spawn_skeleton(world: &mut World, names: &[&str], ibms: &[Mat4]) -> (Vec<Entity>, Handle<SkinnedMeshInverseBindposes>) {
    let mut joints = Vec::new();
    let mut parent = None;
    for &name in names {
        let mut e = world.spawn((Name::new(name.to_string()), Transform::default(), GlobalTransform::default()));
        if let Some(p) = parent {
            e.insert(ChildOf(p));
        }
        let id = e.id();
        joints.push(id);
        parent = Some(id);
    }
    let ibm_handle = world.resource_mut::<Assets<SkinnedMeshInverseBindposes>>().add(SkinnedMeshInverseBindposes::from(ibms.to_vec()));
    (joints, ibm_handle)
}

#[test]
fn rebound_garment_follows_live_base_joint_transforms() {
    let mut world = World::new();
    world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();

    let names = ["pelvis", "spine"];
    let ibms = [Mat4::IDENTITY, Mat4::from_translation(Vec3::Y).inverse()];
    let (base_joints, base_ibm_handle) = spawn_skeleton(&mut world, &names, &ibms);
    let _base_mesh = world.spawn(SkinnedMesh { inverse_bindposes: base_ibm_handle, joints: base_joints.clone() }).id();

    // Reverse garment joint order to verify rebinding preserves garment joint index order.
    let (garment_joints, garment_ibm_handle) = spawn_skeleton(&mut world, &["spine", "pelvis"], &[ibms[1], ibms[0]]);
    let garment_mesh = world.spawn(SkinnedMesh { inverse_bindposes: garment_ibm_handle, joints: garment_joints.clone() }).id();

    let base_map: HashMap<String, Entity> = names.iter().map(|s| s.to_string()).zip(base_joints.iter().copied()).collect();
    let ibm_map: HashMap<String, Mat4> = names.iter().map(|s| s.to_string()).zip(ibms.iter().copied()).collect();

    rebind_skinned_mesh(&mut world, &base_map, &ibm_map, garment_mesh, 1e-4).expect("rebind succeeds");

    // Rotate base spine joint as `gltf_apply.rs` does.
    let rot = Quat::from_rotation_x(0.5);
    world.get_mut::<Transform>(base_joints[1]).unwrap().rotation = rot;

    let rebound = world.get::<SkinnedMesh>(garment_mesh).unwrap();
    assert_eq!(rebound.joints, vec![base_joints[1], base_joints[0]]);
    assert_eq!(world.get::<Transform>(rebound.joints[0]).unwrap().rotation, rot);
    assert!(world.get_entity(garment_joints[0]).is_err(), "redundant garment skeleton should be despawned");
}

#[test]
fn rebind_rejects_missing_joint_or_mismatched_ibm() {
    let mut world = World::new();
    world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();

    let base_names = ["pelvis", "spine"];
    let base_ibms = [Mat4::IDENTITY, Mat4::from_translation(Vec3::Y).inverse()];
    let (base_joints, _) = spawn_skeleton(&mut world, &base_names, &base_ibms);
    let base_map: HashMap<String, Entity> = base_names.iter().map(|s| s.to_string()).zip(base_joints.iter().copied()).collect();
    let ibm_map: HashMap<String, Mat4> = base_names.iter().map(|s| s.to_string()).zip(base_ibms.iter().copied()).collect();

    // Case 1: missing joint
    let (g1_joints, g1_ibm) = spawn_skeleton(&mut world, &["pelvis", "unknown_bone"], &base_ibms);
    let g1_mesh = world.spawn(SkinnedMesh { inverse_bindposes: g1_ibm, joints: g1_joints.clone() }).id();
    assert!(rebind_skinned_mesh(&mut world, &base_map, &ibm_map, g1_mesh, 1e-4).is_err());
    assert_eq!(world.get::<SkinnedMesh>(g1_mesh).unwrap().joints, g1_joints);

    // Case 2: mismatched IBM
    let bad_ibms = [Mat4::IDENTITY, Mat4::from_translation(Vec3::new(0.0, 2.5, 0.0)).inverse()];
    let (g2_joints, g2_ibm) = spawn_skeleton(&mut world, &base_names, &bad_ibms);
    let g2_mesh = world.spawn(SkinnedMesh { inverse_bindposes: g2_ibm, joints: g2_joints.clone() }).id();
    assert!(rebind_skinned_mesh(&mut world, &base_map, &ibm_map, g2_mesh, 1e-4).is_err());
    assert_eq!(world.get::<SkinnedMesh>(g2_mesh).unwrap().joints, g2_joints);
}

#[test]
fn single_gltf_slot_visibility_toggles_independently() {
    let mut world = World::new();
    let root = world.spawn(Visibility::Inherited).id();
    let top_a = world.spawn((Name::new("top_jacket"), Visibility::Inherited, ChildOf(root))).id();
    let top_b = world.spawn((Name::new("top_hoodie"), Visibility::Hidden, ChildOf(root))).id();

    *world.get_mut::<Visibility>(top_a).unwrap() = Visibility::Hidden;
    *world.get_mut::<Visibility>(top_b).unwrap() = Visibility::Inherited;

    assert_eq!(*world.get::<Visibility>(top_a).unwrap(), Visibility::Hidden);
    assert_eq!(*world.get::<Visibility>(top_b).unwrap(), Visibility::Inherited);
}
