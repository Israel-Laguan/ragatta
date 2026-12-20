//! F-009: particles as camera-facing unlit quads. One shared mesh and one material per distinct colour, so Bevy batches them.
//! shortcut: the pbr pass and the pbr layer of cel only (mask and depth stay particle-free, so the cel outline ignores them: particles are not scene objects), and no soft edges or sorting;
//! upgrade if a scene needs alpha-blended smoke.

use super::Projected;
use bevy::{pbr::StandardMaterial, prelude::*};
use ragatta_core::Particle;
use std::collections::HashMap;

#[derive(Component)]
pub(super) struct Quad;
pub fn spawn(world: &mut World, particles: &[Particle], camera_pos: Vec3) {
    if particles.is_empty() {
        return;
    }
    let quad = world.resource_mut::<Assets<Mesh>>().add(Rectangle::new(1.0, 1.0));
    let mut materials: HashMap<[u32; 3], Handle<StandardMaterial>> = HashMap::new();
    for p in particles {
        let material = materials
            .entry(p.color.map(f32::to_bits))
            .or_insert_with(|| {
                let [r, g, b] = p.color;
                world.resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial {
                    base_color: Color::srgb(r, g, b),
                    unlit: true,
                    double_sided: true,
                    cull_mode: None,
                    ..default()
                })
            })
            .clone();
        let pos = Vec3::from(p.pos);
        // Rectangle faces +Z; looking away from the camera turns that face towards it.
        let tf = Transform::from_translation(pos).looking_at(pos + (pos - camera_pos), Vec3::Y).with_scale(Vec3::splat(p.size_m));
        world.spawn((Mesh3d(quad.clone()), MeshMaterial3d(material), tf, Quad, Projected));
    }
}
