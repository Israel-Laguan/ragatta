//! Applying node selection, pose and materials to glTF placements once their scene has spawned.

use super::util::{SlotValue, accumulated_scale, add_variation, descendants, euler_deg, hex_color, resolve_bones, slot_values, tag_mesh};
use super::*;
use ragatta_core::AssetDef;

/// A glTF placement whose node-selection / pose / materials still need applying after spawn.
#[derive(Component, Clone)]
pub(super) struct PendingGltf {
    pub(super) handle: UntypedHandle,
    pub(super) source_node: Option<String>,
    pub(super) pose: BTreeMap<String, Quat>,
    pub(super) root_offset: Vec3Arr,
    pub(super) colors: BTreeMap<String, SlotValue>,
    pub(super) mask: Option<Color>,
    pub(super) bind_reset: bool,
    /// Active bone tags, each with the name of the node it sits on (B-018).
    pub(super) tags: Vec<(BoneTag, String)>,
    /// A baked clip to show and the time in seconds.
    pub(super) clip: Option<(Handle<AnimationClip>, f32)>,
    /// The projection has a socket or lookAt/aimAt: a clip is evaluated and frozen before the rig pass reads the joints.
    pub(super) rigged: bool,
    /// What the placement wears (T-069).
    pub(super) assembly: super::assembly::Plan,
    /// Morph target weights applied to base and rebound garment meshes (T-089).
    pub(super) morph_weights: BTreeMap<String, f32>,
    /// Canonical pose/clip evaluated to absolute raw local rotations per node name (T-091/T-092).
    pub(super) canonical_pose: Option<BTreeMap<String, Quat>>,
    /// Pelvis node name + local translation delta for canonical root motion (T-092).
    pub(super) canonical_root_delta: Option<(String, Vec3)>,
}

/// T-030: glTF textures are kept render-world only (no CPU copy after upload): -300 MB on the classroom, -1.3 GB with a 4k character, same PNG bytes.
fn gltf_settings(s: &mut bevy::gltf::GltfLoaderSettings) {
    s.load_materials = RenderAssetUsages::RENDER_WORLD;
}

