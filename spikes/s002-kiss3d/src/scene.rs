//! Build a kiss3d scene from `AppState`, following the same rules as ragatta-runtime/src/studio.rs.
//! Joint names are mapped by walking the glTF document next to kiss3d's node tree (kiss3d keeps no names).

use kiss3d::glamx::EulerRot;
use kiss3d::prelude::*;
use ragatta_core::{AppState, AssetDef, Placement, SceneDoc, Vec3Arr};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

pub struct Built {
    pub scene: SceneNode3d,
    /// Segmentation id -> placement id (ids are 1.. in placement-id order; 0 is background).
    pub ids: Vec<(u32, String)>,
    /// Pose joints that matched no glTF node name (reported, not fatal).
    pub missing_joints: Vec<String>,
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn lin(r: f32, g: f32, b: f32) -> Color {
    Color::new(srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b), 1.0)
}

pub fn hex_color(s: &str) -> Option<Color> {
    let s = s.trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).ok().filter(|_| s.len() == 6)?;
    Some(lin(((v >> 16) & 255) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0))
}

/// Same per-placement colour as the Bevy mask pass: sha256(id) bytes 0,1,2 | 0x40.
pub fn mask_rgb(id: &str) -> [u8; 3] {
    let h = Sha256::digest(id.as_bytes());
    [h[0] | 0x40, h[1] | 0x40, h[2] | 0x40]
}

fn euler_deg(r: Vec3Arr) -> Quat {
    Quat::from_euler(EulerRot::XYZ, r[0].to_radians(), r[1].to_radians(), r[2].to_radians())
}

struct Entry {
    node: SceneNode3d,
    /// Every other kiss3d child of this node's parent (Bevy hides these when `sourceNode` is set).
    siblings: Vec<SceneNode3d>,
}

/// kiss3d builds one node per glTF node; a mesh node's `children()` are
/// `[one node per kept primitive..., glTF children in document order]` (loader/gltf.rs, `add_object` then `add_child`).
fn walk(kids: &[SceneNode3d], hier: Vec<::gltf::Node>, first: usize, slots: &BTreeMap<String, Color>, out: &mut HashMap<String, Vec<Entry>>) {
    for (i, (g, k)) in hier.into_iter().zip(&kids[first..]).enumerate() {
        let own: Vec<SceneNode3d> = k.data().children().to_vec();
        let sub: Vec<::gltf::Node> = g.children().collect();
        let prims = own.len().checked_sub(sub.len()).expect("kiss3d child order assumption violated");
        assert!(prims == 0 || g.mesh().is_some(), "primitive nodes on a node without a mesh");
        if let Some(name) = g.name() {
            let siblings = kids.iter().enumerate().filter(|(j, _)| *j != first + i).map(|(_, n)| n.clone()).collect();
            out.entry(name.to_string()).or_default().push(Entry { node: k.clone(), siblings });
        }
        // Material-slot colour overrides: primitive i <-> own[i], valid only when every primitive was kept.
        if let Some(m) = g.mesh().filter(|m| m.primitives().count() == prims) {
            for (p, kid) in m.primitives().zip(&own) {
                if let Some(c) = p.material().name().and_then(|n| slots.get(n)) {
                    kid.clone().set_color(*c);
                }
            }
        }
        walk(&own, sub, prims, slots, out);
    }
}

