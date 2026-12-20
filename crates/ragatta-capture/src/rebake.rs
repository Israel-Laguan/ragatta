//! Offline deterministic Rust proportion rebake compiler (T-093).
//!
//! 1. Reads original body, `RigProfile`, and assembly garments into a consistent skinning frame.
//! 2. Scales rest joint translations by `(height, arms, legs)` without introducing inherited joint scale.
//! 3. Computes `M_j = newRest_j * oldRest_j^-1` and deforms rest `POSITION`, `NORMAL`, `TANGENT`,
//!    and morph target deltas, preserving materials, textures, UVs, and morph target names.
//! 4. Rewrites `IBM_j = newRest_j^-1` and recomputes `POSITION` accessor bounds.
//! 5. Emits deterministic self-contained GLBs, validates IBM residual <= 1e-4, caches by content hash,
//!    and persists generated `AssetDef` entries atomically in `<blob_dir>/generated-library.json`.

use crate::blob::BlobStore;
use crate::canonical::{extract_skeleton, generate_rig_profile, load_gltf_with_buffers};
use glam::{Mat3, Mat4, Vec3};
use ragatta_core::assembly::{CharacterAssemblyDef, Component};
use ragatta_core::canonical::{CanonicalBone, RigProfile};
use ragatta_core::{AssetDef, MemoryEstimate};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const REBAKE_VERSION: &str = "rebake-v2";
const IBM_RESIDUAL_MAX: f32 = 1e-4;
const GENERATED_MANIFEST_NAME: &str = "generated-library.json";
static MANIFEST_TEMP_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub enum RebakeError {
    Invalid(String),
    Storage(String),
}

impl fmt::Display for RebakeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) | Self::Storage(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for RebakeError {}

impl From<String> for RebakeError {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}

pub use ragatta_core::Proportions;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RebakeResult {
    pub asset: AssetDef,
    pub ibm_max_residual: f32,
    pub cache_hit: bool,
}

/// Loads all generated `AssetDef`s from `<blob_dir>/generated-library.json` if present.
pub fn load_generated_library(blob_dir: &Path) -> Result<Vec<AssetDef>, RebakeError> {
    let path = blob_dir.join(GENERATED_MANIFEST_NAME);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(RebakeError::Storage(format!("cannot read generated library {}: {error}", path.display()))),
    };
    ragatta_core::LibraryDoc::parse(text.as_bytes())
        .map(|doc| doc.assets)
        .map_err(|error| RebakeError::Storage(format!("invalid generated library {}: {error}", path.display())))
}

fn upsert_generated_library(blob_dir: &Path, asset: &AssetDef) -> Result<(), RebakeError> {
    std::fs::create_dir_all(blob_dir).map_err(|e| RebakeError::Storage(e.to_string()))?;
    let path = blob_dir.join(GENERATED_MANIFEST_NAME);
    let lock_path = blob_dir.join("generated-library.lock");
    let lock_file = File::options().create(true).truncate(false).read(true).write(true).open(lock_path).map_err(|e| RebakeError::Storage(e.to_string()))?;
    fs2::FileExt::lock_exclusive(&lock_file).map_err(|e| RebakeError::Storage(e.to_string()))?;
    let mut entries = load_generated_library(blob_dir)?;
    if let Some(existing) = entries.iter_mut().find(|a| a.id == asset.id) {
        *existing = asset.clone();
    } else {
        entries.push(asset.clone());
    }
    let bytes = serde_json::to_vec_pretty(&ragatta_core::LibraryDoc { schema_version: 2, assets: entries, characters: vec![] })
        .map_err(|e| RebakeError::Storage(e.to_string()))?;
    let temp_id = MANIFEST_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let tmp = blob_dir.join(format!("generated-library.{}.{}.tmp", std::process::id(), temp_id));
    std::fs::write(&tmp, bytes).map_err(|e| RebakeError::Storage(e.to_string()))?;
    if let Err(error) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(RebakeError::Storage(error.to_string()));
    }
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