/// Spawns a glTF placement's scene root; node selection, pose, clip and materials land in `apply_ready_gltfs` once it loads.
pub(super) fn spawn(
    world: &mut World,
    resident: &mut Resident,
    scene: &SceneDoc,
    a: &AssetDef,
    p: &Placement,
    (tf, vis, placed): (Transform, Visibility, Placed),
    mask_c: Option<Color>,
) -> Result<(), RuntimeError> {
    let mask = mask_c.is_some();
    let path = a.source_uri.trim_start_matches('/').to_string();
    // T-030: glTF textures are kept render-world only (no CPU copy after upload): -300 MB on the classroom, -1.3 GB with a 4k character, same PNG bytes.
    let handle: Handle<_> = world
        .resource::<AssetServer>()
        .load_builder()
        .with_settings(gltf_settings)
        // A PathBuf is never parsed for `#label` syntax, so a `#` in the model path stays part of the file name.
        .load(bevy::asset::AssetPath::from_path_buf(std::path::PathBuf::from(&path)).with_label(GltfAssetLabel::Scene(0).to_string()));
    let named = p.pose_or_anim.as_ref().and_then(|id| scene.pose_overrides.get(&p.asset_id).and_then(|poses| poses.get(id)).or_else(|| a.poses.get(id)));
    let canonical_resolved = if let Some(sel) = p.pose_or_anim.as_deref() {
        if let Some(pid) = ragatta_core::parse_canonical_pose_id(sel) {
            Some(scene.canonical_poses.get(pid).cloned().ok_or_else(|| RuntimeError::Asset(format!("unknown canonical pose `{pid}`")))?)
        } else if let Some(cid) = ragatta_core::parse_canonical_clip_id(sel) {
            let clip = scene.canonical_clips.get(cid).ok_or_else(|| RuntimeError::Asset(format!("unknown canonical clip `{cid}`")))?;
            Some(clip.sample(p.anim_time_sec.unwrap_or(0.0)))
        } else {
            None
        }
    } else {
        None
    };
    let (canonical_pose, canonical_root_delta) = if let Some(cpose) = canonical_resolved {
        let profile = a.rig_profile.as_ref().ok_or_else(|| RuntimeError::Asset(format!("asset `{}` has no rigProfile for canonical playback", a.id)))?;
        let var = scene.pose_variation(p);
        let mut raw_map = BTreeMap::new();
        for (&bone, bp) in &profile.bones {
            let mut q = cpose.rotations.get(&bone).map(|arr| Quat::from_array(*arr).normalize()).unwrap_or(Quat::IDENTITY);
            if let Some(euler) = var.get(bone.crosswalk_name()) {
                q = (q * euler_deg(*euler)).normalize();
            }
            if let Some(q_raw) = profile.to_raw_local_rotation(bone, q) {
                raw_map.insert(bp.node_name.clone(), q_raw);
            }
        }
        let root_delta = profile
            .bones
            .get(&ragatta_core::CanonicalBone::Pelvis)
            .and_then(|bp| profile.root_translation_in_parent(cpose.root_translation_hip_units).map(|d| (bp.node_name.clone(), d)));
        (Some(raw_map), root_delta)
    } else {
        (None, None)
    };
    // A baked clip to show: the placement's own, or a pose's `sourceClip` (T-051): frozen at `sampleTimeSec`, else at the
    // placement's `animTimeSec`, which `state_at` advances through a cut. The glTF animation index is looked up by name (B-014).
    let clip_at = match named {
        Some(np) => np.source_clip.as_ref().map(|c| (c, np.sample_time_sec.or(p.anim_time_sec).unwrap_or(0.0))),
        None => p.pose_or_anim.as_ref().filter(|id| a.clips.contains(*id)).map(|id| (id, p.anim_time_sec.unwrap_or(0.0))),
    };
    let clip = match clip_at {
        Some((id, seconds)) => {
            let i = clip::animation_index(&path, id)?;
            let label = bevy::asset::AssetPath::from_path_buf(std::path::PathBuf::from(&path)).with_label(GltfAssetLabel::Animation(i).to_string());
            // Resident like the scene: a clip dropped by a render without this placement would reload the whole file,
            // and the next render would capture before the reloaded meshes reach the GPU (T-060: lost silhouettes).
            // The key starts with NUL, which no file path contains, so it cannot collide with a scene or texture entry.
            let server = world.resource::<AssetServer>().clone();
            let load = || server.load_builder().with_settings(gltf_settings).load::<AnimationClip>(label.clone()).untyped();
            let h = resident.entry(format!("\0clip\0{label}")).or_insert_with(load);
            // A failed load is retried, as for textures, so a fixed file is picked up.
            if matches!(server.load_state(&*h), LoadState::Failed(_)) {
                *h = load();
            }
            Some((h.clone().typed(), seconds))
        }
        None => None,
    };
    resident.entry(path).or_insert_with(|| handle.clone().untyped());
    let server = world.resource::<AssetServer>().clone();
    // Masks are flat colours: skip slot parsing and texture loads.
    let colors = if mask {
        BTreeMap::new()
    } else {
        slot_values(super::assembly::materials(a, scene.assembly(a), p), |tex| {
            util::load_texture(&server, resident, tex.to_string(), tex, RenderAssetUsages::RENDER_WORLD)
        })?
    };
    let nodes = a.joint_nodes();
    let mut pose = named.map(|np| resolve_bones(&np.legacy_euler, &nodes)).unwrap_or_default();
    // T-063: seeded offsets add to the pose's own rotation per axis, on top of a clip too (clip time is untouched).
    let variation = scene.pose_variation(p);
    let mut deltas = named.map(|np| np.local_deltas(a)).unwrap_or_default();
    if !variation.is_empty()
        && let Some(np) = named
    {
        // Migrated poses added offsets on the original Euler axes, including at gimbal lock.
        for (key, angles) in np.euler_overrides(a) {
            if !np.euler_hints.contains_key(&key) {
                continue;
            }
            let target = nodes.get(&key);
            let node = target.map_or(key.as_str(), |t| t.node());
            if deltas.remove(node).is_some() {
                pose.insert(node.into(), target.map_or(angles, |t| t.apply(angles)));
            }
        }
    }
    add_variation(&mut pose, &variation, &nodes);
    let mut pose: BTreeMap<_, _> = pose.into_iter().map(|(n, r)| (n, euler_deg(r))).collect();
    for (n, q) in deltas {
        let v = pose.entry(n).or_insert(Quat::IDENTITY);
        *v = Quat::from_array(q).normalize() * *v;
    }
    let root_offset = named.map(|np| np.root_offset).unwrap_or_default();
    let tf = Transform { scale: tf.scale * a.unit_scale, ..tf };
    let rigged = world.contains_resource::<rig::RigPending>();
    let assembly = super::assembly::plan(scene.assembly(a), p, |uri| {
        let path = uri.trim_start_matches('/').to_string();
        let handle: Handle<WorldAsset> = world
            .resource::<AssetServer>()
            .load_builder()
            .with_settings(gltf_settings)
            .load(bevy::asset::AssetPath::from_path_buf(std::path::PathBuf::from(&path)).with_label(GltfAssetLabel::Scene(0).to_string()));
        resident.entry(path).or_insert_with(|| handle.clone().untyped()).clone()
    });
    world.spawn((
        tf,
        vis,
        WorldAssetRoot(handle.clone()),
        PendingGltf {
            handle: handle.untyped(),
            source_node: a.source_node.clone(),
            pose,
            root_offset,
            colors,
            mask: mask_c,
            bind_reset: a.reset_to_bind_pose,
            // Masks are flat colours per placement: tags would only add noise.
            tags: if mask {
                vec![]
            } else {
                let node = |t: &BoneTag| nodes.get(&t.bone_name).map_or(t.bone_name.clone(), |b| b.node().to_string());
                a.bone_tags.iter().filter(|t| p.active_tags.contains(&t.id)).map(|t| (t.clone(), node(t))).collect()
            },
            clip,
            rigged,
            assembly,
            morph_weights: p.morph_weights.clone(),
            canonical_pose,
            canonical_root_delta,
        },
        Placed {
            landmarks: observed_landmarks()
                .map(|name| {
                    let node = a
                        .legacy_map
                        .get(name)
                        .map(|target| target.node())
                        .or_else(|| {
                            ragatta_core::CanonicalBone::from_str_any(name)
                                .and_then(|bone| a.rig_profile.as_ref()?.bones.get(&bone).map(|profile| profile.node_name.as_str()))
                        })
                        .unwrap_or(name);
                    (name, node.to_string())
                })
                .collect(),
            ..placed
        },
        Projected,
    ));
    Ok(())
}

