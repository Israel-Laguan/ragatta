//! Pure helpers for `Studio`: colours, rotations, hierarchy walks and material-slot values.

use crate::RuntimeError;
use crate::blob::sha256_hex;
use bevy::asset::{LoadState, RenderAssetUsages};

use bevy::image::{ImageAddressMode, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use ragatta_core::{AssetDef, BoneTarget, CameraDef, Placement, Vec3Arr};
use std::collections::{BTreeMap, HashMap};

/// What a material slot is set to: a `#hex` colour, or a texture file used as base colour.
#[derive(Clone)]
pub(super) enum SlotValue {
    Color(Color),
    Texture(Handle<Image>),
}

/// Asset-server path for a texture file: relative paths resolve against the current directory,
/// absolute paths are kept (the asset root is `/`, so the leading `/` is dropped).
pub(super) fn texture_asset_path(value: &str) -> String {
    let abs = std::path::absolute(value).unwrap_or_else(|_| value.into());
    abs.to_string_lossy().trim_start_matches('/').to_string()
}

/// A texture file kept resident under `key`; a failed handle is reloaded so a fixed file is retried (T-031).
/// T-032: tile (UV > 1 wraps) with linear filtering, like glTF's own default. `usage`: T-030 keeps slot textures render-world only.
pub(super) fn load_texture(server: &AssetServer, resident: &mut super::Resident, key: String, path: &str, usage: RenderAssetUsages) -> Handle<Image> {
    // A PathBuf is never parsed for `#label` syntax.
    let path = std::path::PathBuf::from(path);
    let load = || {
        let sampler =
            ImageSamplerDescriptor { address_mode_u: ImageAddressMode::Repeat, address_mode_v: ImageAddressMode::Repeat, ..ImageSamplerDescriptor::linear() };
        server
            .load_builder()
            .with_settings(move |s: &mut ImageLoaderSettings| {
                s.sampler = ImageSampler::Descriptor(sampler.clone());
                s.asset_usage = usage;
            })
            .load::<Image>(path.clone())
            .untyped()
    };
    let h = resident.entry(key).or_insert_with(load);
    if matches!(server.load_state(&*h), LoadState::Failed(_)) {
        *h = load();
    }
    h.clone().typed()
}

/// The capture camera's orientation, roll included.
pub(super) fn camera_rotation(cam: &CameraDef) -> Quat {
    let mut tf = Transform::from_translation(Vec3::from(cam.pos)).looking_at(Vec3::from(cam.target), Vec3::Y);
    tf.rotate_local_z(-cam.roll_deg.to_radians());
    tf.rotation
}

/// Parses slot -> value strings; later entries win. A `#` value must be a valid colour, anything else is a texture file.
pub(super) fn slot_values<'a>(
    slots: impl Iterator<Item = (&'a String, &'a String)>,
    mut texture: impl FnMut(&str) -> Handle<Image>,
) -> Result<BTreeMap<String, SlotValue>, RuntimeError> {
    slots
        .map(|(slot, v)| {
            let value = if v.starts_with('#') {
                SlotValue::Color(hex_color(v).ok_or_else(|| RuntimeError::Asset(format!("material slot `{slot}`: invalid colour `{v}`")))?)
            } else {
                SlotValue::Texture(texture(&texture_asset_path(v)))
            };
            Ok((slot.clone(), value))
        })
        .collect()
}

/// T-054: a `builtin:box` is coloured by its `color` slot (the placement's `materialOverrides`, else the asset's `materialSlots`).
/// `None`: the default furniture beige. Only a `#` colour makes sense on a flat box.
pub(super) fn box_color(asset: &AssetDef, p: &Placement) -> Result<Option<Color>, RuntimeError> {
    let Some(v) = p.material_overrides.get("color").or_else(|| asset.material_slots.get("color")) else { return Ok(None) };
    Some(v)
        .filter(|v| v.starts_with('#'))
        .and_then(|v| hex_color(v))
        .map(Some)
        .ok_or_else(|| RuntimeError::Asset(format!("builtin:box slot `color` must be a #RRGGBB colour, got `{v}`")))
}

