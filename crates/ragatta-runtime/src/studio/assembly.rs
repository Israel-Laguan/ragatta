//! Character assemblies (T-069). A placement wears one variant per slot: a `node` component is a node of the placement's own
//! glTF whose visibility is toggled; a `skin` component is a second skinned glTF whose meshes are rebound onto the placement's
//! live joints. A rebind is refused when a joint is missing or its inverse bind pose differs, and then changes nothing.

use super::gltf_apply::{apply_morph_weights, restyle};
use super::util::{SlotValue, descendants};
use super::*;
use bevy::mesh::morph::{MeshMorphWeights, MorphWeights};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use ragatta_core::AssetDef;
use ragatta_core::assembly::{CharacterAssemblyDef, Component as Part};
use std::collections::HashSet;

/// Largest inverse-bind-pose difference (per matrix element) still counted as the same skeleton.
const IBM_TOLERANCE: f32 = 1e-3;

/// What a placement wears, resolved at spawn: node visibility and the garment scenes to rebind once the base is ready.
#[derive(Clone, Default)]
pub(super) struct Plan {
    pub(super) show: Vec<String>,
    pub(super) hide: Vec<String>,
    pub(super) skins: Vec<(String, UntypedHandle)>,
}

/// Marks a garment's root for good (`Garment` is taken once it is rebound): its subtree is never part of the base rig.
#[derive(Component)]
pub(super) struct GarmentRoot;

/// A garment scene waiting for its meshes to spawn, to be rebound onto `base`'s joints.
#[derive(Component)]
pub(super) struct Garment {
    base: Entity,
    colors: BTreeMap<String, SlotValue>,
    mask: Option<Color>,
    morph_weights: BTreeMap<String, f32>,
}

/// Worn components of `a`'s assembly for `p`. `load` starts loading a skin's file and returns its handle.
pub(super) fn plan(asm: Option<&CharacterAssemblyDef>, p: &Placement, mut load: impl FnMut(&str) -> UntypedHandle) -> Plan {
    let mut plan = Plan::default();
    let Some(asm) = asm else { return plan };
    for (slot, def) in &asm.slots {
        let worn = asm.worn(slot, &p.assembly_choices).map(|(id, _)| id.to_string());
        for (id, part) in &def.variants {
            let on = worn.as_deref() == Some(id);
            match part {
                Part::Node { node, .. } => (if on { &mut plan.show } else { &mut plan.hide }).push(node.clone()),
                Part::Skin { source_uri, .. } if on => plan.skins.push((source_uri.clone(), load(source_uri))),
                Part::Skin { .. } => {}
            }
        }
    }
    plan
}

/// Material values of the worn variants, under the asset's slots and the placement's own overrides.
pub(super) fn materials<'a>(a: &'a AssetDef, asm: Option<&'a CharacterAssemblyDef>, p: &'a Placement) -> impl Iterator<Item = (&'a String, &'a String)> {
    let worn = asm.into_iter().flat_map(|asm| asm.materials.iter()).filter_map(|(slot, variants)| {
        let id = p.assembly_choices.get(slot).filter(|v| variants.contains_key(*v)).or_else(|| variants.keys().next())?;
        Some((slot, &variants[id]))
    });
    a.material_slots.iter().chain(worn).chain(p.material_overrides.iter())
}

/// Show the worn node components and hide the others (a node worn in one slot and listed in another stays shown).
pub(super) fn toggle_nodes(world: &mut World, all: &[Entity], plan: &Plan) {
    let shown: HashSet<&str> = plan.show.iter().map(String::as_str).collect();
    let mut worn = vec![];
    for &e in all {
        let Some(name) = world.get::<Name>(e).map(|n| n.as_str().to_string()) else { continue };
        if shown.contains(name.as_str()) {
            world.entity_mut(e).insert(Visibility::Inherited);
            worn.push(e);
        } else if plan.hide.contains(&name) {
            world.entity_mut(e).insert(Visibility::Hidden);
        }
    }
    // A worn node under an unworn variant node would inherit Hidden: show that ancestor chain too.
    // shortcut: the ancestor's other children show with it; give nested variants separate subtrees if that matters.
    for mut e in worn {
        while let Some(parent) = world.get::<ChildOf>(e).map(|c| c.parent()) {
            if world.get::<Name>(parent).is_some_and(|n| plan.hide.iter().any(|h| h == n.as_str())) {
                world.entity_mut(parent).insert(Visibility::Inherited);
            }
            e = parent;
        }
    }
}