/// Updates the animation system needs to show a freshly sought clip in the joints' transforms.
const LAYER_WAIT: u8 = 2;

/// Bone overrides waiting for the clip under them to be evaluated (T-051). The animation system rewrites every animated joint
/// each frame, so the overrides go on after the first evaluation, and the players are then removed to keep the result.
#[derive(Component)]
pub(super) struct LayerPose {
    pose: BTreeMap<String, Quat>,
    morph_weights: BTreeMap<String, f32>,
    entities: Vec<Entity>,
    /// Calls to `apply_ready_gltfs` (one update each) still to wait.
    wait: u8,
    /// The placement's work, re-queued if the scene instance is respawned before the overrides land.
    retry: Box<PendingGltf>,
}

/// Applies node selection, pose and materials to glTF placements whose scene has spawned.
/// Returns true once none are pending. A placement whose file, texture or clip failed to load stops being pending
/// (so the others still get applied and later calls do not repeat the error); the first such error is returned.
pub fn apply_ready_gltfs(world: &mut World) -> Result<bool, RuntimeError> {
    let pending: Vec<Entity> = world.query_filtered::<Entity, With<PendingGltf>>().iter(world).collect();
    // T-066: sprites wait for their texture like glTF placements do.
    let (mut all_done, mut first_error) = super::sprite::apply_ready(world);
    // T-069: garments spawned by an earlier call are rebound once their scene has spawned.
    let (garments_waiting, garment_error) = super::assembly::apply_garments(world);
    all_done &= !garments_waiting;
    first_error = first_error.or(garment_error);
    // Phase 2 of a posed clip: one update has run since `play_clip`, so the joints hold the clip's pose.
    let layered: Vec<Entity> = world.query_filtered::<Entity, With<LayerPose>>().iter(world).collect();
    for root in layered {
        let mut layer = world.entity_mut(root).take::<LayerPose>().expect("queried");
        if layer.wait > 0 {
            layer.wait -= 1;
            all_done = false;
            world.entity_mut(root).insert(layer);
            continue;
        }
        // Loading a clip the file never had resident reloads the whole file, and the scene instance can be respawned under
        // the same root after `play_clip` ran on the old joints. Start this placement over on the new instance.
        if layer.entities.iter().any(|&e| world.get_entity(e).is_err()) {
            all_done = false;
            world.entity_mut(root).insert(*layer.retry);
            continue;
        }
        let LayerPose { pose, morph_weights, entities, .. } = layer;
        for &e in &entities {
            let joint = world.get::<Name>(e).and_then(|n| pose.get(n.as_str())).copied();
            if let (Some(r), Some(mut t)) = (joint, world.get_mut::<Transform>(e)) {
                t.rotation *= r;
            }
            world.entity_mut(e).remove::<AnimationPlayer>();
        }
        apply_morph_weights(world, &entities, &morph_weights);
    }
    for root in pending {
        let p = world.get::<PendingGltf>(root).expect("queried");
        let server = world.resource::<AssetServer>();
        let textures = p.colors.values().filter_map(|v| if let SlotValue::Texture(h) = v { Some(h.id().untyped()) } else { None });
        let skins = p.assembly.skins.iter().map(|(_, h)| h.id());
        let deps: Vec<_> = std::iter::once(p.handle.id()).chain(textures).chain(p.clip.as_ref().map(|(c, _)| c.id().untyped())).chain(skins).collect();
        let failed = deps.iter().find_map(|&id| if let Some(LoadState::Failed(err)) = server.get_load_state(id) { Some(err.to_string()) } else { None });
        if let Some(err) = failed {
            world.entity_mut(root).remove::<PendingGltf>();
            first_error.get_or_insert(RuntimeError::Asset(err));
            continue;
        }
        // The root scene is checked by the node lookup below; textures and the clip must be loaded first.
        let textures_pending = deps[1..].iter().any(|&id| !matches!(server.get_load_state(id), Some(LoadState::Loaded)));
        if textures_pending {
            all_done = false;
            continue;
        }
        // GarmentRoot children are replaced on each assembly retry. Keeping them in this
        // deferred pose snapshot would make the next retry invalidate its own entity list.
        let all: Vec<_> = descendants(world, root)
            .into_iter()
            .filter(|&e| {
                let mut cur = Some(e);
                while let Some(at) = cur {
                    if at != root && world.get::<super::assembly::GarmentRoot>(at).is_some() {
                        return false;
                    }
                    cur = world.get::<ChildOf>(at).map(|parent| parent.parent());
                }
                true
            })
            .collect();
        let named = |w: &World, name: &str| all.iter().copied().find(|&e| w.get::<Name>(e).is_some_and(|n| n.as_str() == name));
        let node = match &p.source_node {
            Some(n) => named(world, n),
            None => (all.len() > 1).then_some(root),
        };
        let Some(node) = node else {
            all_done = false;
            continue;
        };
        let pending = world.entity_mut(root).take::<PendingGltf>().expect("queried");
        // A retry must not add the root offset twice to a root that survives the respawn.
        let retry = Box::new(PendingGltf { root_offset: if node == root { [0.0; 3] } else { pending.root_offset }, ..pending.clone() });
        let PendingGltf {
            pose,
            root_offset,
            colors,
            mask,
            source_node,
            bind_reset,
            tags,
            clip,
            rigged,
            assembly,
            morph_weights,
            canonical_pose,
            canonical_root_delta,
            ..
        } = pending;
        // Reset first: it rewrites every joint Transform, which would undo the node placement and root offset below if one is a joint.
        if bind_reset {
            super::bind::reset_to_bind_pose(world, &all);
        }
        // Before any pose or clip lands: lookAt measures its head turn from the rest gaze.
        super::rig::capture_rest_gaze(world, root);

        // A rigged projection also waits on a clip without overrides: the rig pass must read (and may write) evaluated joints,
        // and the dropped player can no longer overwrite lookAt/aimAt rotations.
        let layer = clip.is_some() && (!pose.is_empty() || !morph_weights.is_empty() || rigged);
        if let Some((handle, seconds)) = clip {
            super::clip::play_clip(world, &all, handle, seconds)?;
        }
        if layer {
            all_done = false;
            world.entity_mut(root).insert(LayerPose {
                pose: pose.clone(),
                morph_weights: morph_weights.clone(),
                entities: all.clone(),
                wait: LAYER_WAIT,
                retry,
            });
        }
        if source_node.is_some() {
            let parent = world.get::<ChildOf>(node).map(|c| c.parent());
            let siblings: Vec<Entity> = parent.and_then(|pa| world.get::<Children>(pa)).map(|c| c.iter().filter(|&e| e != node).collect()).unwrap_or_default();
            for s in siblings {
                world.entity_mut(s).insert(Visibility::Hidden);
            }
            // The placement transform positions the model; keep its authored height/scale.
            if let Some(mut t) = world.get_mut::<Transform>(node) {
                t.translation.x = 0.0;
                t.translation.z = 0.0;
            }
        }
        if let Some(mut t) = world.get_mut::<Transform>(node) {
            t.translation += Vec3::from(root_offset);
        }
        for (tag, node_name) in &tags {
            if let Err(e) = spawn_tag(world, &all, tag, node_name) {
                first_error.get_or_insert(e);
            }
        }
        for &e in &all {
            if let Some(cmap) = &canonical_pose {
                if let Some(q_raw) = world.get::<Name>(e).and_then(|n| cmap.get(n.as_str())).copied()
                    && let Some(mut t) = world.get_mut::<Transform>(e)
                {
                    t.rotation = q_raw;
                }
                if let Some((pelvis_name, delta)) = &canonical_root_delta
                    && world.get::<Name>(e).is_some_and(|n| n.as_str() == pelvis_name)
                    && let Some(mut t) = world.get_mut::<Transform>(e)
                {
                    t.translation += *delta;
                }
            } else {
                let joint = world.get::<Name>(e).and_then(|n| pose.get(n.as_str())).copied();
                if let (Some(r), Some(mut t)) = (joint.filter(|_| !layer), world.get_mut::<Transform>(e)) {
                    t.rotation *= r;
                }
            }
        }
        if !layer {
            apply_morph_weights(world, &all, &morph_weights);
        }
        restyle(world, &all, &colors, mask);
        super::assembly::toggle_nodes(world, &all, &assembly);
        if !assembly.skins.is_empty() {
            all_done = false;
            super::assembly::spawn_garments(world, root, &assembly, &colors, mask, &morph_weights);
        }
    }
    if let Some(e) = first_error {
        return Err(e);
    }
    // T-057/T-062: once every pose and clip is in the joints, solve constraints and sockets (once per projection).
    if all_done && world.remove_resource::<super::rig::RigPending>().is_some() {
        super::rig::apply(world)?;
    }
    Ok(all_done)
}