fn add_gltf(group: &mut SceneNode3d, a: &AssetDef, p: &Placement, missing: &mut Vec<String>) -> Result<(), String> {
    let path = Path::new(&a.source_uri);
    let model = group.add_gltf(path, Vec3::ONE);
    let doc = ::gltf::Gltf::open(path).map_err(|e| e.to_string())?.document;
    let mut slots: BTreeMap<String, Color> = a.material_slots.iter().filter_map(|(k, v)| Some((k.clone(), hex_color(v)?))).collect();
    slots.extend(p.material_overrides.iter().filter_map(|(k, v)| Some((k.clone(), hex_color(v)?))));
    let roots: Vec<::gltf::Node> = doc.default_scene().or_else(|| doc.scenes().next()).map(|s| s.nodes().collect()).unwrap_or_default();
    let mut names = HashMap::new();
    let kids: Vec<SceneNode3d> = model.root.data().children().to_vec();
    walk(&kids, roots, 0, &slots, &mut names);

    let named = p.pose_or_anim.as_ref().and_then(|id| a.poses.get(id));
    let mut target = model.root.clone();
    if let Some(src) = &a.source_node {
        let e = names.get(src).and_then(|v| v.first()).ok_or_else(|| format!("sourceNode {src:?} not in {}", a.source_uri))?;
        for s in &e.siblings {
            s.clone().set_visible(false);
        }
        target = e.node.clone();
        let y = target.position().y; // keep authored height, centre on the placement
        target.set_position(Vec3::new(0.0, y, 0.0));
    }
    if let Some(np) = named {
        target.set_position(target.position() + Vec3::from(np.root_offset));
        for (joint, r) in &np.bone_overrides {
            // Both rigs in HumanModels.glb share bone names; like Bevy, pose every node with the name.
            match names.get(joint) {
                Some(v) => v.iter().for_each(|e| {
                    e.node.clone().prepend_rotation(euler_deg(*r)); // = Bevy's `t.rotation *= euler`
                }),
                None => missing.push(joint.clone()),
            }
        }
    }
    Ok(())
}

pub fn build(state: &AppState, scene_doc: &SceneDoc, mask: bool, flat: bool, key_gain: f32) -> Result<Built, String> {
    let mut scene = SceneNode3d::empty();
    if !mask {
        for l in scene_doc.lights.values() {
            let color = hex_color(&l.color_hex).unwrap_or(WHITE);
            let light = if l.kind == "point" {
                Light::point(50.0).with_color(color).with_intensity(l.intensity * key_gain).with_casts_shadows(l.cast_shadow)
            } else {
                let dir = (Vec3::from(l.target) - Vec3::from(l.pos)).normalize();
                Light::directional(dir).with_color(color).with_intensity(l.intensity * key_gain).with_casts_shadows(l.cast_shadow)
            };
            scene.add_light(light).set_position(Vec3::from(l.pos));
        }
    }
    let (mut ids, mut missing) = (Vec::new(), Vec::new());
    for p in state.effective_placements().into_iter().filter(|p| p.visible) {
        let t = &p.transform;
        let asset = state.library.get(&p.asset_id);
        let unit = asset.map_or(1.0, |a| a.unit_scale);
        let mut g = scene.add_group();
        g.set_position(Vec3::from(t.pos));
        g.set_rotation(Quat::from_euler(EulerRot::XYZ, t.rot[0], t.rot[1], t.rot[2]));
        g.set_local_scale(t.scale[0] * unit, t.scale[1] * unit, t.scale[2] * unit);
        match asset {
            Some(a) if a.source_uri == "builtin:room" => {
                g.add_cube(14.0, 0.02, 14.0).set_position(Vec3::new(0.0, -0.01, 0.0)).set_color(lin(0.55, 0.5, 0.45));
                g.add_cube(14.0, 4.0, 0.1).set_position(Vec3::new(0.0, 2.0, -4.5)).set_color(lin(0.85, 0.83, 0.78));
            }
            Some(a) if !a.source_uri.starts_with("builtin:") => add_gltf(&mut g, a, &p, &mut missing)?,
            _ => {
                g.add_cube(0.5, 1.2, 0.5).set_position(Vec3::new(0.0, 0.85, 0.0)).set_color(lin(1.0, 0.0, 1.0));
            }
        }
        let id = ids.len() as u32 + 1;
        let [r, gr, b] = mask_rgb(&p.id);
        // Flat mask through the colour pipeline: black albedo + emissive = the (linear) mask colour, no lights.
        let emissive = lin(r as f32 / 255.0, gr as f32 / 255.0, b as f32 / 255.0);
        g.apply_to_objects_mut_recursive(&mut |o| {
            o.set_segmentation_id(id);
            if flat {
                o.set_color(Color::new(0.0, 0.0, 0.0, 1.0));
                o.set_emissive(emissive);
                o.set_metallic(0.0);
                o.set_roughness(1.0);
            }
        });
        ids.push((id, p.id.clone()));
    }
    Ok(Built { scene, ids, missing_joints: missing })
}