/// Spawn the garment scenes under `root` once its own joints are final.
pub(super) fn spawn_garments(
    world: &mut World,
    root: Entity,
    plan: &Plan,
    colors: &BTreeMap<String, SlotValue>,
    mask: Option<Color>,
    morph_weights: &BTreeMap<String, f32>,
) {
    // A retry after the base scene respawned must replace the earlier garments, not stack on them.
    let old: Vec<Entity> = world.get::<Children>(root).into_iter().flat_map(|c| c.iter()).filter(|&e| world.get::<GarmentRoot>(e).is_some()).collect();
    for e in old {
        world.entity_mut(e).despawn();
    }
    for (_, handle) in &plan.skins {
        world.spawn((
            WorldAssetRoot(handle.clone().typed()),
            GarmentRoot,
            Garment { base: root, colors: colors.clone(), mask, morph_weights: morph_weights.clone() },
            ChildOf(root),
        ));
    }
}

/// Joint entity and inverse bind pose by name for every skin of `entities`.
fn joints_of(world: &World, entities: &[Entity]) -> (HashMap<String, Entity>, HashMap<String, Mat4>) {
    let (mut by_name, mut ibms) = (HashMap::new(), HashMap::new());
    let poses = world.resource::<Assets<SkinnedMeshInverseBindposes>>();
    for skin in entities.iter().filter_map(|&e| world.get::<SkinnedMesh>(e)) {
        let Some(list) = poses.get(&skin.inverse_bindposes) else { continue };
        for (&joint, ibm) in skin.joints.iter().zip(list.iter()) {
            if let Some(n) = world.get::<Name>(joint) {
                by_name.insert(n.as_str().to_string(), joint);
                ibms.insert(n.as_str().to_string(), *ibm);
            }
        }
    }
    (by_name, ibms)
}

/// Point `mesh`'s skin at the base joints of the same name, after checking every joint exists with the same inverse bind pose.
/// Both skeletons are untouched on error.
pub(super) fn rebind(world: &mut World, base: &(HashMap<String, Entity>, HashMap<String, Mat4>), mesh: Entity) -> Result<(), String> {
    let skin = world.get::<SkinnedMesh>(mesh).ok_or("garment entity has no SkinnedMesh")?.clone();
    let ibms: Vec<Mat4> = world
        .resource::<Assets<SkinnedMeshInverseBindposes>>()
        .get(&skin.inverse_bindposes)
        .ok_or("garment inverse bindposes missing")?
        .iter()
        .copied()
        .collect();
    if skin.joints.len() != ibms.len() {
        return Err("garment joints and inverse bind poses differ in length".into());
    }
    let mut joints = Vec::with_capacity(skin.joints.len());
    for (&joint, ibm) in skin.joints.iter().zip(&ibms) {
        let name = world.get::<Name>(joint).ok_or("garment joint has no Name")?.as_str().to_string();
        let target = *base.0.get(&name).ok_or_else(|| format!("missing base joint `{name}`"))?;
        if !base.1.get(&name).is_some_and(|b| b.abs_diff_eq(*ibm, IBM_TOLERANCE)) {
            return Err(format!("inverse bind pose mismatch on joint `{name}`"));
        }
        joints.push(target);
    }
    world.get_mut::<SkinnedMesh>(mesh).expect("checked").joints = joints;
    Ok(())
}