pub(super) fn hex_color(s: &str) -> Option<Color> {
    Srgba::hex(s.trim_start_matches('#')).ok().map(Color::Srgba)
}

/// Stable per-placement colour for the semantic mask pass.
pub(super) fn mask_rgb(id: &str) -> [u8; 3] {
    let h = sha256_hex(id.as_bytes());
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) | 0x40;
    [b(0), b(2), b(4)]
}

/// The first two ids whose mask colours are equal: their pixel counts would merge.
pub(super) fn mask_collision<'a>(ids: impl IntoIterator<Item = &'a str>) -> Option<(&'a str, &'a str)> {
    let mut seen = HashMap::new();
    ids.into_iter().find_map(|id| seen.insert(mask_rgb(id), id).map(|other| (other, id)))
}

/// Evaluate referenced vertices in render order, morph first and then skin.
pub fn evaluated_bounds(world: &World, root: Entity, head: Option<Entity>) -> Option<(ragatta_core::Bounds3, Option<[f32; 3]>)> {
    use bevy::mesh::{
        VertexAttributeValues as Attr,
        morph::{MeshMorphWeights, MorphWeights},
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    };
    let meshes = world.get_resource::<Assets<Mesh>>()?;
    let (mut low, mut high, mut top) = (Vec3::MAX, Vec3::MIN, None::<Vec3>);
    let skull = head.map(|h| descendants(world, h)).unwrap_or_default();
    for e in descendants(world, root) {
        if world.get::<InheritedVisibility>(e).is_some_and(|v| !v.get()) {
            continue;
        }
        let Some(mesh) = world.get::<Mesh3d>(e).and_then(|m| meshes.get(&m.0)) else { continue };
        let Some(Attr::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { continue };
        let Some(global) = world.get::<GlobalTransform>(e) else { continue };
        let weights = match world.get::<MeshMorphWeights>(e) {
            Some(MeshMorphWeights::Value { weights }) => weights.as_slice(),
            Some(MeshMorphWeights::Reference(owner)) => world.get::<MorphWeights>(*owner).map_or(&[][..], MorphWeights::weights),
            None => &[],
        };
        let skin = world.get::<SkinnedMesh>(e);
        let matrices: Vec<_> = skin
            .and_then(|s| {
                Some(
                    s.joints
                        .iter()
                        .zip(world.get_resource::<Assets<SkinnedMeshInverseBindposes>>()?.get(&s.inverse_bindposes)?.iter())
                        .map(|(j, m)| world.get::<GlobalTransform>(*j).map_or(Mat4::IDENTITY, GlobalTransform::to_matrix) * *m)
                        .collect(),
                )
            })
            .unwrap_or_default();
        let on_head = skull.contains(&e);
        let mut add = |i: usize| {
            let Some(&p) = pos.get(i) else { return };
            let mut v = Vec3::from(p);
            if let Ok(targets) = mesh.try_morph_targets() {
                for (k, w) in weights.iter().enumerate() {
                    if let Some(delta) = targets.get(k * pos.len() + i) {
                        v += delta.position * *w;
                    }
                }
            }
            let mut is_head = on_head;
            let mut point = global.transform_point(v);
            if let (Some(s), Some(Attr::Uint16x4(joints)), Some(Attr::Float32x4(ws))) =
                (skin, mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX), mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT))
            {
                point = Vec3::ZERO;
                for (&j, &w) in joints[i].iter().zip(&ws[i]) {
                    if let Some(m) = matrices.get(j as usize) {
                        point += m.transform_point3(v) * w;
                    }
                    is_head |= w >= 0.25 && s.joints.get(j as usize).copied() == head;
                }
            }
            low = low.min(point);
            high = high.max(point);
            if is_head && top.is_none_or(|t| point.y > t.y) {
                top = Some(point);
            }
        };
        if let Some(indices) = mesh.indices() {
            if mesh.primitive_topology() != bevy::mesh::PrimitiveTopology::TriangleList {
                indices.iter().for_each(add);
                continue;
            }
            for tri in indices.iter().collect::<Vec<_>>().as_chunks::<3>().0.iter() {
                if tri[0] != tri[1] && tri[1] != tri[2] && tri[0] != tri[2] {
                    for &i in tri {
                        add(i)
                    }
                }
            }
        } else {
            (0..pos.len()).for_each(add)
        }
    }
    low.cmple(high).all().then(|| (ragatta_core::Bounds3 { min: low.to_array(), max: high.to_array() }, top.map(|p| p.to_array())))
}

