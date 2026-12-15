//! Applying node selection, pose and materials to glTF placements once their scene has spawned.

use super::util::{SlotValue, descendants, euler_deg};
use super::*;

/// A glTF placement whose node-selection / pose / materials still need applying after spawn.
#[derive(Component)]
pub(super) struct PendingGltf {
    pub(super) handle: UntypedHandle,
    pub(super) source_node: Option<String>,
    pub(super) pose: BTreeMap<String, Vec3Arr>,
    pub(super) root_offset: Vec3Arr,
    pub(super) colors: BTreeMap<String, SlotValue>,
    pub(super) mask: Option<Color>,
    pub(super) bind_reset: bool,
    /// A baked clip to show and the time in seconds.
    pub(super) clip: Option<(Handle<AnimationClip>, f32)>,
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
}

/// Applies node selection, pose and materials to glTF placements whose scene has spawned.
/// Returns true once none are pending. A placement whose file, texture or clip failed to load stops being pending
/// (so the others still get applied and later calls do not repeat the error); the first such error is returned.
pub fn apply_ready_gltfs(world: &mut World) -> Result<bool, RuntimeError> {
    let pending: Vec<Entity> = world.query_filtered::<Entity, With<PendingGltf>>().iter(world).collect();
    let mut all_done = true;
    let mut first_error = None;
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
        let PendingGltf { pose, root_offset, colors, mask, source_node, bind_reset, clip, .. } = world.entity_mut(root).take::<PendingGltf>().expect("queried");
        // Reset first: it rewrites every joint Transform, which would undo the node placement and root offset below if one is a joint.
        if bind_reset {
            super::bind::reset_to_bind_pose(world, &all);
        }

        let layer = clip.is_some() && !pose.is_empty();
        if let Some((handle, seconds)) = clip {
            super::clip::play_clip(world, &all, handle, seconds)?;
        }
        if layer {
            all_done = false;
            world.entity_mut(root).insert(LayerPose { pose: pose.clone(), entities: all.clone(), wait: LAYER_WAIT });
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
                let mut m = mats.get(&current).cloned().unwrap_or_default();
                match (mask, value) {
                    (Some(c), _) => {
                        m.base_color = c;
                        m.base_color_texture = None;
                        m.unlit = true;
                    }
                    (None, Some(SlotValue::Color(c))) => m.base_color = c,
                    (None, Some(SlotValue::Texture(h))) => {
                        m.base_color = Color::WHITE;
                        m.base_color_texture = Some(h);
                    }
                    (None, None) => {}
                }
                let h = mats.add(m);
                world.entity_mut(e).insert(MeshMaterial3d(h));
            }
        }
    }
    first_error.map_or(Ok(all_done), Err)
}