/// Sets named (or `target<index>`) morph target weights on every morphed mesh under `entities` (T-089).
/// Handles both `MorphWeights` (node holders spawned by `bevy_gltf`) and `MeshMorphWeights::Value` (rebound garments).
pub(super) fn apply_morph_weights(world: &mut World, entities: &[Entity], weights: &BTreeMap<String, f32>) {
    if weights.is_empty() {
        return;
    }
    let mut targets: Vec<(Entity, Option<Vec<String>>, bool)> = Vec::new();
    {
        let meshes = world.get_resource::<Assets<Mesh>>();
        let names_of =
            |handle: &Handle<Mesh>| meshes.and_then(|m| m.get(handle)).and_then(|m| m.try_morph_target_names().ok().flatten()).map(<[String]>::to_vec);
        for &e in entities {
            if let Some(mw) = world.get::<bevy::mesh::morph::MorphWeights>(e) {
                targets.push((e, mw.first_mesh().and_then(names_of), true));
            } else if let Some(bevy::mesh::morph::MeshMorphWeights::Value { .. }) = world.get::<bevy::mesh::morph::MeshMorphWeights>(e) {
                targets.push((e, world.get::<Mesh3d>(e).and_then(|m| names_of(&m.0)), false));
            }
        }
    }
    let write = |slice: &mut [f32], names: &Option<Vec<String>>| {
        for (i, slot) in slice.iter_mut().enumerate() {
            let by_name = names.as_ref().and_then(|ns| ns.get(i)).filter(|n| !n.is_empty()).and_then(|n| weights.get(n.as_str()));
            if let Some(&w) = by_name.or_else(|| weights.get(&format!("target{i}"))) {
                *slot = w;
            }
        }
    };
    for (e, names, is_holder) in targets {
        if is_holder {
            if let Some(mut mw) = world.get_mut::<bevy::mesh::morph::MorphWeights>(e) {
                write(mw.weights_mut(), &names);
            }
        } else if let Some(mut mmw) = world.get_mut::<bevy::mesh::morph::MeshMorphWeights>(e)
            && let bevy::mesh::morph::MeshMorphWeights::Value { weights: slice } = mmw.as_mut()
        {
            write(slice, &names);
        }
    }
}