pub(super) fn mask_color(id: &str) -> Color {
    let [r, g, b] = mask_rgb(id);
    Color::srgb_u8(r, g, b)
}

/// Renames pose joints (and applies per-axis signs) through the asset's bone map; names without an entry are used as written.
pub(super) fn resolve_bones(pose: &BTreeMap<String, Vec3Arr>, map: &BTreeMap<String, BoneTarget>) -> BTreeMap<String, Vec3Arr> {
    pose.iter().map(|(bone, rot)| resolve_bone(bone, *rot, map)).collect()
}

fn resolve_bone(bone: &str, rot: Vec3Arr, map: &BTreeMap<String, BoneTarget>) -> (String, Vec3Arr) {
    match map.get(bone) {
        Some(t) => (t.node().to_string(), t.apply(rot)),
        None => (bone.to_string(), rot),
    }
}

/// T-063: adds each variation offset to its node's rotation per axis. Entries are resolved one by one, so a canonical name and
/// the raw node name it maps to (say a group varying `head` and a placement varying `Head_06`) both count.
pub(super) fn add_variation(pose: &mut BTreeMap<String, Vec3Arr>, variation: &BTreeMap<String, Vec3Arr>, map: &BTreeMap<String, BoneTarget>) {
    for (bone, rot) in variation {
        let (node, r) = resolve_bone(bone, *rot, map);
        let e = pose.entry(node).or_default();
        (0..3).for_each(|i| e[i] += r[i]);
    }
}

pub(super) fn euler_deg(r: Vec3Arr) -> Quat {
    Quat::from_euler(EulerRot::XYZ, r[0].to_radians(), r[1].to_radians(), r[2].to_radians())
}

/// The product of the local scales from `e` up to the root: what the entity's own local scale is multiplied by in the world.
pub(super) fn accumulated_scale(world: &World, e: Entity) -> Vec3 {
    let mut scale = Vec3::ONE;
    let mut cur = Some(e);
    while let Some(c) = cur {
        scale *= world.get::<Transform>(c).map_or(Vec3::ONE, |t| t.scale);
        cur = world.get::<ChildOf>(c).map(|p| p.parent());
    }
    scale
}

/// A bone tag's marker mesh: a unit-sized primitive, sized by the tag's scale.
pub(super) fn tag_mesh(shape: &str) -> Option<Mesh> {
    match shape {
        "sphere" => Some(Sphere::new(0.5).into()),
        "cube" | "box" => Some(Cuboid::new(1.0, 1.0, 1.0).into()),
        _ => None,
    }
}

