//! T-066: `builtin:sprite`, a camera-facing textured quad placed like any other asset, so cut overrides, history and sockets apply.
//! The `color` slot is a PNG path (alpha-blended in pbr) or a `#hex` flat colour. Mask and depth passes keep only the texels with
//! alpha >= 0.5, painted flat, so transparent texels neither count toward the silhouette nor occlude depth.

use super::util::{hex_color, load_texture, texture_asset_path};
use super::{Placed, Projected, Resident};
use crate::RuntimeError;
use bevy::asset::{LoadState, RenderAssetUsages};
use bevy::prelude::*;
use ragatta_core::{AssetDef, Placement};

pub(super) const URI: &str = "builtin:sprite";

/// The capture camera's rotation: the sprite root's orientation, also after a socket moves it.
#[derive(Component)]
pub(super) struct Billboard(pub(super) Quat);

/// A sprite whose texture must load before the capture; with `matte`, its quad then gets the flat mask material.
#[derive(Component)]
pub(super) struct PendingSprite {
    texture: Handle<Image>,
    quad: Entity,
    matte: Option<Color>,
}

/// Spawns the sprite root (facing the camera) and its unit XY quad, centred on the root.
pub(super) fn spawn(
    world: &mut World,
    resident: &mut Resident,
    asset: &AssetDef,
    p: &Placement,
    (tf, vis, placed): (Transform, Visibility, Placed),
    mask: Option<Color>,
    facing: Quat,
) -> Result<(), RuntimeError> {
    let slot = p.material_overrides.get("color").or_else(|| asset.material_slots.get("color"));
    let (mut color, mut texture) = (Color::WHITE, None);
    match slot {
        // Mask and depth paint their own colour, so a bad `#` value must not fail them (as for `builtin:box`).
        Some(v) if v.starts_with('#') => {
            if mask.is_none() {
                color = hex_color(v).ok_or_else(|| RuntimeError::Asset(format!("{URI} slot `color`: invalid colour `{v}`")))?;
            }
        }
        Some(v) => {
            let path = texture_asset_path(v);
            let server = world.resource::<AssetServer>().clone();
            // Kept on the CPU too (unlike slot textures): the mask passes derive an alpha matte from it. Its own key, so a glTF
            // slot loading the same file render-world only does not share the handle.
            let usage = RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD;
            texture = Some(load_texture(&server, resident, format!("\0sprite\0{path}"), &path, usage));
        }
        None => {}
    }
    let material = StandardMaterial {
        base_color: mask.unwrap_or(color),
        base_color_texture: texture.clone().filter(|_| mask.is_none()),
        alpha_mode: if texture.is_some() && mask.is_none() { AlphaMode::Blend } else { AlphaMode::Opaque },
        unlit: true,
        double_sided: true,
        cull_mode: None,
        ..default()
    };
    let material = world.resource_mut::<Assets<StandardMaterial>>().add(material);
    let quad = world.resource_mut::<Assets<Mesh>>().add(Rectangle::new(1.0, 1.0));
    // The placement's own rotation is replaced by the camera's; the pivot turns with it.
    let tf = Transform { translation: Vec3::from(p.transform.pos) - facing * placed.pivot, rotation: facing, ..tf };
    let root = world.spawn((tf, vis, placed, Billboard(facing), Projected)).id();
    let quad = world.spawn((Mesh3d(quad), MeshMaterial3d(material), ChildOf(root))).id();
    if let Some(texture) = texture {
        world.entity_mut(root).insert(PendingSprite { texture, quad, matte: mask });
    }
    Ok(())
}

/// Finishes sprites whose texture has loaded. Returns whether none are pending, and the first load error: a failed sprite stops
/// being pending, and its handle is reloaded by the next projection.
pub(super) fn apply_ready(world: &mut World) -> (bool, Option<RuntimeError>) {
    let pending: Vec<Entity> = world.query_filtered::<Entity, With<PendingSprite>>().iter(world).collect();
    let (mut done, mut error) = (true, None);
    for root in pending {
        let id = world.get::<PendingSprite>(root).expect("queried").texture.id();
        match world.resource::<AssetServer>().get_load_state(id) {
            Some(LoadState::Failed(e)) => {
                world.entity_mut(root).remove::<PendingSprite>();
                error.get_or_insert(RuntimeError::Asset(e.to_string()));
            }
            Some(LoadState::Loaded) => {
                let s = world.entity_mut(root).take::<PendingSprite>().expect("queried");
                let Some(c) = s.matte else { continue };
                let src = world.resource::<Assets<Image>>().get(&s.texture).cloned().ok_or_else(|| "no CPU copy".to_string());
                let matte = match src.and_then(|i| i.try_into_dynamic().map_err(|e| e.to_string())) {
                    Ok(img) => matte(img.to_rgba8()),
                    Err(why) => {
                        error.get_or_insert(RuntimeError::Asset(format!("{URI} texture: {why}")));
                        continue;
                    }
                };
                // shortcut: the matte is rebuilt per mask render, not cached; cache it if sprite textures get large.
                let image = Image::from_dynamic(image::DynamicImage::ImageRgba8(matte), true, RenderAssetUsages::RENDER_WORLD);
                let image = world.resource_mut::<Assets<Image>>().add(image);
                let material = StandardMaterial {
                    base_color: c,
                    base_color_texture: Some(image),
                    alpha_mode: AlphaMode::Mask(0.5),
                    unlit: true,
                    double_sided: true,
                    cull_mode: None,
                    ..default()
                };
                let material = world.resource_mut::<Assets<StandardMaterial>>().add(material);
                world.entity_mut(s.quad).insert(MeshMaterial3d(material));
            }
            _ => done = false,
        }
    }
    (done, error)
}

/// White texels with the source alpha: a flat colour times this is exact where alpha passes the cutoff.
fn matte(mut img: image::RgbaImage) -> image::RgbaImage {
    img.pixels_mut().for_each(|p| p.0 = [255, 255, 255, p.0[3]]);
    img
}

#[cfg(test)]
mod tests {
    #[test]
    fn matte_keeps_alpha_and_whitens_colour() {
        let img = image::RgbaImage::from_fn(2, 1, |x, _| image::Rgba(if x == 0 { [10, 20, 30, 0] } else { [200, 0, 0, 255] }));
        let m = super::matte(img);
        assert_eq!((m.get_pixel(0, 0).0, m.get_pixel(1, 0).0), ([255, 255, 255, 0], [255, 255, 255, 255]));
    }
}
