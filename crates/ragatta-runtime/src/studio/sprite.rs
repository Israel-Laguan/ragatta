//! T-066: `builtin:sprite`, a camera-facing textured quad placed like any other asset, so cut overrides, history and sockets apply.
//! The `color` slot is a PNG path (alpha-blended in pbr) or a `#hex` flat colour. Mask and depth passes keep only the texels with
//! alpha >= 0.5, painted flat, so transparent texels neither count toward the silhouette nor occlude depth.

use super::util::{camera_rotation, hex_color, load_texture, texture_asset_path};
use super::{Placed, Projected, Resident};
use crate::RuntimeError;
use bevy::asset::{LoadState, RenderAssetUsages};
use bevy::prelude::*;
use ragatta_core::{AssetDef, CameraDef, Placement};
use std::collections::HashMap;

pub(super) const URI: &str = "builtin:sprite";

/// The capture camera's rotation: the sprite root's orientation, also after a socket moves it.
#[derive(Component)]
pub(super) struct Billboard(pub(super) Quat);

/// Alpha mattes by source texture: built once per texture and kept with the world, like the resident textures they come from.
#[derive(Resource, Default)]
struct Mattes(HashMap<AssetId<Image>, Handle<Image>>);

/// A sprite whose texture must load before the capture; with `matte`, its quad then gets the flat mask material.
#[derive(Component)]
pub(super) struct PendingSprite {
    texture: Handle<Image>,
    /// The PNG on disk: the matte is read from it, as the image asset keeps no CPU copy (T-030).
    file: std::path::PathBuf,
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
            // Render-world only, like slot textures: Bevy shares one asset per path, so a CPU copy could not be relied on anyway.
            let handle = load_texture(&server, resident, path.clone(), &path, RenderAssetUsages::RENDER_WORLD);
            texture = Some((handle, std::path::absolute(v).unwrap_or_else(|_| v.into())));
        }
        None => {}
    }
    let material = StandardMaterial {
        base_color: mask.unwrap_or(color),
        base_color_texture: texture.as_ref().filter(|_| mask.is_none()).map(|(h, _)| h.clone()),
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
    if let Some((texture, file)) = texture {
        world.entity_mut(root).insert(PendingSprite { texture, file, quad, matte: mask });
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
                let image = match matte_of(world, &s.texture, &s.file) {
                    Ok(h) => h,
                    Err(why) => {
                        error.get_or_insert(RuntimeError::Asset(format!("{URI} texture: {why}")));
                        continue;
                    }
                };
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

/// The cached matte of a loaded texture, built from its file on first use.
fn matte_of(world: &mut World, texture: &Handle<Image>, file: &std::path::Path) -> Result<Handle<Image>, String> {
    if let Some(h) = world.get_resource::<Mattes>().and_then(|m| m.0.get(&texture.id())) {
        return Ok(h.clone());
    }
    let img = matte(image::open(file).map_err(|e| format!("{}: {e}", file.display()))?.to_rgba8());
    let h = world.resource_mut::<Assets<Image>>().add(Image::from_dynamic(image::DynamicImage::ImageRgba8(img), true, RenderAssetUsages::RENDER_WORLD));
    world.get_resource_or_insert_with(Mattes::default).0.insert(texture.id(), h.clone());
    Ok(h)
}

/// Turns every projected sprite toward `cam` about its pivot point, where its placement or socket put it. The live viewport
/// calls this each frame, so sprites follow the orbit view between projections; a capture is already built facing its camera.
pub fn face(world: &mut World, cam: &CameraDef) {
    let q = camera_rotation(cam);
    for (mut t, mut b, placed) in world.query::<(&mut Transform, &mut Billboard, &Placed)>().iter_mut(world) {
        if b.0 != q {
            t.translation += b.0 * placed.pivot - q * placed.pivot;
            (t.rotation, b.0) = (q, q);
        }
    }
}

/// White texels with the source alpha: a flat colour times this is exact where alpha passes the cutoff.
fn matte(mut img: image::RgbaImage) -> image::RgbaImage {
    img.pixels_mut().for_each(|p| p.0 = [255, 255, 255, p.0[3]]);
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_turns_the_sprite_about_its_pivot_point() {
        let cam = |pos: [f32; 3], roll_deg: f32| -> CameraDef {
            serde_json::from_value(serde_json::json!({ "pos": pos, "target": [0.0, 1.0, 0.0], "rollDeg": roll_deg, "focalLengthMm": 35.0 })).unwrap()
        };
        let p: Placement = serde_json::from_value(serde_json::json!({ "id": "fx", "assetId": "FX" })).unwrap();
        let placed = Placed {
            id: "fx".into(),
            landmarks: vec![],
            pivot: Vec3::new(0.0, -0.3, 0.0),
            forward: Vec3::Z,
            bone_map: Default::default(),
            rig_profile: None,
            unit_scale: 1.0,
            placement: p,
        };
        let mut world = World::new();
        let q0 = camera_rotation(&cam([0.0, 1.0, 4.0], 0.0));
        let anchor = Vec3::new(0.0, 1.0, 0.0);
        let e = world.spawn((Transform::from_translation(anchor - q0 * placed.pivot).with_rotation(q0), Billboard(q0), placed)).id();
        let turned = cam([3.0, 2.0, 1.0], 25.0);
        face(&mut world, &turned);
        let t = *world.get::<Transform>(e).unwrap();
        assert_eq!(t.rotation, camera_rotation(&turned));
        assert!((t.translation + t.rotation * Vec3::new(0.0, -0.3, 0.0) - anchor).length() < 1e-5, "the pivot point stays where it was put");
    }

    #[test]
    fn matte_keeps_alpha_and_whitens_colour() {
        let img = image::RgbaImage::from_fn(2, 1, |x, _| image::Rgba(if x == 0 { [10, 20, 30, 0] } else { [200, 0, 0, 255] }));
        let m = matte(img);
        assert_eq!((m.get_pixel(0, 0).0, m.get_pixel(1, 0).0), ([255, 255, 255, 0], [255, 255, 255, 255]));
    }
}