/// Apply slot colours/textures and the mask colour to the materials of `entities`.
pub(super) fn restyle(world: &mut World, entities: &[Entity], colors: &BTreeMap<String, SlotValue>, mask: Option<Color>) {
    for &e in entities {
        let slot = world.get::<GltfMaterialName>(e).map(|m| m.0.clone());
        let Some(current) = world.get::<MeshMaterial3d<StandardMaterial>>(e).map(|m| m.0.clone()) else { continue };
        let value = slot.and_then(|s| colors.get(&s).cloned());
        if mask.is_some() || value.is_some() {
            let mut mats = world.resource_mut::<Assets<StandardMaterial>>();
            let m = edit_material(mats.get(&current).cloned().unwrap_or_default(), mask, value);
            let h = mats.add(m);
            world.entity_mut(e).insert(MeshMaterial3d(h));
        }
    }
}

/// The edited copy of a slot's material. B-021: a `#` colour replaces the texture (it does not tint it); a texture file is
/// shown as is on a white base; the mask colour replaces both, unlit.
fn edit_material(mut m: StandardMaterial, mask: Option<Color>, value: Option<SlotValue>) -> StandardMaterial {
    match (mask, value) {
        (Some(c), _) => {
            m.base_color = c;
            m.base_color_texture = None;
            m.unlit = true;
        }
        (None, Some(SlotValue::Color(c))) => {
            m.base_color = c;
            m.base_color_texture = None;
        }
        (None, Some(SlotValue::Texture(h))) => {
            m.base_color = Color::WHITE;
            m.base_color_texture = Some(h);
        }
        (None, None) => {}
    }
    m
}

