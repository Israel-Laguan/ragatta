//! Offline deterministic Rust proportion rebake compiler (T-093).
//!
//! 1. Reads original body, `RigProfile`, and assembly garments into a consistent skinning frame.
//! 2. Scales rest joint translations by `(height, arms, legs)` without introducing inherited joint scale.
//! 3. Computes `M_j = newRest_j * oldRest_j^-1` and deforms rest `POSITION`, `NORMAL`, `TANGENT`,
//!    and morph target deltas, preserving materials, textures, UVs, and morph target names.
//! 4. Rewrites `IBM_j = newRest_j^-1` and recomputes `POSITION` accessor bounds.
//! 5. Emits deterministic self-contained GLBs, validates IBM residual <= 1e-4, caches by content hash,
//!    and persists generated `AssetDef` entries atomically in `<blob_dir>/generated-library.json`.

use crate::blob::{BlobStore, sha256_hex};
use crate::canonical::{extract_skeleton, generate_rig_profile, load_gltf_with_buffers};
use glam::{Mat3, Mat4, Vec3};
use ragatta_core::assembly::{CharacterAssemblyDef, Component};
use ragatta_core::canonical::{CanonicalBone, RigProfile};
use ragatta_core::{AssetDef, MemoryEstimate};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const REBAKE_VERSION: &str = "rebake-v1";
const IBM_RESIDUAL_MAX: f32 = 1e-4;
const GENERATED_MANIFEST_NAME: &str = "generated-library.json";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Proportions {
    #[serde(default = "one")]
    pub height: f32,
    #[serde(default = "one")]
    pub arms: f32,
    #[serde(default = "one")]
    pub legs: f32,
}

fn one() -> f32 {
    1.0
}

impl Default for Proportions {
    fn default() -> Self {
        Self { height: 1.0, arms: 1.0, legs: 1.0 }
    }
}