/// Rebind every garment whose scene has spawned. Returns true while some are still waiting; the first failure is returned and
/// the failed garment is removed.
pub(super) fn apply_garments(world: &mut World) -> (bool, Option<RuntimeError>) {
    let (mut waiting, mut error) = (false, None);
    let garments: Vec<Entity> = world.query_filtered::<Entity, With<Garment>>().iter(world).collect();
    for root in garments {
        let all = descendants(world, root);
        if all.len() == 1 {
            waiting = true;
            continue;
        }
        let Garment { base, colors, mask, morph_weights } = world.entity_mut(root).take::<Garment>().expect("queried");
        // The base rig alone: no garment subtree, rebound or not, can vouch for another garment's joints.
        let garment_roots: Vec<Entity> = world.query_filtered::<Entity, With<GarmentRoot>>().iter(world).collect();
        let garments: HashSet<Entity> = garment_roots.into_iter().flat_map(|g| descendants(world, g)).collect();
        let base_all: Vec<Entity> = descendants(world, base).into_iter().filter(|e| !garments.contains(e)).collect();
        let base_joints = joints_of(world, &base_all);
        let meshes: Vec<Entity> = all.iter().copied().filter(|&e| world.get::<SkinnedMesh>(e).is_some()).collect();
        let result =
            if meshes.is_empty() { Err("garment has no skinned mesh".to_string()) } else { meshes.iter().try_for_each(|&m| rebind(world, &base_joints, m)) };
        match result {
            Ok(()) => {
                // Sync shared morph targets onto the garment before dropping its own parent nodes, then materialize any
                // `MeshMorphWeights::Reference` into `Value` so despawning the parent node does not orphan the garment's weights.
                apply_morph_weights(world, &all, &morph_weights);
                for &m in &meshes {
                    let resolved = match world.get::<MeshMorphWeights>(m) {
                        Some(MeshMorphWeights::Reference(holder)) => world.get::<MorphWeights>(*holder).map(|mw| mw.weights().to_vec()),
                        _ => None,
                    };
                    if let Some(weights) = resolved {
                        world.entity_mut(m).insert(MeshMorphWeights::Value { weights });
                    }
                    world.entity_mut(m).insert(ChildOf(root));
                }
                for e in all.iter().copied().filter(|e| *e != root && !meshes.contains(e)) {
                    if world.get_entity(e).is_ok() {
                        world.entity_mut(e).despawn();
                    }
                }
                restyle(world, &meshes, &colors, mask);
            }
            Err(msg) => {
                world.entity_mut(root).despawn();
                error.get_or_insert(RuntimeError::Asset(format!("assembly: {msg}")));
            }
        }
    }
    (waiting, error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn skeleton(world: &mut World, names: &[&str], ibms: &[Mat4]) -> Entity {
        let joints: Vec<Entity> = names.iter().map(|n| world.spawn((Name::new(n.to_string()), Transform::default())).id()).collect();
        let h = world.resource_mut::<Assets<SkinnedMeshInverseBindposes>>().add(SkinnedMeshInverseBindposes::from(ibms.to_vec()));
        world.spawn(SkinnedMesh { inverse_bindposes: h, joints }).id()
    }

    fn base_of(world: &World, mesh: Entity) -> (HashMap<String, Entity>, HashMap<String, Mat4>) {
        joints_of(world, &[mesh])
    }

    #[test]
    fn a_rebind_needs_every_joint_and_the_same_inverse_bind_pose_and_otherwise_changes_nothing() {
        let mut world = World::new();
        world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
        let ibms = [Mat4::IDENTITY, Mat4::from_translation(Vec3::Y).inverse()];
        let base_mesh = skeleton(&mut world, &["pelvis", "spine"], &ibms);
        let base = base_of(&world, base_mesh);

        let ok = skeleton(&mut world, &["spine", "pelvis"], &[ibms[1], ibms[0]]);
        rebind(&mut world, &base, ok).unwrap();
        let skin = world.get::<SkinnedMesh>(ok).unwrap();
        assert_eq!(skin.joints, vec![base.0["spine"], base.0["pelvis"]], "garment joint order is kept");

        let missing = skeleton(&mut world, &["pelvis", "tail"], &ibms);
        let before = world.get::<SkinnedMesh>(missing).unwrap().joints.clone();
        assert!(rebind(&mut world, &base, missing).unwrap_err().contains("missing base joint `tail`"));
        assert_eq!(world.get::<SkinnedMesh>(missing).unwrap().joints, before);

        let moved = skeleton(&mut world, &["pelvis", "spine"], &[ibms[0], Mat4::from_translation(Vec3::new(0.0, 2.5, 0.0)).inverse()]);
        let before = world.get::<SkinnedMesh>(moved).unwrap().joints.clone();
        assert!(rebind(&mut world, &base, moved).unwrap_err().contains("mismatch on joint `spine`"));
        assert_eq!(world.get::<SkinnedMesh>(moved).unwrap().joints, before);
    }

    fn asset() -> AssetDef {
        let c = |kind: serde_json::Value| {
            let mut c = kind;
            c["provenance"] = json!({"author":"A","sourceUrl":"u","version":"1","license":"CC0-1.0"});
            c
        };
        serde_json::from_value(json!({ "id": "H", "name": "h", "sourceUri": "h.glb", "materialSlots": {"skin": "#111111"}, "assembly": {
            "skeleton": "rig",
            "slots": {
                "top": {"variants": {"jacket": c(json!({"kind":"node","node":"Jacket"})), "shirt": c(json!({"kind":"node","node":"Shirt"}))}},
                "legs": {"variants": {"jeans": c(json!({"kind":"skin","sourceUri":"jeans.glb"}))}}},
            "materials": {"hair": {"black": "#000000", "red": "#ff0000"}} } }))
        .unwrap()
    }

    #[test]
    fn each_placement_wears_its_own_variants() {
        let a = asset();
        let placement =
            |choices: serde_json::Value| -> Placement { serde_json::from_value(json!({"id":"p","assetId":"H","assemblyChoices":choices})).unwrap() };
        let mut loads = vec![];
        let plan_of = |p: &Placement, loads: &mut Vec<String>| {
            plan(a.assembly.as_ref(), p, |uri| {
                loads.push(uri.to_string());
                UntypedHandle::Uuid { type_id: std::any::TypeId::of::<Image>(), uuid: bevy::asset::uuid::Uuid::nil() }
            })
        };
        let first = plan_of(&placement(json!({})), &mut loads);
        assert_eq!((first.show, first.hide), (vec!["Jacket".to_string()], vec!["Shirt".to_string()]), "the first variant is the default");
        let second = plan_of(&placement(json!({"top":"shirt"})), &mut loads);
        assert_eq!((second.show, second.hide), (vec!["Shirt".to_string()], vec!["Jacket".to_string()]));
        assert_eq!(loads, ["jeans.glb", "jeans.glb"], "the worn skin loads");

        let value = |choices: serde_json::Value, slot: &str| {
            let p = placement(choices);
            materials(&a, a.assembly.as_ref(), &p).filter(|(s, _)| s.as_str() == slot).map(|(_, v)| v.clone()).last()
        };
        assert_eq!(value(json!({}), "hair").as_deref(), Some("#000000"));
        assert_eq!(value(json!({"hair":"red"}), "hair").as_deref(), Some("#ff0000"));
        assert_eq!(value(json!({}), "skin").as_deref(), Some("#111111"));
        let mut p = placement(json!({"hair":"red"}));
        p.material_overrides.insert("hair".into(), "#00ff00".into());
        assert_eq!(
            materials(&a, a.assembly.as_ref(), &p).filter(|(s, _)| s.as_str() == "hair").map(|(_, v)| v.as_str()).last(),
            Some("#00ff00"),
            "an override wins"
        );
    }

    #[test]
    fn node_slots_toggle_independently() {
        let mut world = World::new();
        let nodes: Vec<Entity> = ["Jacket", "Shirt", "Other"].iter().map(|n| world.spawn((Name::new(n.to_string()), Visibility::Inherited)).id()).collect();
        let plan = Plan { show: vec!["Shirt".into()], hide: vec!["Jacket".into()], skins: vec![] };
        toggle_nodes(&mut world, &nodes, &plan);
        let vis = |i: usize| *world.get::<Visibility>(nodes[i]).unwrap();
        assert_eq!((vis(0), vis(1), vis(2)), (Visibility::Hidden, Visibility::Inherited, Visibility::Inherited));
    }

    #[test]
    fn a_worn_node_under_an_unworn_variant_node_is_shown_with_it() {
        let mut world = World::new();
        let parent = world.spawn((Name::new("Parent"), Visibility::Inherited)).id();
        let child = world.spawn((Name::new("Child"), Visibility::Inherited, ChildOf(parent))).id();
        let plan = Plan { show: vec!["Child".into()], hide: vec!["Parent".into()], skins: vec![] };
        toggle_nodes(&mut world, &[parent, child], &plan);
        assert_eq!(*world.get::<Visibility>(parent).unwrap(), Visibility::Inherited);
        assert_eq!(*world.get::<Visibility>(child).unwrap(), Visibility::Inherited);
    }

    /// A skinned mesh and its joints (named, in a chain) all under `root`.
    fn rig_under(world: &mut World, root: Entity, names: &[&str], ibms: &[Mat4]) {
        let mut parent = root;
        let joints: Vec<Entity> = names
            .iter()
            .map(|n| {
                parent = world.spawn((Name::new(n.to_string()), Transform::default(), ChildOf(parent))).id();
                parent
            })
            .collect();
        let h = world.resource_mut::<Assets<SkinnedMeshInverseBindposes>>().add(SkinnedMeshInverseBindposes::from(ibms.to_vec()));
        world.spawn((SkinnedMesh { inverse_bindposes: h, joints }, ChildOf(root)));
    }

    #[test]
    fn one_garment_cannot_vouch_for_another_garments_joint() {
        let mut world = World::new();
        world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
        let base = world.spawn_empty().id();
        rig_under(&mut world, base, &["pelvis"], &[Mat4::IDENTITY]);
        let garment = |world: &mut World, names: &[&str]| {
            let root = world.spawn((GarmentRoot, Garment { base, colors: BTreeMap::new(), mask: None, morph_weights: BTreeMap::new() }, ChildOf(base))).id();
            rig_under(world, root, names, &vec![Mat4::IDENTITY; names.len()]);
            root
        };
        // Both want `tail`, which the base lacks: each is refused, neither is bound to the other's joint.
        let (a, b) = (garment(&mut world, &["pelvis", "tail"]), garment(&mut world, &["tail"]));
        let (waiting, error) = apply_garments(&mut world);
        assert!(!waiting);
        assert!(matches!(error, Some(RuntimeError::Asset(m)) if m.contains("missing base joint `tail`")));
        assert!(world.get_entity(a).is_err() && world.get_entity(b).is_err(), "both failed garments are removed");
    }

    #[test]
    fn rebound_garment_keeps_and_syncs_morph_weights_after_parent_node_is_despawned() {
        let mut world = World::new();
        world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
        let mut mesh = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::default());
        mesh.set_morph_target_names(vec!["body_fullness".into(), "muscularity".into()]);
        let mut meshes = Assets::<Mesh>::default();
        let mesh_h = meshes.add(mesh);
        world.insert_resource(meshes);

        let base = world.spawn_empty().id();
        rig_under(&mut world, base, &["pelvis"], &[Mat4::IDENTITY]);

        let garment_root = world
            .spawn((
                GarmentRoot,
                Garment { base, colors: BTreeMap::new(), mask: None, morph_weights: BTreeMap::from([("body_fullness".into(), 0.65)]) },
                ChildOf(base),
            ))
            .id();
        let joint = world.spawn((Name::new("pelvis"), Transform::default(), ChildOf(garment_root))).id();
        let holder = world.spawn((MorphWeights::new(vec![0.0, 0.25], Some(mesh_h.clone())).unwrap(), ChildOf(garment_root))).id();
        let ibm_h = world.resource_mut::<Assets<SkinnedMeshInverseBindposes>>().add(SkinnedMeshInverseBindposes::from(vec![Mat4::IDENTITY]));
        let prim = world
            .spawn((Mesh3d(mesh_h), SkinnedMesh { inverse_bindposes: ibm_h, joints: vec![joint] }, MeshMorphWeights::Reference(holder), ChildOf(holder)))
            .id();

        let (waiting, error) = apply_garments(&mut world);
        assert!(!waiting && error.is_none());
        assert!(world.get_entity(holder).is_err(), "unused garment parent node is despawned");
        let MeshMorphWeights::Value { weights } = world.get::<MeshMorphWeights>(prim).expect("materialized weights") else {
            panic!("expected MeshMorphWeights::Value");
        };
        assert_eq!(weights.as_slice(), &[0.65, 0.25], "placement weight synced and default non-overridden weight preserved");
    }
}
