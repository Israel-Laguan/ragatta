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

impl Studio {
    /// Applies node selection, pose and materials to glTF placements whose scene has spawned.
    /// Returns true once none are pending.
    pub(super) fn apply_ready_gltfs(&mut self) -> Result<bool, RuntimeError> {
        let world = self.world();
        let pending: Vec<Entity> = world.query_filtered::<Entity, With<PendingGltf>>().iter(world).collect();
        let mut all_done = true;
        for root in pending {
            let p = world.get::<PendingGltf>(root).expect("queried");
            if let LoadState::Failed(err) = world.resource::<AssetServer>().load_state(&p.handle) {
                return Err(RuntimeError::Asset(err.to_string()));
            }
            let mut textures_pending = false;
            for v in p.colors.values() {
                let SlotValue::Texture(h) = v else { continue };
                match world.resource::<AssetServer>().load_state(h) {
                    LoadState::Failed(err) => return Err(RuntimeError::Asset(err.to_string())),
                    LoadState::Loaded => {}
                    _ => textures_pending = true,
                }
            }
            if let Some((c, _)) = &p.clip {
                match world.resource::<AssetServer>().load_state(c) {
                    LoadState::Failed(err) => return Err(RuntimeError::Asset(err.to_string())),
                    LoadState::Loaded => {}
                    _ => textures_pending = true,
                }
            }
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
            let PendingGltf { pose, root_offset, colors, mask, source_node, bind_reset, clip, .. } =
                world.entity_mut(root).take::<PendingGltf>().expect("queried");
            // Reset first: it rewrites every joint Transform, which would undo the node placement and root offset below if one is a joint.
            if bind_reset {
                super::bind::reset_to_bind_pose(world, &all);
            }

            if let Some((handle, seconds)) = clip {
                super::clip::play_clip(world, &all, handle, seconds)?;
            }
            if source_node.is_some() {
                let parent = world.get::<ChildOf>(node).map(|c| c.parent());
                let siblings: Vec<Entity> =
                    parent.and_then(|pa| world.get::<Children>(pa)).map(|c| c.iter().filter(|&e| e != node).collect()).unwrap_or_default();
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
                if let (Some(r), Some(mut t)) = (joint, world.get_mut::<Transform>(e)) {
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
        Ok(all_done)
    }
}