impl Proportions {
    pub fn validate(&self) -> Result<(), String> {
        for (name, v) in [("height", self.height), ("arms", self.arms), ("legs", self.legs)] {
            if !v.is_finite() || v <= 0.0 {
                return Err(format!("proportion `{name}` must be finite and > 0, got {v}"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RebakeResult {
    pub asset: AssetDef,
    pub ibm_max_residual: f32,
    pub cache_hit: bool,
}

/// Loads all generated `AssetDef`s from `<blob_dir>/generated-library.json` if present.
pub fn load_generated_library(blob_dir: &Path) -> Vec<AssetDef> {
    let path = blob_dir.join(GENERATED_MANIFEST_NAME);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<AssetDef>>(&text).unwrap_or_default()
}

fn upsert_generated_library(blob_dir: &Path, asset: &AssetDef) -> Result<(), String> {
    std::fs::create_dir_all(blob_dir).map_err(|e| e.to_string())?;
    let path = blob_dir.join(GENERATED_MANIFEST_NAME);
    let mut entries = load_generated_library(blob_dir);
    if let Some(existing) = entries.iter_mut().find(|a| a.id == asset.id) {
        *existing = asset.clone();
    } else {
        entries.push(asset.clone());
    }
    let bytes = serde_json::to_vec_pretty(&entries).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

fn collect_subtree(children_of: &[Vec<usize>], root: usize, out: &mut HashSet<usize>) {
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if out.insert(n) {
            stack.extend(children_of[n].iter().copied());
        }
    }
}

fn compute_rebake_hash(asset: &AssetDef, profile: &RigProfile, proportions: Proportions, assembly: Option<&CharacterAssemblyDef>) -> Result<String, String> {
    let mut hasher = Sha256::new();
    hasher.update(REBAKE_VERSION.as_bytes());
    hasher.update(asset.content_hash.as_bytes());
    if let Ok(src_bytes) = std::fs::read(&asset.source_uri) {
        hasher.update(sha256_hex(&src_bytes).as_bytes());
    }
    hasher.update(serde_json::to_vec(profile).map_err(|e| e.to_string())?);
    hasher.update(proportions.height.to_le_bytes());
    hasher.update(proportions.arms.to_le_bytes());
    hasher.update(proportions.legs.to_le_bytes());
    if let Some(asm) = assembly {
        hasher.update(serde_json::to_vec(asm).map_err(|e| e.to_string())?);
        for part in asm.slots.values().flat_map(|s| s.variants.values()) {
            if let Component::Skin { source_uri, .. } = part
                && let Ok(gb) = std::fs::read(source_uri)
            {
                hasher.update(sha256_hex(&gb).as_bytes());
            }
        }
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Rebakes a profiled character (and its compatible `Component::Skin` assembly garments) to `proportions`.
pub fn rebake_character(
    blobs: &BlobStore,
    blob_dir: &Path,
    asset: &AssetDef,
    proportions: Proportions,
    assembly_override: Option<&CharacterAssemblyDef>,
) -> Result<RebakeResult, String> {
    proportions.validate()?;
    if asset.source_uri.starts_with("builtin:") {
        return Err(format!("asset `{}` is a builtin and cannot be rebaked", asset.id));
    }
    let profile = asset.rig_profile.as_ref().ok_or_else(|| format!("asset `{}` has no rigProfile; generate one first", asset.id))?;
    let assembly = assembly_override.or(asset.assembly.as_ref());
    let cache_hash = compute_rebake_hash(asset, profile, proportions, assembly)?;
    let rebake_id = format!("REBAKE-{}", &cache_hash[..12]);

    // Cache hit check
    let existing = load_generated_library(blob_dir);
    if let Some(cached) = existing.into_iter().find(|a| a.id == rebake_id && Path::new(&a.source_uri).is_file()) {
        return Ok(RebakeResult { asset: cached, ibm_max_residual: 0.0, cache_hit: true });
    }

    let source_path = Path::new(&asset.source_uri);
    let (body_glb, joint_deltas, ibm_max_residual) = rebake_single_glb(source_path, profile, proportions, None)?;
    let (body_hash, body_path) = blobs.put_bytes(&body_glb, "glb").map_err(|e| e.to_string())?;

    let mut rebaked_assembly = assembly.cloned();
    if let Some(asm) = rebaked_assembly.as_mut() {
        for part in asm.slots.values_mut().flat_map(|s| s.variants.values_mut()) {
            if let Component::Skin { source_uri, .. } = part {
                let g_path = Path::new(source_uri.as_str());
                let g_prof = generate_rig_profile(g_path, &asset.bone_map)?;
                let (g_glb, _, g_res) = rebake_single_glb(g_path, &g_prof, proportions, Some(&joint_deltas))?;
                if g_res > IBM_RESIDUAL_MAX {
                    return Err(format!("garment `{}` IBM residual {g_res} exceeds {IBM_RESIDUAL_MAX}", g_path.display()));
                }
                let (_, g_blob_path) = blobs.put_bytes(&g_glb, "glb").map_err(|e| e.to_string())?;
                *source_uri = g_blob_path.display().to_string();
            }
        }
    }

    let new_profile = generate_rig_profile(&body_path, &asset.bone_map)?;
    let inspection = crate::ingest::inspect_gltf(&body_path).map_err(|e| e.to_string())?;
    let body_doc = gltf::Gltf::from_slice(&body_glb).map_err(|e| e.to_string())?;
    let joints: u64 = body_doc.skins().map(|s| s.joints().count() as u64).sum();
    let images: u64 = body_doc
        .images()
        .filter_map(|i| match i.source() {
            gltf::image::Source::View { view, .. } => Some(view.length() as u64),
            _ => None,
        })
        .sum();

    let mut new_asset = asset.clone();
    new_asset.id = rebake_id;
    new_asset.name = format!("{} (h{:.2}_a{:.2}_l{:.2})", asset.name, proportions.height, proportions.arms, proportions.legs);
    new_asset.source_uri = body_path.display().to_string();
    new_asset.content_hash = body_hash;
    new_asset.bounds = inspection.bounds;
    new_asset.nodes = inspection.nodes;
    new_asset.rig_profile = Some(new_profile);
    new_asset.assembly = rebaked_assembly;
    new_asset.memory_estimate = MemoryEstimate {
        geometry_bytes: body_doc.buffers().map(|b| b.length() as u64).sum::<u64>().saturating_sub(images),
        texture_bytes: images,
        skinning_bytes: joints * 64,
    };

    upsert_generated_library(blob_dir, &new_asset)?;
    Ok(RebakeResult { asset: new_asset, ibm_max_residual, cache_hit: false })
}

type RebakeGlbOut = (Vec<u8>, HashMap<String, Mat4>, f32);

fn rebake_single_glb(
    path: &Path,
    profile: &RigProfile,
    proportions: Proportions,
    override_deltas_by_name: Option<&HashMap<String, Mat4>>,
) -> Result<RebakeGlbOut, String> {
    let (doc, buffers) = load_gltf_with_buffers(path)?;
    let skel = extract_skeleton(path)?;
    let count = skel.nodes.len();
    let mut children_of: Vec<Vec<usize>> = vec![Vec::new(); count];
    for n in &skel.nodes {
        if let Some(p) = n.parent {
            children_of[p].push(n.index);
        }
    }

    let mut arm_nodes = HashSet::new();
    let mut leg_nodes = HashSet::new();
    for b in [CanonicalBone::LeftUpperArm, CanonicalBone::RightUpperArm] {
        if let Some(bp) = profile.bones.get(&b) {
            collect_subtree(&children_of, bp.node_index, &mut arm_nodes);
        }
    }
    for b in [CanonicalBone::LeftThigh, CanonicalBone::RightThigh] {
        if let Some(bp) = profile.bones.get(&b) {
            collect_subtree(&children_of, bp.node_index, &mut leg_nodes);
        }
    }

    // Compute old and new node global matrices (only translations scale; never inherited joint scale)
    let mut new_translations: Vec<Vec3> = skel.nodes.iter().map(|n| n.local_translation).collect();
    for (idx, t) in new_translations.iter_mut().enumerate() {
        let factor = if arm_nodes.contains(&idx) {
            proportions.height * proportions.arms
        } else if leg_nodes.contains(&idx) {
            proportions.height * proportions.legs
        } else {
            proportions.height
        };
        *t *= factor;
    }

    let compute_globals = |translations: &[Vec3]| -> Vec<Mat4> {
        let mut globals = vec![Mat4::IDENTITY; count];
        let mut stack: Vec<(usize, Mat4)> = skel.scene_roots.iter().map(|&r| (r, Mat4::IDENTITY)).collect();
        while let Some((idx, pm)) = stack.pop() {
            let n = &skel.nodes[idx];
            let local = Mat4::from_scale_rotation_translation(n.local_scale, n.local_rotation, translations[idx]);
            let g = pm * local;
            globals[idx] = g;
            for &c in &children_of[idx] {
                stack.push((c, g));
            }
        }
        globals
    };

    let old_globals = compute_globals(&skel.nodes.iter().map(|n| n.local_translation).collect::<Vec<_>>());
    let new_globals = compute_globals(&new_translations);

    let mut joint_world_deltas: HashMap<String, Mat4> = HashMap::new();
    for n in &skel.nodes {
        let delta = if let Some(map) = override_deltas_by_name
            && let Some(&d) = map.get(&n.name)
        {
            d
        } else {
            new_globals[n.index] * old_globals[n.index].inverse()
        };
        joint_world_deltas.insert(n.name.clone(), delta);
    }

    // Build self-contained binary buffer: start with a copy of buffer 0 (or concatenated buffers)
    let mut bin_data: Vec<u8> = buffers.first().cloned().unwrap_or_default();
    let mut json_root: serde_json::Value = serde_json::to_value(doc.as_json()).map_err(|e| e.to_string())?;

    // Update node translations in JSON (preserve rotation/scale; if node had `matrix`, replace with TRS)
    if let Some(nodes_arr) = json_root.get_mut("nodes").and_then(|v| v.as_array_mut()) {
        for (idx, node_val) in nodes_arr.iter_mut().enumerate() {
            if idx < count
                && let Some(obj) = node_val.as_object_mut()
            {
                let t = new_translations[idx];
                if obj.contains_key("matrix") {
                    obj.remove("matrix");
                    obj.insert("translation".into(), serde_json::json!([t.x, t.y, t.z]));
                    let r = skel.nodes[idx].local_rotation.to_array();
                    obj.insert("rotation".into(), serde_json::json!([r[0], r[1], r[2], r[3]]));
                    let s = skel.nodes[idx].local_scale.to_array();
                    obj.insert("scale".into(), serde_json::json!([s[0], s[1], s[2]]));
                } else if obj.contains_key("translation") || t != Vec3::ZERO {
                    obj.insert("translation".into(), serde_json::json!([t.x, t.y, t.z]));
                }
            }
        }
    }

    // Deform skinned meshes & rewrite IBMs
    let mut max_ibm_residual = 0.0_f32;
    for node in doc.nodes() {
        let Some(skin) = node.skin() else { continue };
        let Some(mesh) = node.mesh() else { continue };
        let mesh_world = old_globals[node.index()];
        let mesh_world_inv = mesh_world.inverse();

        let skin_joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
        let old_ibms: Vec<Mat4> = skin
            .reader(|b| buffers.get(b.index()).map(Vec::as_slice))
            .read_inverse_bind_matrices()
            .map(|it| it.map(|m| Mat4::from_cols_array_2d(&m)).collect())
            .unwrap_or_else(|| vec![Mat4::IDENTITY; skin_joints.len()]);

        let mut m_joints = Vec::with_capacity(skin_joints.len());
        let mut new_ibms = Vec::with_capacity(skin_joints.len());
        for (&j_idx, &old_ibm) in skin_joints.iter().zip(&old_ibms) {
            let old_rest = old_ibm.inverse();
            let delta_world = joint_world_deltas[&skel.nodes[j_idx].name];
            let delta_local = mesh_world_inv * delta_world * mesh_world;
            let new_rest = delta_local * old_rest;
            let m_j = new_rest * old_ibm;
            let new_ibm = new_rest.inverse();
            let prod = new_rest * new_ibm;
            let res = (prod - Mat4::IDENTITY).to_cols_array().iter().map(|x| x.abs()).fold(0.0_f32, f32::max);
            if res > max_ibm_residual {
                max_ibm_residual = res;
            }
            m_joints.push(m_j);
            new_ibms.push(new_ibm);
        }

        // Write new IBMs into bin_data and point skin.inverseBindMatrices to a new accessor
        let ibm_acc_idx = append_mat4_accessor(&mut json_root, &mut bin_data, &new_ibms);
        if let Some(skins_arr) = json_root.get_mut("skins").and_then(|v| v.as_array_mut())
            && let Some(skin_obj) = skins_arr.get_mut(skin.index()).and_then(|v| v.as_object_mut())
        {
            skin_obj.insert("inverseBindMatrices".into(), serde_json::json!(ibm_acc_idx));
        }

        // Deform each primitive's POSITION, NORMAL, TANGENT, and morph targets
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
            let Some(pos_it) = reader.read_positions() else { continue };
            let positions: Vec<[f32; 3]> = pos_it.collect();
            let joints: Vec<[u16; 4]> = reader.read_joints(0).map(|j| j.into_u16().collect()).unwrap_or_else(|| vec![[0; 4]; positions.len()]);
            let weights: Vec<[f32; 4]> = reader.read_weights(0).map(|w| w.into_f32().collect()).unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 0.0]; positions.len()]);
            let normals: Option<Vec<[f32; 3]>> = reader.read_normals().map(|n| n.collect());
            let tangents: Option<Vec<[f32; 4]>> = reader.read_tangents().map(|t| t.collect());

            let mut new_pos = Vec::with_capacity(positions.len());
            let mut new_norm = normals.as_ref().map(|n| Vec::with_capacity(n.len()));
            let mut new_tang = tangents.as_ref().map(|t| Vec::with_capacity(t.len()));
            let mut min_p = [f32::INFINITY; 3];
            let mut max_p = [f32::NEG_INFINITY; 3];

            for i in 0..positions.len() {
                let mut m_blend = Mat4::ZERO;
                let mut w_sum = 0.0_f32;
                for k in 0..4 {
                    let w = weights[i][k];
                    if w > 0.0
                        && let Some(&mj) = m_joints.get(joints[i][k] as usize)
                    {
                        m_blend += mj * w;
                        w_sum += w;
                    }
                }
                if w_sum <= 1e-6 {
                    m_blend = Mat4::IDENTITY;
                }
                let p = m_blend.transform_point3(Vec3::from(positions[i]));
                for c in 0..3 {
                    min_p[c] = min_p[c].min(p[c]);
                    max_p[c] = max_p[c].max(p[c]);
                }
                new_pos.push(p.to_array());

                let lin = Mat3::from_mat4(m_blend);
                let inv_t = lin.inverse().transpose();
                if let (Some(ns), Some(out_n)) = (&normals, &mut new_norm) {
                    out_n.push((inv_t * Vec3::from(ns[i])).normalize_or_zero().to_array());
                }
                if let (Some(ts), Some(out_t)) = (&tangents, &mut new_tang) {
                    let tv = (lin * Vec3::new(ts[i][0], ts[i][1], ts[i][2])).normalize_or_zero();
                    out_t.push([tv.x, tv.y, tv.z, ts[i][3]]);
                }
            }

            let pos_acc = append_vec3_accessor(&mut json_root, &mut bin_data, &new_pos, Some((min_p, max_p)), Some(34962));
            let norm_acc = new_norm.as_ref().map(|n| append_vec3_accessor(&mut json_root, &mut bin_data, n, None, Some(34962)));
            let tang_acc = new_tang.as_ref().map(|t| append_vec4_accessor(&mut json_root, &mut bin_data, t, Some(34962)));

            if let Some(prim_obj) = json_root.pointer_mut(&format!("/meshes/{}/primitives/{}", mesh.index(), prim.index())).and_then(|v| v.as_object_mut())
                && let Some(attrs) = prim_obj.get_mut("attributes").and_then(|v| v.as_object_mut())
            {
                attrs.insert("POSITION".into(), serde_json::json!(pos_acc));
                if let Some(na) = norm_acc {
                    attrs.insert("NORMAL".into(), serde_json::json!(na));
                }
                if let Some(ta) = tang_acc {
                    attrs.insert("TANGENT".into(), serde_json::json!(ta));
                }
            }

            // Deform morph target deltas by linear 3x3
            for (t_idx, target) in reader.read_morph_targets().enumerate() {
                let (d_pos, d_norm, d_tang) = target;
                if let Some(dp_it) = d_pos {
                    let dp: Vec<[f32; 3]> = dp_it.collect();
                    let mut out_dp = Vec::with_capacity(dp.len());
                    let mut t_min = [f32::INFINITY; 3];
                    let mut t_max = [f32::NEG_INFINITY; 3];
                    for (i, &v) in dp.iter().enumerate() {
                        let m_lin = blend_lin(&m_joints, joints[i], weights[i]);
                        let dv = (m_lin * Vec3::from(v)).to_array();
                        for c in 0..3 {
                            t_min[c] = t_min[c].min(dv[c]);
                            t_max[c] = t_max[c].max(dv[c]);
                        }
                        out_dp.push(dv);
                    }
                    let acc = append_vec3_accessor(&mut json_root, &mut bin_data, &out_dp, Some((t_min, t_max)), None);
                    if let Some(t_obj) =
                        json_root.pointer_mut(&format!("/meshes/{}/primitives/{}/targets/{t_idx}", mesh.index(), prim.index())).and_then(|v| v.as_object_mut())
                    {
                        t_obj.insert("POSITION".into(), serde_json::json!(acc));
                    }
                }
                if let Some(dn_it) = d_norm {
                    let dn: Vec<[f32; 3]> = dn_it.collect();
                    let out_dn: Vec<[f32; 3]> = dn
                        .iter()
                        .enumerate()
                        .map(|(i, &v)| (blend_lin(&m_joints, joints[i], weights[i]).inverse().transpose() * Vec3::from(v)).to_array())
                        .collect();
                    let acc = append_vec3_accessor(&mut json_root, &mut bin_data, &out_dn, None, None);
                    if let Some(t_obj) =
                        json_root.pointer_mut(&format!("/meshes/{}/primitives/{}/targets/{t_idx}", mesh.index(), prim.index())).and_then(|v| v.as_object_mut())
                    {
                        t_obj.insert("NORMAL".into(), serde_json::json!(acc));
                    }
                }
                if let Some(dt_it) = d_tang {
                    let dt: Vec<[f32; 3]> = dt_it.collect();
                    let out_dt: Vec<[f32; 3]> =
                        dt.iter().enumerate().map(|(i, &v)| (blend_lin(&m_joints, joints[i], weights[i]) * Vec3::from(v)).to_array()).collect();
                    let acc = append_vec3_accessor(&mut json_root, &mut bin_data, &out_dt, None, None);
                    if let Some(t_obj) =
                        json_root.pointer_mut(&format!("/meshes/{}/primitives/{}/targets/{t_idx}", mesh.index(), prim.index())).and_then(|v| v.as_object_mut())
                    {
                        t_obj.insert("TANGENT".into(), serde_json::json!(acc));
                    }
                }
            }
        }
    }

    // Embed external image URIs into bin_data so the emitted GLB is 100% self-contained
    let base_dir = path.parent().unwrap_or(Path::new("."));
    let image_count = json_root.get("images").and_then(|v| v.as_array()).map_or(0, Vec::len);
    for img_idx in 0..image_count {
        let uri_opt = json_root.pointer(&format!("/images/{img_idx}/uri")).and_then(|v| v.as_str()).filter(|u| !u.starts_with("data:")).map(str::to_owned);
        if let Some(uri) = uri_opt {
            let decoded = percent_encoding::percent_decode_str(&uri).decode_utf8().map_err(|_| format!("invalid image URI `{uri}`"))?;
            let img_path = base_dir.join(decoded.as_ref());
            let img_bytes = std::fs::read(&img_path).map_err(|e| format!("cannot read image {}: {e}", img_path.display()))?;
            let (off, len) = push_padded_bytes(&mut bin_data, &img_bytes);
            let bv_idx = append_buffer_view(&mut json_root, off, len, None);
            let mime = match img_path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
                Some("png") => "image/png",
                Some("jpg") | Some("jpeg") => "image/jpeg",
                _ => "application/octet-stream",
            };
            if let Some(img_obj) = json_root.pointer_mut(&format!("/images/{img_idx}")).and_then(|v| v.as_object_mut()) {
                img_obj.remove("uri");
                img_obj.insert("bufferView".into(), serde_json::json!(bv_idx));
                img_obj.insert("mimeType".into(), serde_json::json!(mime));
            }
        }
    }

    // Update buffer 0 to be the embedded GLB binary chunk
    if let Some(bufs) = json_root.get_mut("buffers").and_then(|v| v.as_array_mut())
        && let Some(b0) = bufs.first_mut().and_then(|v| v.as_object_mut())
    {
        b0.remove("uri");
        b0.insert("byteLength".into(), serde_json::json!(bin_data.len()));
    }

    let glb_bytes = build_glb(&json_root, &bin_data)?;
    gltf::Gltf::from_slice(&glb_bytes).map_err(|e| format!("rebaked GLB validation failed: {e}"))?;
    if max_ibm_residual > IBM_RESIDUAL_MAX {
        return Err(format!("IBM residual {max_ibm_residual} exceeds {IBM_RESIDUAL_MAX}"));
    }
    Ok((glb_bytes, joint_world_deltas, max_ibm_residual))
}

fn blend_lin(m_joints: &[Mat4], joints: [u16; 4], weights: [f32; 4]) -> Mat3 {
    let mut m = Mat4::ZERO;
    let mut sum = 0.0_f32;
    for k in 0..4 {
        if weights[k] > 0.0
            && let Some(&mj) = m_joints.get(joints[k] as usize)
        {
            m += mj * weights[k];
            sum += weights[k];
        }
    }
    if sum <= 1e-6 { Mat3::IDENTITY } else { Mat3::from_mat4(m) }
}

fn push_padded_bytes(bin: &mut Vec<u8>, bytes: &[u8]) -> (usize, usize) {
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let offset = bin.len();
    bin.extend_from_slice(bytes);
    (offset, bytes.len())
}

fn append_buffer_view(json_root: &mut serde_json::Value, byte_offset: usize, byte_length: usize, target: Option<u32>) -> usize {
    let views = json_root.as_object_mut().unwrap().entry("bufferViews").or_insert_with(|| serde_json::json!([])).as_array_mut().unwrap();
    let idx = views.len();
    let mut obj = serde_json::Map::new();
    obj.insert("buffer".into(), serde_json::json!(0));
    obj.insert("byteOffset".into(), serde_json::json!(byte_offset));
    obj.insert("byteLength".into(), serde_json::json!(byte_length));
    if let Some(t) = target {
        obj.insert("target".into(), serde_json::json!(t));
    }
    views.push(serde_json::Value::Object(obj));
    idx
}

fn append_accessor(json_root: &mut serde_json::Value, view_idx: usize, count: usize, acc_type: &str, bounds: Option<([f32; 3], [f32; 3])>) -> usize {
    let accs = json_root.as_object_mut().unwrap().entry("accessors").or_insert_with(|| serde_json::json!([])).as_array_mut().unwrap();
    let idx = accs.len();
    let mut obj = serde_json::Map::new();
    obj.insert("bufferView".into(), serde_json::json!(view_idx));
    obj.insert("componentType".into(), serde_json::json!(5126)); // FLOAT
    obj.insert("count".into(), serde_json::json!(count));
    obj.insert("type".into(), serde_json::json!(acc_type));
    if let Some((min, max)) = bounds {
        obj.insert("min".into(), serde_json::json!(min));
        obj.insert("max".into(), serde_json::json!(max));
    }
    accs.push(serde_json::Value::Object(obj));
    idx
}

fn append_vec3_accessor(
    json_root: &mut serde_json::Value,
    bin: &mut Vec<u8>,
    data: &[[f32; 3]],
    bounds: Option<([f32; 3], [f32; 3])>,
    target: Option<u32>,
) -> usize {
    let mut raw = Vec::with_capacity(data.len() * 12);
    for v in data {
        for f in v {
            raw.extend_from_slice(&f.to_le_bytes());
        }
    }
    let (off, len) = push_padded_bytes(bin, &raw);
    let view = append_buffer_view(json_root, off, len, target);
    append_accessor(json_root, view, data.len(), "VEC3", bounds)
}

fn append_vec4_accessor(json_root: &mut serde_json::Value, bin: &mut Vec<u8>, data: &[[f32; 4]], target: Option<u32>) -> usize {
    let mut raw = Vec::with_capacity(data.len() * 16);
    for v in data {
        for f in v {
            raw.extend_from_slice(&f.to_le_bytes());
        }
    }
    let (off, len) = push_padded_bytes(bin, &raw);
    let view = append_buffer_view(json_root, off, len, target);
    append_accessor(json_root, view, data.len(), "VEC4", None)
}

fn append_mat4_accessor(json_root: &mut serde_json::Value, bin: &mut Vec<u8>, data: &[Mat4]) -> usize {
    let mut raw = Vec::with_capacity(data.len() * 64);
    for m in data {
        for f in m.to_cols_array() {
            raw.extend_from_slice(&f.to_le_bytes());
        }
    }
    let (off, len) = push_padded_bytes(bin, &raw);
    let view = append_buffer_view(json_root, off, len, None);
    append_accessor(json_root, view, data.len(), "MAT4", None)
}

fn build_glb(json_root: &serde_json::Value, bin_data: &[u8]) -> Result<Vec<u8>, String> {
    let mut json_bytes = serde_json::to_vec(json_root).map_err(|e| e.to_string())?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(0x20);
    }
    let mut bin_padded = bin_data.to_vec();
    while !bin_padded.len().is_multiple_of(4) {
        bin_padded.push(0x00);
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin_padded.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin_padded.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin_padded);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::asset_from_gltf;
    use std::collections::BTreeMap;

    #[test]
    fn rebakes_khronos_rigs_with_valid_ibms_and_cache_hits() {
        let dir = tempfile::tempdir().unwrap();
        let blobs = BlobStore::open(dir.path()).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut asset = asset_from_gltf(&root.join("assets/test/CesiumMan.glb"), &blobs).unwrap();
        asset.rig_profile = Some(generate_rig_profile(Path::new(&asset.source_uri), &BTreeMap::new()).unwrap());

        let props = Proportions { height: 1.2, arms: 0.85, legs: 1.25 };
        let res1 = rebake_character(&blobs, dir.path(), &asset, props, None).unwrap();
        assert!(!res1.cache_hit);
        assert!(res1.ibm_max_residual <= IBM_RESIDUAL_MAX);

        let res2 = rebake_character(&blobs, dir.path(), &asset, props, None).unwrap();
        assert!(res2.cache_hit);
        assert_eq!(res1.asset.id, res2.asset.id);
        assert_eq!(load_generated_library(dir.path()).len(), 1);
    }
}
