//! Applying node selection, pose and materials to glTF placements once their scene has spawned.

use super::util::{SlotValue, accumulated_scale, descendants, euler_deg, hex_color, tag_mesh};
use super::*;

/// A glTF placement whose node-selection / pose / materials still need applying after spawn.
#[derive(Component, Clone)]
pub(super) struct PendingGltf {
    pub(super) handle: UntypedHandle,
    pub(super) source_node: Option<String>,
    pub(super) pose: BTreeMap<String, Vec3Arr>,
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
}

/// Updates the animation system needs to show a freshly sought clip in the joints' transforms.
const LAYER_WAIT: u8 = 2;

/// Bone overrides waiting for the clip under them to be evaluated (T-051). The animation system rewrites every animated joint
/// each frame, so the overrides go on after the first evaluation, and the players are then removed to keep the result.
#[derive(Component)]
pub(super) struct LayerPose {
    pose: BTreeMap<String, Vec3Arr>,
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
        let LayerPose { pose, entities, .. } = layer;
        for e in entities {
            let joint = world.get::<Name>(e).and_then(|n| pose.get(n.as_str())).copied();
            if let (Some(r), Some(mut t)) = (joint, world.get_mut::<Transform>(e)) {
                t.rotation *= euler_deg(r);
            }
            world.entity_mut(e).remove::<AnimationPlayer>();
        }
    }
    for root in pending {
        let p = world.get::<PendingGltf>(root).expect("queried");
        let server = world.resource::<AssetServer>();
        let textures = p.colors.values().filter_map(|v| if let SlotValue::Texture(h) = v { Some(h.id().untyped()) } else { None });
        let deps: Vec<_> = std::iter::once(p.handle.id()).chain(textures).chain(p.clip.as_ref().map(|(c, _)| c.id().untyped())).collect();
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
        let all = descendants(world, root);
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
        let PendingGltf { pose, root_offset, colors, mask, source_node, bind_reset, tags, clip, rigged, .. } = pending;
        // Reset first: it rewrites every joint Transform, which would undo the node placement and root offset below if one is a joint.
        if bind_reset {
            super::bind::reset_to_bind_pose(world, &all);
        }
        // Before any pose or clip lands: lookAt measures its head turn from the rest gaze.
        super::rig::capture_rest_gaze(world, root);

        // A rigged projection also waits on a clip without overrides: the rig pass must read (and may write) evaluated joints,
        // and the dropped player can no longer overwrite lookAt/aimAt rotations.
        let layer = clip.is_some() && (!pose.is_empty() || rigged);
        if let Some((handle, seconds)) = clip {
            super::clip::play_clip(world, &all, handle, seconds)?;
        }
        if layer {
            all_done = false;
            world.entity_mut(root).insert(LayerPose { pose: pose.clone(), entities: all.clone(), wait: LAYER_WAIT, retry });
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
            let joint = world.get::<Name>(e).and_then(|n| pose.get(n.as_str())).copied();
            if let (Some(r), Some(mut t)) = (joint.filter(|_| !layer), world.get_mut::<Transform>(e)) {
                t.rotation *= euler_deg(r);
            }
            let slot = world.get::<GltfMaterialName>(e).map(|m| m.0.clone());
            let current = world.get::<MeshMaterial3d<StandardMaterial>>(e).map(|m| m.0.clone());
            let Some(current) = current else { continue };
            let value = slot.and_then(|s| colors.get(&s).cloned());
            if mask.is_some() || value.is_some() {
                let mut mats = world.resource_mut::<Assets<StandardMaterial>>();
                let m = edit_material(mats.get(&current).cloned().unwrap_or_default(), mask, value);
                let h = mats.add(m);
                world.entity_mut(e).insert(MeshMaterial3d(h));
            }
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
}