pub(super) fn descendants(world: &World, root: Entity) -> Vec<Entity> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if let Some(children) = world.get::<Children>(e) {
            stack.extend(children.iter());
        }
        out.push(e);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn colours_and_textures_are_told_apart_and_later_wins() {
        let base = map(&[("Skin", "#D9B8A0"), ("Hair", "#000000")]);
        let over = map(&[("Skin", "/tmp/skin.png")]);
        let mut loaded = vec![];
        let v = slot_values(base.iter().chain(over.iter()), |p| {
            loaded.push(p.to_string());
            Handle::default()
        })
        .unwrap();
        assert!(matches!(v["Hair"], SlotValue::Color(_)));
        assert!(matches!(v["Skin"], SlotValue::Texture(_)));
        assert_eq!(loaded, ["tmp/skin.png"]);
    }

    #[test]
    fn colliding_mask_colours_are_found() {
        let ids: Vec<String> = (0..5000).map(|i| format!("p{i}")).collect();
        let (a, b) = mask_collision(ids.iter().map(String::as_str)).expect("a 21-bit colour collides within 5000 ids");
        assert!(a != b && mask_rgb(a) == mask_rgb(b), "{a} {b}");
        assert_eq!(mask_collision(["front", "hidden", "partial", "clear", "man"]), None);
    }

    #[test]
    fn accumulated_scale_is_the_product_up_to_the_root() {
        let mut w = World::new();
        let root = w.spawn(Transform::from_scale(Vec3::new(2.0, 1.0, -1.0))).id();
        let mid = w.spawn((Transform::from_scale(Vec3::splat(0.5)), ChildOf(root))).id();
        let leaf = w.spawn((Transform::from_scale(Vec3::new(1.0, 4.0, 1.0)), ChildOf(mid))).id();
        assert_eq!(accumulated_scale(&w, leaf), Vec3::new(1.0, 2.0, -0.5));
        assert_eq!(accumulated_scale(&w, root), Vec3::new(2.0, 1.0, -1.0));
    }

    #[test]
    fn box_color_needs_a_hash_prefixed_colour() {
        let asset: AssetDef = serde_json::from_value(serde_json::json!({ "id": "B", "name": "b", "sourceUri": "builtin:box" })).unwrap();
        let with = |v: &str| {
            let mut p: Placement = serde_json::from_value(serde_json::json!({ "id": "p", "assetId": "B" })).unwrap();
            p.material_overrides.insert("color".into(), v.into());
            box_color(&asset, &p)
        };
        assert!(matches!(with("#FF0000"), Ok(Some(_))));
        assert!(with("FF0000").is_err(), "a bare hex string is a texture path, not a colour");
        assert!(matches!(box_color(&asset, &serde_json::from_value(serde_json::json!({ "id": "p", "assetId": "B" })).unwrap()), Ok(None)));
    }

    #[test]
    fn invalid_colour_is_an_error_not_ignored() {
        let bad = map(&[("Skin", "#nothex")]);
        assert!(slot_values(bad.iter(), |_| Handle::default()).is_err());
    }

    #[test]
    fn relative_texture_paths_resolve_against_cwd() {
        let cwd = std::env::current_dir().unwrap().to_string_lossy().trim_start_matches('/').to_string();
        assert_eq!(texture_asset_path("a/b.png"), format!("{cwd}/a/b.png"));
        assert_eq!(texture_asset_path("/a/b.png"), "a/b.png");
    }

    #[test]
    fn resolve_bones_renames_mapped_joints_and_keeps_the_rest() {
        let pose =
            BTreeMap::from([("thigh.L".to_string(), [-90.0, 0.0, 0.0]), ("shin.L".to_string(), [90.0, 10.0, 20.0]), ("spine".to_string(), [5.0, 0.0, 0.0])]);
        let map = BTreeMap::from([
            ("thigh.L".to_string(), BoneTarget::Node("mixamorig:LeftUpLeg_055".into())),
            ("shin.L".to_string(), BoneTarget::Mapped { node: "rig:Shin".into(), sign: [-1.0, -1.0, 1.0], axes: [0, 1, 2] }),
        ]);
        let out = resolve_bones(&pose, &map);
        assert_eq!(out.get("mixamorig:LeftUpLeg_055"), Some(&[-90.0, 0.0, 0.0]));
        assert_eq!(out.get("spine"), Some(&[5.0, 0.0, 0.0]));
        assert_eq!(out.get("rig:Shin"), Some(&[-90.0, -10.0, 20.0]));
        let swz = BoneTarget::Mapped { node: "x".into(), sign: [1.0; 3], axes: [1, 2, 0] };
        assert_eq!(swz.apply([10.0, 20.0, 30.0]), [20.0, 30.0, 10.0]);
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn variation_entries_naming_one_node_all_add() {
        let map = BTreeMap::from([("head".to_string(), BoneTarget::Node("Head_06".into()))]);
        let mut pose = BTreeMap::from([("Head_06".to_string(), [10.0, 0.0, 0.0])]);
        let variation =
            BTreeMap::from([("head".to_string(), [1.0, 2.0, 3.0]), ("Head_06".to_string(), [0.5, 0.5, 0.5]), ("spine".to_string(), [4.0, 0.0, 0.0])]);
        add_variation(&mut pose, &variation, &map);
        assert_eq!(pose["Head_06"], [11.5, 2.5, 3.5], "pose, canonical and raw-name offsets all add");
        assert_eq!(pose["spine"], [4.0, 0.0, 0.0]);
    }
}