fn hash_gltf_dependencies(hasher: &mut Sha256, path: &Path) -> Result<(), RebakeError> {
    let source = std::fs::read(path).map_err(|error| RebakeError::Invalid(format!("cannot read {}: {error}", path.display())))?;
    hasher.update(b"source");
    hasher.update((source.len() as u64).to_le_bytes());
    hasher.update(&source);

    let (doc, buffers) = load_gltf_with_buffers(path).map_err(RebakeError::Invalid)?;
    for (index, buffer) in buffers.iter().enumerate() {
        hasher.update(b"buffer");
        hasher.update((index as u64).to_le_bytes());
        hasher.update((buffer.len() as u64).to_le_bytes());
        hasher.update(buffer);
    }
    let base = path.parent().unwrap_or(Path::new("."));
    for (index, image) in doc.images().enumerate() {
        hasher.update(b"image");
        hasher.update((index as u64).to_le_bytes());
        match image.source() {
            gltf::image::Source::View { view, mime_type } => {
                hasher.update(mime_type.as_bytes());
                hasher.update((view.buffer().index() as u64).to_le_bytes());
                hasher.update((view.offset() as u64).to_le_bytes());
                hasher.update((view.length() as u64).to_le_bytes());
            }
            gltf::image::Source::Uri { uri, mime_type } => {
                if uri.starts_with("data:") {
                    hasher.update(uri.as_bytes());
                } else {
                    let decoded =
                        percent_encoding::percent_decode_str(uri).decode_utf8().map_err(|_| RebakeError::Invalid(format!("invalid image URI `{uri}`")))?;
                    let image_path = base.join(decoded.as_ref());
                    let bytes =
                        std::fs::read(&image_path).map_err(|error| RebakeError::Invalid(format!("cannot read image {}: {error}", image_path.display())))?;
                    hasher.update(mime_type.unwrap_or("").as_bytes());
                    hasher.update((bytes.len() as u64).to_le_bytes());
                    hasher.update(bytes);
                }
            }
        }
    }
    Ok(())
}