/// B-018: a marker child of the tagged joint. Its offset and size are in metres: the joint's accumulated scale is divided out.
fn spawn_tag(world: &mut World, all: &[Entity], tag: &BoneTag, node_name: &str) -> Result<(), RuntimeError> {
    let bad = |what: String| RuntimeError::Asset(format!("bone tag `{}`: {what}", tag.id));
    let joint = all
        .iter()
        .copied()
        .find(|&e| world.get::<Name>(e).is_some_and(|n| n.as_str() == node_name))
        .ok_or_else(|| bad(format!("the model has no node `{node_name}`")))?;
    let mesh = tag_mesh(&tag.shape).ok_or_else(|| bad(format!("unknown shape `{}` (sphere | cube)", tag.shape)))?;
    let color = hex_color(&tag.color_hex).ok_or_else(|| bad(format!("invalid colour `{}`", tag.color_hex)))?;
    // Keep the sign (mirrored joints) and only guard the magnitude. shortcut: component-wise product, so a rotated joint under
    // non-uniform scale is approximate; compose the full transform if a rig needs it.
    let inv = Vec3::ONE / accumulated_scale(world, joint).map(|s| if s.abs() < 1e-6 { 1e-6_f32.copysign(s) } else { s });
    let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
    let material = world.resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial { base_color: color, unlit: true, ..default() });
    let transform = Transform { translation: Vec3::from(tag.offset) * inv, scale: Vec3::from(tag.scale) * inv, ..default() };
    world.spawn((Mesh3d(mesh), MeshMaterial3d(material), transform, ChildOf(joint)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_replaces_dark_and_light_textures_alike() {
        let mut images = Assets::<Image>::default();
        let mut textured = |rgba: [u8; 4]| StandardMaterial {
            base_color: Color::srgb(0.3, 0.3, 0.3),
            base_color_texture: Some(images.add(Image::new_fill(
                bevy::render::render_resource::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                bevy::render::render_resource::TextureDimension::D2,
                &rgba,
                bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::default(),
            ))),
            ..default()
        };
        let (dark, light) = (textured([10, 10, 10, 255]), textured([240, 240, 240, 255]));
        let red = Color::srgb(1.0, 0.0, 0.0);
        for m in [dark, light] {
            let out = edit_material(m, None, Some(SlotValue::Color(red)));
            assert_eq!((out.base_color, out.base_color_texture), (red, None), "the colour replaces the texture, whatever its brightness");
        }
        let tex = textured([0; 4]).base_color_texture.unwrap();
        let out = edit_material(StandardMaterial::default(), None, Some(SlotValue::Texture(tex.clone())));
        assert_eq!((out.base_color, out.base_color_texture), (Color::WHITE, Some(tex)));
    }

    #[test]
    fn morph_weights_apply_by_target_name_and_index_fallback() {
        let mut world = World::new();
        let mut meshes = Assets::<Mesh>::default();
        let mut mesh = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::default());
        mesh.set_morph_target_names(vec!["body_fullness".into(), String::new(), "muscularity".into()]);
        let handle = meshes.add(mesh);
        world.insert_resource(meshes);

        let holder = world.spawn(bevy::mesh::morph::MorphWeights::new(vec![0.0, 0.0, 0.2], Some(handle.clone())).unwrap()).id();
        let direct = world.spawn((Mesh3d(handle), bevy::mesh::morph::MeshMorphWeights::Value { weights: vec![0.0, 0.0, 0.2] })).id();
        let weights = BTreeMap::from([("body_fullness".into(), 0.75), ("target1".into(), 0.4), ("unused".into(), 1.0)]);

        apply_morph_weights(&mut world, &[holder, direct], &weights);

        assert_eq!(world.get::<bevy::mesh::morph::MorphWeights>(holder).unwrap().weights(), &[0.75, 0.4, 0.2]);
        let bevy::mesh::morph::MeshMorphWeights::Value { weights: got } = world.get::<bevy::mesh::morph::MeshMorphWeights>(direct).unwrap() else {
            panic!("expected direct weights");
        };
        assert_eq!(got.as_slice(), &[0.75, 0.4, 0.2]);
    }
}