fn compute_rebake_hash(
    asset: &AssetDef,
    profile: &RigProfile,
    proportions: Proportions,
    assembly: Option<&CharacterAssemblyDef>,
) -> Result<String, RebakeError> {
    let mut hasher = Sha256::new();
    hasher.update(REBAKE_VERSION.as_bytes());
    hasher.update(serde_json::to_vec(asset).map_err(|e| RebakeError::Invalid(e.to_string()))?);
    hasher.update(serde_json::to_vec(profile).map_err(|e| RebakeError::Invalid(e.to_string()))?);
    hasher.update(proportions.height.to_le_bytes());
    hasher.update(proportions.arms.to_le_bytes());
    hasher.update(proportions.legs.to_le_bytes());
    hash_gltf_dependencies(&mut hasher, Path::new(&asset.source_uri))?;
    if let Some(asm) = assembly {
        hasher.update(serde_json::to_vec(asm).map_err(|e| RebakeError::Invalid(e.to_string()))?);
        for part in asm.slots.values().flat_map(|s| s.variants.values()) {
            if let Component::Skin { source_uri, .. } = part {
                hash_gltf_dependencies(&mut hasher, Path::new(source_uri))?;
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
) -> Result<RebakeResult, RebakeError> {
    compile(blobs, blob_dir, asset, proportions, assembly_override, &[])
}

pub(crate) fn compile(
    blobs: &BlobStore,
    blob_dir: &Path,
    asset: &AssetDef,
    proportions: Proportions,
    assembly_override: Option<&CharacterAssemblyDef>,
    hidden: &[ragatta_core::assembly::VertexGroup],
) -> Result<RebakeResult, RebakeError> {
    proportions.validate()?;
    if asset.source_uri.starts_with("builtin:") {
        return Err(format!("asset `{}` is a builtin and cannot be rebaked", asset.id).into());
    }
    let profile = asset.rig_profile.as_ref().ok_or_else(|| format!("asset `{}` has no rigProfile; generate one first", asset.id))?;
    let assembly = assembly_override.or(asset.assembly.as_ref());
    let input = compute_rebake_hash(asset, profile, proportions, assembly)?;
    let cache_hash = crate::blob::sha256_hex(&serde_json::to_vec(&(input, hidden)).map_err(|e| e.to_string())?);
    let rebake_id = format!("REBAKE-{}", &cache_hash[..12]);

    // Cache hit check
    let existing = load_generated_library(blob_dir)?;
    if let Some(cached) = existing.into_iter().find(|a| {
        a.id == rebake_id
            && valid_blob(&a.source_uri)
            && a.assembly.iter().flat_map(|a| a.slots.values()).flat_map(|s| s.variants.values()).all(|part| match part {
                Component::Skin { source_uri, .. } => valid_blob(source_uri),
                _ => true,
            })
    }) {
        return Ok(RebakeResult { asset: cached, ibm_max_residual: 0.0, cache_hit: true });
    }

    let source_path = Path::new(&asset.source_uri);
    let (body_glb, joint_deltas, ibm_max_residual) = rebake_single_glb(source_path, profile, proportions, None, hidden)?;
    let (body_hash, body_path) = blobs.put_bytes(&body_glb, "glb").map_err(|e| RebakeError::Storage(e.to_string()))?;

    let mut garments = MemoryEstimate::default();
    let mut rebaked_assembly = assembly.cloned();
    if let Some(asm) = rebaked_assembly.as_mut() {
        for part in asm.slots.values_mut().flat_map(|s| s.variants.values_mut()) {
            if let Component::Skin { source_uri, .. } = part {
                let g_path = Path::new(source_uri.as_str());
                let g_prof = generate_rig_profile(g_path, &asset.joint_nodes())?;
                let (g_glb, _, g_res) = rebake_single_glb(g_path, &g_prof, proportions, Some(&joint_deltas), &[])?;
                if g_res > IBM_RESIDUAL_MAX {
                    return Err(format!("garment `{}` IBM residual {g_res} exceeds {IBM_RESIDUAL_MAX}", g_path.display()).into());
                }
                let cost = glb_cost(&g_glb)?;
                garments.geometry_bytes += cost.geometry_bytes;
                garments.texture_bytes += cost.texture_bytes;
                garments.skinning_bytes += cost.skinning_bytes;
                let (_, g_blob_path) = blobs.put_bytes(&g_glb, "glb").map_err(|e| RebakeError::Storage(e.to_string()))?;
                *source_uri = g_blob_path.display().to_string();
            }
        }
    }

    let new_profile = crate::canonical::generate_scoped_profile(&body_path, &asset.joint_nodes(), asset.source_node.as_deref())?;
    let inspection = crate::ingest::inspect_gltf(&body_path).map_err(|e| e.to_string())?;
    let body = glb_cost(&body_glb)?;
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
        geometry_bytes: body.geometry_bytes + garments.geometry_bytes,
        texture_bytes: body.texture_bytes + garments.texture_bytes,
        skinning_bytes: body.skinning_bytes + garments.skinning_bytes,
    };

    upsert_generated_library(blob_dir, &new_asset)?;
    Ok(RebakeResult { asset: new_asset, ibm_max_residual, cache_hit: false })
}

fn valid_blob(uri: &str) -> bool {
    let path = Path::new(uri);
    std::fs::read(path).is_ok_and(|bytes| path.file_stem().and_then(|s| s.to_str()) == Some(crate::blob::sha256_hex(&bytes).as_str()))
}

fn glb_cost(bytes: &[u8]) -> Result<MemoryEstimate, String> {
    let doc = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
    let texture_bytes = doc
        .images()
        .filter_map(|i| match i.source() {
            gltf::image::Source::View { view, .. } => Some(view.length() as u64),
            _ => None,
        })
        .sum();
    let geometry_bytes = doc.buffers().map(|b| b.length() as u64).sum::<u64>().saturating_sub(texture_bytes);
    Ok(MemoryEstimate { geometry_bytes, texture_bytes, skinning_bytes: doc.skins().map(|s| s.joints().count() as u64 * 64).sum() })
}

type RebakeGlbOut = (Vec<u8>, HashMap<String, Mat4>, f32);

fn rebake_single_glb(
    path: &Path,
    profile: &RigProfile,
    proportions: Proportions,
    override_deltas_by_name: Option<&HashMap<String, Mat4>>,
    hidden: &[ragatta_core::assembly::VertexGroup],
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
    let mut translation_factors = vec![proportions.height; count];
    for (idx, t) in new_translations.iter_mut().enumerate() {
        let factor = if arm_nodes.contains(&idx) {
            proportions.height * proportions.arms
        } else if leg_nodes.contains(&idx) {
            proportions.height * proportions.legs
        } else {
            proportions.height
        };
        translation_factors[idx] = factor;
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

    let mut json_root: serde_json::Value = serde_json::to_value(doc.as_json()).map_err(|e| e.to_string())?;
    // Concatenate all source buffers and remap existing views into one GLB buffer.
    let mut bin_data = Vec::new();
    let mut buffer_offsets = Vec::with_capacity(buffers.len());
    for buffer in &buffers {
        while !bin_data.len().is_multiple_of(4) {
            bin_data.push(0);
        }
        buffer_offsets.push(bin_data.len());
        bin_data.extend_from_slice(buffer);
    }
    if let Some(views) = json_root.get_mut("bufferViews").and_then(serde_json::Value::as_array_mut) {
        for view in views {
            let Some(object) = view.as_object_mut() else { continue };
            let buffer_index = object.get("buffer").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
            let Some(&base_offset) = buffer_offsets.get(buffer_index) else {
                return Err(format!("bufferView references missing buffer {buffer_index}"));
            };
            let old_offset = object.get("byteOffset").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
            let Some(new_offset) = base_offset.checked_add(old_offset) else {
                return Err("bufferView byteOffset overflow while merging source buffers".into());
            };
            object.insert("buffer".into(), serde_json::json!(0));
            if new_offset == 0 {
                object.remove("byteOffset");
            } else {
                object.insert("byteOffset".into(), serde_json::json!(new_offset));
            }
        }
    }
    json_root["buffers"] = serde_json::json!([{ "byteLength": bin_data.len() }]);

    // Translation animation outputs replace the rest translation at playback, so scale them with the same per-node factor.
    for animation in doc.animations() {
        for (channel_index, channel) in animation.channels().enumerate() {
            if channel.target().property() != gltf::animation::Property::Translation {
                continue;
            }
            let raw_channel = &doc.as_json().animations[animation.index()].channels[channel_index];
            let node_index = raw_channel.target.node.value();
            let Some(&factor) = translation_factors.get(node_index) else {
                return Err(format!("animation channel targets missing node {node_index}"));
            };
            let reader = channel.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
            let Some(gltf::animation::util::ReadOutputs::Translations(values)) = reader.read_outputs() else {
                return Err(format!("translation channel for node {node_index} has no VEC3 output"));
            };
            let scaled: Vec<[f32; 3]> = values.map(|value| (Vec3::from(value) * factor).to_array()).collect();
            let output_accessor = append_vec3_accessor(&mut json_root, &mut bin_data, &scaled, None, None);
            let sampler_index = channel.sampler().index();
            let sampler = json_root
                .pointer(&format!("/animations/{}/samplers/{sampler_index}", animation.index()))
                .cloned()
                .ok_or_else(|| format!("animation channel references missing sampler {sampler_index}"))?;
            let samplers = json_root
                .pointer_mut(&format!("/animations/{}/samplers", animation.index()))
                .and_then(serde_json::Value::as_array_mut)
                .ok_or_else(|| format!("animation {} has no samplers", animation.index()))?;
            let mut scaled_sampler = sampler;
            scaled_sampler["output"] = serde_json::json!(output_accessor);
            let scaled_sampler_index = samplers.len();
            samplers.push(scaled_sampler);
            json_root
                .pointer_mut(&format!("/animations/{}/channels/{channel_index}/sampler", animation.index()))
                .ok_or_else(|| format!("animation channel {channel_index} has no sampler index"))?
                .clone_from(&serde_json::json!(scaled_sampler_index));
        }
    }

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

    mask_body(&doc, &buffers, &mut json_root, &mut bin_data, hidden)?;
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

fn mask_body(
    doc: &gltf::Gltf,
    buffers: &[Vec<u8>],
    root: &mut serde_json::Value,
    bin: &mut Vec<u8>,
    groups: &[ragatta_core::assembly::VertexGroup],
) -> Result<(), String> {
    let mut masks = std::collections::BTreeMap::<(usize, usize), HashSet<u32>>::new();
    for g in groups {
        masks.entry((g.mesh, g.primitive)).or_default().extend(&g.vertices);
    }
    for ((mesh, primitive), hidden) in masks {
        let prim = doc.meshes().nth(mesh).and_then(|m| m.primitives().nth(primitive)).ok_or_else(|| format!("unknown body primitive {mesh}/{primitive}"))?;
        if prim.mode() != gltf::mesh::Mode::Triangles {
            return Err("body masks require triangle primitives".into());
        }
        let reader = prim.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
        let count = reader.read_positions().ok_or("body primitive has no positions")?.len() as u32;
        if hidden.iter().any(|&i| i >= count) {
            return Err("body region vertex out of range".into());
        }
        let indices: Vec<u32> = reader.read_indices().map(|i| i.into_u32().collect()).unwrap_or_else(|| (0..count).collect());
        let mut visible: Vec<u32> =
            indices.as_chunks::<3>().0.iter().filter(|triangle| !triangle.iter().all(|i| hidden.contains(i))).flatten().copied().collect();
        // glTF requires nonempty accessors. A degenerate triangle produces no fragments.
        if visible.is_empty() {
            visible.extend([0, 0, 0]);
        }
        let bytes: Vec<_> = visible.iter().flat_map(|i| i.to_le_bytes()).collect();
        let (offset, len) = push_padded_bytes(bin, &bytes);
        let view = append_buffer_view(root, offset, len, Some(34963));
        let acc = append_accessor(root, view, visible.len(), "SCALAR", None);
        root["accessors"][acc]["componentType"] = serde_json::json!(5125);
        root["meshes"][mesh]["primitives"][primitive]["indices"] = serde_json::json!(acc);
    }
    Ok(())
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
        assert_eq!(load_generated_library(dir.path()).unwrap().len(), 1);

        let source = gltf::Gltf::open(&asset.source_uri).unwrap();
        let prim = source.meshes().next().unwrap().primitives().next().unwrap();
        let indices = prim.reader(|_| source.blob.as_deref()).read_indices().unwrap().into_u32();
        let count = indices.len();
        let group = ragatta_core::assembly::VertexGroup { mesh: 0, primitive: 0, vertices: indices.take(3).collect() };
        let masked = compile(&blobs, dir.path(), &asset, props, None, &[group]).unwrap();
        assert_ne!(masked.asset.id, res1.asset.id);
        let glb = gltf::Gltf::open(masked.asset.source_uri).unwrap();
        assert!(glb.meshes().next().unwrap().primitives().next().unwrap().indices().unwrap().count() < count);
    }
}
