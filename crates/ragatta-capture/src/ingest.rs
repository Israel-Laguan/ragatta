//! glTF import: reads a `.glb`/`.gltf` and builds its library `AssetDef` (clips, material slots, memory estimate).
//! Shared by the API's `import_asset` and the desktop app's Asset Studio, so both produce identical entries.

use crate::blob::BlobStore;
use ragatta_core::{AssetDef, AssetNode, Bounds3, InstancingMode, MemoryEstimate};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    /// The caller's input: wrong extension, unreadable path, not glTF.
    #[error("{0}")]
    Invalid(String),
    /// Writing the content-addressed copy failed.
    #[error("{0}")]
    Io(String),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfInspection {
    pub nodes: Vec<AssetNode>,
    pub bounds: Option<Bounds3>,
    pub clips: Vec<String>,
    pub clip_durations_sec: BTreeMap<String, f32>,
    pub morph_targets: Vec<String>,
    pub forward_axis: Option<[f32; 3]>,
}

fn parse_gltf(bytes: &[u8]) -> Result<gltf::Gltf, String> {
    parse_gltf_with(bytes, |bytes| match gltf::Gltf::from_slice(bytes) {
        Ok(doc) => Ok(doc),
        Err(gltf::Error::Validation(errors)) => {
            // Allow only missing POSITION bounds so inspection can report them as unknown; retain all other validation.
            let unvalidated = gltf::Gltf::from_slice_without_validation(bytes)?;
            let has_missing_position_bounds = unvalidated
                .meshes()
                .flat_map(|mesh| mesh.primitives())
                .filter_map(|primitive| primitive.get(&gltf::Semantic::Positions))
                .any(|accessor| accessor.min().is_none() || accessor.max().is_none());
            if has_missing_position_bounds
                && errors.iter().all(|(path, error)| {
                    *error == gltf::json::validation::Error::Missing
                        && (path.0.ends_with(".attributes[\"POSITION\"].min") || path.0.ends_with(".attributes[\"POSITION\"].max"))
                })
            {
                Ok(unvalidated)
            } else {
                Err(gltf::Error::Validation(errors))
            }
        }
        Err(error) => Err(error),
    })
}

fn parse_gltf_strict(bytes: &[u8]) -> Result<gltf::Gltf, String> {
    parse_gltf_with(bytes, gltf::Gltf::from_slice)
}

fn parse_gltf_with(bytes: &[u8], parse: impl FnOnce(&[u8]) -> Result<gltf::Gltf, gltf::Error>) -> Result<gltf::Gltf, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parse(bytes)))
        .map_err(|_| "glTF parser panicked while validating the document".to_owned())?
        .map_err(|error| error.to_string())
}

/// An `AssetDef` for the file at `path` with default id (`ASSET-<hash12>`), name (file stem), kind and unit scale;
/// callers override those. A `.glb` is copied into `blobs` (self-contained); a `.gltf` keeps its canonical path,
/// because its external buffers and images resolve relative to it.
pub fn asset_from_gltf(path: &Path, blobs: &BlobStore) -> Result<AssetDef, IngestError> {
    asset_from_gltf_selecting(path, blobs, None)
}

/// As `asset_from_gltf`, validating an optional named source node before copying the source into the blob store.
pub fn asset_from_gltf_selecting(path: &Path, blobs: &BlobStore, source_node: Option<&str>) -> Result<AssetDef, IngestError> {
    prepare_import(path, blobs, source_node)?.commit(blobs)
}

/// Parsed import. A desktop preflight can inspect the definition without publishing a blob.
pub struct PreparedImport {
    pub asset: AssetDef,
    glb: Option<Vec<u8>>,
}

impl PreparedImport {
    pub fn commit(mut self, blobs: &BlobStore) -> Result<AssetDef, IngestError> {
        if let Some(bytes) = self.glb {
            let (_, path) = blobs.put_bytes(&bytes, "glb").map_err(|e| IngestError::Io(e.to_string()))?;
            self.asset.source_uri = path.display().to_string();
        }
        Ok(self.asset)
    }
}

pub fn prepare_import(path: &Path, blobs: &BlobStore, source_node: Option<&str>) -> Result<PreparedImport, IngestError> {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if ext != "glb" && ext != "gltf" {
        return Err(IngestError::Invalid("only .glb / .gltf files can be imported".into()));
    }
    let bytes = std::fs::read(path).map_err(|e| IngestError::Invalid(format!("cannot read {}: {e}", path.display())))?;
    let doc = parse_gltf_strict(&bytes).map_err(|e| IngestError::Invalid(format!("not a valid glTF: {e}")))?;
    let clips = animation_names(&doc)?; // before anything is written: a rejected model leaves no blob behind
    let inspection = inspect_document(&doc, &clips);
    if let Some(name) = source_node
        && !inspection.nodes.iter().any(|node| node.name == name && node.selectable)
    {
        return Err(IngestError::Invalid(format!("source_node `{name}` is not a unique named node in the glTF")));
    }
    let (hash, source_uri) = if ext == "glb" {
        let hash = crate::blob::sha256_hex(&bytes);
        let p = blobs.path_for(&hash, "glb");
        (hash, p.display().to_string())
    } else {
        let abs = path.canonicalize().map_err(|e| IngestError::Invalid(e.to_string()))?;
        (gltf_identity(&abs, &bytes, &doc)?, abs.display().to_string())
    };
    let hex = |c: [f32; 4]| format!("#{:02X}{:02X}{:02X}", (c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
    let joints: u64 = doc.skins().map(|s| s.joints().count() as u64).sum();
    let images: u64 = doc
        .images()
        .filter_map(|i| match i.source() {
            gltf::image::Source::View { view, .. } => Some(view.length() as u64),
            _ => None,
        })
        .sum();
    let asset = AssetDef {
        id: format!("ASSET-{}", &hash[..12]),
        kind: Default::default(),
        name: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        source_uri,
        source_node: None,
        comment: None,
        pivot: Default::default(),
        unit_scale: 1.0,
        content_hash: hash,
        instancing_mode: if joints > 0 { InstancingMode::CloneSkinned } else { InstancingMode::InstancedStatic },
        memory_estimate: MemoryEstimate {
            geometry_bytes: doc.buffers().map(|b| b.length() as u64).sum::<u64>().saturating_sub(images),
            texture_bytes: images,
            skinning_bytes: joints * 64,
        },
        bounds: inspection.bounds,
        nodes: inspection.nodes,
        clip_durations_sec: inspection.clip_durations_sec,
        forward_axis: inspection.forward_axis,
        material_slots: doc.materials().filter_map(|m| Some((m.name()?.to_string(), hex(m.pbr_metallic_roughness().base_color_factor())))).collect(),
        poses: BTreeMap::new(),
        legacy_map: BTreeMap::new(),
        reset_to_bind_pose: false,
        clips,
        morph_targets: inspection.morph_targets,
        bone_tags: vec![],
        attribution: None,
        assembly: None,
        rig_profile: None,
        tags: doc.scenes().flat_map(|s| s.nodes().filter_map(|n| n.name().map(str::to_owned)).collect::<Vec<_>>()).collect(),
    };
    Ok(PreparedImport { asset, glb: (ext == "glb").then_some(bytes) })
}

/// Reads rendered scene-0 geometry bounds and hierarchy metadata using glTF accessor bounds; absent accessor bounds stay unknown.
pub fn inspect_gltf(path: &Path) -> Result<GltfInspection, IngestError> {
    let bytes = std::fs::read(path).map_err(|e| IngestError::Invalid(format!("cannot read {}: {e}", path.display())))?;
    let doc = parse_gltf(&bytes).map_err(|e| IngestError::Invalid(format!("not a valid glTF: {e}")))?;
    let clips = animation_names(&doc)?;
    Ok(inspect_document(&doc, &clips))
}

/// External files referenced by a glTF. Rejects URI paths that could escape the model directory.
pub fn gltf_dependency_paths(path: &Path) -> Result<Vec<std::path::PathBuf>, IngestError> {
    let bytes = std::fs::read(path).map_err(|e| IngestError::Invalid(format!("cannot read {}: {e}", path.display())))?;
    let doc = parse_gltf(&bytes).map_err(|e| IngestError::Invalid(format!("not a valid glTF: {e}")))?;
    let base = path.parent().unwrap_or(Path::new("."));
    let uris = doc
        .buffers()
        .filter_map(|b| match b.source() {
            gltf::buffer::Source::Uri(uri) => Some(uri),
            gltf::buffer::Source::Bin => None,
        })
        .chain(doc.images().filter_map(|i| match i.source() {
            gltf::image::Source::Uri { uri, .. } => Some(uri),
            gltf::image::Source::View { .. } => None,
        }));
    let mut paths = Vec::new();
    for uri in uris.filter(|uri| !uri.starts_with("data:")) {
        let decoded = percent_encoding::percent_decode_str(uri)
            .decode_utf8()
            .map_err(|_| IngestError::Invalid(format!("glTF dependency URI is not valid UTF-8: `{uri}`")))?;
        let relative = Path::new(decoded.as_ref());
        if relative.as_os_str().as_encoded_bytes().contains(&0)
            || relative.is_absolute()
            || relative.components().any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir))
        {
            return Err(IngestError::Invalid(format!("glTF dependency URI escapes its model directory: `{uri}`")));
        }
        paths.push(base.join(relative));
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}

fn inspect_document(doc: &gltf::Gltf, clip_names: &[String]) -> GltfInspection {
    let count = doc.nodes().count();
    let mut names = vec![None; count];
    let mut parents = vec![None; count];
    let mut meshes = vec![BTreeMap::<String, ()>::new(); count];
    let mut armatures = vec![BTreeMap::<String, ()>::new(); count];
    let mut scene_bounds = vec![None; count];
    let mut node_bounds = vec![None; count];
    let mut bounds_complete = vec![true; count];
    let mut parent_transforms = vec![identity4(); count];
    let mut local_translations = vec![[0.0; 3]; count];
    let mut in_scene = vec![false; count];
    let mut name_counts = BTreeMap::<String, usize>::new();

    for node in doc.nodes() {
        let index = node.index();
        names[index] = node.name().map(str::to_owned);
        if let Some(mesh) = node.mesh() {
            let name = mesh.name().map(str::to_owned).unwrap_or_else(|| format!("mesh{}", mesh.index()));
            meshes[index].insert(name, ());
        }
        if let Some(skin) = node.skin() {
            let name = skin
                .skeleton()
                .and_then(|n| n.name().map(str::to_owned))
                .unwrap_or_else(|| skin.joints().next().and_then(|n| n.name().map(str::to_owned)).unwrap_or_else(|| format!("skin{}", skin.index())));
            armatures[index].insert(name, ());
        }
    }

    let mut global_bounds = None;
    let mut global_bounds_complete = true;
    let mut scene_mesh_indices = Vec::new();
    let mut seen_meshes = std::collections::HashSet::new();
    if let Some(scene) = doc.scenes().next() {
        let mut order = Vec::new();
        let mut stack: Vec<_> = scene.nodes().map(|n| (n, identity4(), None)).collect();
        let mut visited = vec![false; count];
        while let Some((node, parent_transform, parent)) = stack.pop() {
            let index = node.index();
            if visited[index] {
                continue;
            }
            visited[index] = true;
            in_scene[index] = true;
            if parents[index].is_none() {
                parents[index] = parent;
            }
            if let Some(name) = node.name() {
                *name_counts.entry(name.to_owned()).or_default() += 1;
            }
            parent_transforms[index] = parent_transform;
            local_translations[index] = node.transform().decomposed().0;
            let transform = mul4(parent_transform, node.transform().matrix());
            order.push(index);
            if let Some(mesh) = node.mesh() {
                if seen_meshes.insert(mesh.index()) {
                    scene_mesh_indices.push(mesh.index());
                }
                for primitive in mesh.primitives() {
                    if let Some(position) = primitive.get(&gltf::Semantic::Positions) {
                        match (position.min(), position.max()) {
                            (Some(min), Some(max)) => {
                                if let Some(bound) = transform_bounds(&transform, &min, &max) {
                                    scene_bounds[index] = union(scene_bounds[index].take(), Some(bound.clone()));
                                    global_bounds = union(global_bounds, Some(bound));
                                } else {
                                    bounds_complete[index] = false;
                                    global_bounds_complete = false;
                                }
                            }
                            _ => {
                                bounds_complete[index] = false;
                                global_bounds_complete = false;
                            }
                        }
                    }
                }
            }
            let children: Vec<_> = node.children().collect();
            for child in children.into_iter().rev() {
                stack.push((child, transform, Some(index)));
            }
        }

        for &index in order.iter().rev() {
            let bound = scene_bounds[index].clone();
            let mesh_names = meshes[index].clone();
            let armature_names = armatures[index].clone();
            if !bounds_complete[index] {
                global_bounds_complete = false;
            }
            node_bounds[index] = if bounds_complete[index] { bound.clone() } else { None };
            if let Some(parent) = parents[index] {
                scene_bounds[parent] = union(scene_bounds[parent].take(), bound);
                bounds_complete[parent] &= bounds_complete[index];
                meshes[parent].extend(mesh_names);
                armatures[parent].extend(armature_names);
            }
        }
    }

    let nodes = (0..count)
        .map(|index| {
            let name = names[index].clone().unwrap_or_else(|| format!("node{index}"));
            AssetNode {
                selectable: in_scene[index] && names[index].as_ref().is_some_and(|n| name_counts.get(n) == Some(&1)),
                name,
                index,
                parent_index: parents[index],
                mesh_names: meshes[index].keys().cloned().collect(),
                armature_names: armatures[index].keys().cloned().collect(),
                bounds: node_bounds[index].clone(),
                grounding_bounds: node_bounds[index].as_ref().map(|bounds| {
                    let translation = local_translations[index];
                    let local_offset = [-translation[0], 0.0, -translation[2]];
                    let offset = std::array::from_fn(|row| (0..3).map(|column| parent_transforms[index][column][row] * local_offset[column]).sum());
                    translate_bounds(bounds, offset)
                }),
            }
        })
        .collect();
    let clips = doc.animations().map(|animation| {
        let name = animation.name().map_or_else(|| format!("clip{}", animation.index()), str::to_owned);
        let duration = animation
            .samplers()
            .filter_map(|sampler| sampler.input().max().and_then(|v| v.get(0)?.as_f64()))
            .filter(|t| t.is_finite() && *t >= 0.0)
            .reduce(f64::max)
            .map(|seconds| seconds as f32)
            .filter(|seconds| seconds.is_finite());
        (name, duration)
    });
    let mut clip_durations_sec = BTreeMap::new();
    for (name, duration) in clips {
        if let Some(duration) = duration {
            clip_durations_sec.insert(name, duration);
        }
    }
    let morph_targets = extract_morph_targets(doc, &scene_mesh_indices);
    GltfInspection {
        nodes,
        bounds: if global_bounds_complete { global_bounds } else { None },
        clips: clip_names.to_vec(),
        clip_durations_sec,
        morph_targets,
        forward_axis: None,
    }
}

/// Morph target names across the rendered scene's meshes (or all meshes when no scene exists), in glTF mesh index order.
/// Uses `mesh.extras.targetNames` per glTF 2.0 convention, falling back to `target<index>` for unnamed targets.
fn extract_morph_targets(doc: &gltf::Gltf, scene_meshes: &[usize]) -> Vec<String> {
    let all_meshes: Vec<_> = doc.meshes().collect();
    let mut indices: Vec<usize> = if doc.scenes().next().is_some() { scene_meshes.to_vec() } else { (0..all_meshes.len()).collect() };
    indices.sort_unstable();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for mesh_idx in indices {
        let Some(mesh) = all_meshes.get(mesh_idx) else { continue };
        let count = mesh.primitives().map(|p| p.morph_targets().len()).max().unwrap_or(0);
        if count == 0 {
            continue;
        }
        let names: Vec<String> = mesh
            .extras()
            .as_ref()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw.get()).ok())
            .and_then(|v| v.get("targetNames")?.as_array().cloned())
            .map(|arr| arr.into_iter().map(|v| v.as_str().unwrap_or("").to_string()).collect())
            .unwrap_or_default();
        for i in 0..count {
            let name = names.get(i).filter(|n| !n.trim().is_empty()).cloned().unwrap_or_else(|| format!("target{i}"));
            if seen.insert(name.clone()) {
                out.push(name);
            }
        }
    }
    out
}

type Mat4 = [[f32; 4]; 4];

fn identity4() -> Mat4 {
    [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
}

fn mul4(a: Mat4, b: Mat4) -> Mat4 {
    std::array::from_fn(|column| std::array::from_fn(|row| (0..4).map(|k| a[k][row] * b[column][k]).sum()))
}

fn transform_bounds(matrix: &Mat4, min: &serde_json::Value, max: &serde_json::Value) -> Option<Bounds3> {
    let min: [f64; 3] = std::array::from_fn(|i| min.get(i).and_then(serde_json::Value::as_f64).unwrap_or(f64::NAN));
    let max: [f64; 3] = std::array::from_fn(|i| max.get(i).and_then(serde_json::Value::as_f64).unwrap_or(f64::NAN));
    if !min.iter().chain(&max).all(|v| v.is_finite()) {
        return None;
    }
    let mut bounds: Option<Bounds3> = None;
    for x in [min[0], max[0]] {
        for y in [min[1], max[1]] {
            for z in [min[2], max[2]] {
                let point = [x as f32, y as f32, z as f32, 1.0];
                let transformed: [f32; 3] = std::array::from_fn(|row| (0..4).map(|column| matrix[column][row] * point[column]).sum());
                if !transformed.iter().all(|v| v.is_finite()) {
                    return None;
                }
                let point_bounds = Bounds3 { min: transformed, max: transformed };
                bounds = union(bounds, Some(point_bounds));
            }
        }
    }
    bounds
}

fn union(left: Option<Bounds3>, right: Option<Bounds3>) -> Option<Bounds3> {
    match (left, right) {
        (Some(a), Some(b)) => Some(merge_bounds(a, b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn merge_bounds(a: Bounds3, b: Bounds3) -> Bounds3 {
    Bounds3 { min: std::array::from_fn(|i| a.min[i].min(b.min[i])), max: std::array::from_fn(|i| a.max[i].max(b.max[i])) }
}

fn translate_bounds(bounds: &Bounds3, offset: [f32; 3]) -> Bounds3 {
    Bounds3 { min: std::array::from_fn(|i| bounds.min[i] + offset[i]), max: std::array::from_fn(|i| bounds.max[i] + offset[i]) }
}

/// Animation names in glTF index order; an unnamed animation is `clip<index>`.
/// Two animations with one name are an error: a clip id could only ever reach the first.
fn animation_names(doc: &gltf::Gltf) -> Result<Vec<String>, IngestError> {
    let names: Vec<String> = doc.animations().map(|a| a.name().map_or_else(|| format!("clip{}", a.index()), str::to_owned)).collect();
    let mut seen = std::collections::HashSet::new();
    match names.iter().find(|n| !seen.insert(n.as_str())) {
        Some(dup) => Err(IngestError::Invalid(format!("two glTF animations are named `{dup}`; rename one in the model"))),
        None => Ok(names),
    }
}

/// The animation names of the `.glb`/`.gltf` at `path`, in glTF index order: a clip id in `AssetDef.clips` is looked up here
/// (B-014), so the library's list may be partial or reordered. shortcut: reads the whole file, so call it once per file.
pub fn read_animation_names(path: &Path) -> Result<Vec<String>, IngestError> {
    let bytes = std::fs::read(path).map_err(|e| IngestError::Invalid(format!("cannot read {}: {e}", path.display())))?;
    let doc = parse_gltf(&bytes).map_err(|e| IngestError::Invalid(format!("not a valid glTF: {e}")))?;
    animation_names(&doc)
}

/// Content hash of a `.gltf` and every external buffer and image it references, so two manifests that differ only in
/// their side files get different ids. `data:` URIs are inside the manifest already.
fn gltf_identity(gltf_path: &Path, manifest: &[u8], doc: &gltf::Gltf) -> Result<String, IngestError> {
    let dir = gltf_path.parent().unwrap_or(Path::new("."));
    let buffers = doc.buffers().filter_map(|b| match b.source() {
        gltf::buffer::Source::Uri(u) => Some(u),
        gltf::buffer::Source::Bin => None,
    });
    let images = doc.images().filter_map(|i| match i.source() {
        gltf::image::Source::Uri { uri, .. } => Some(uri),
        gltf::image::Source::View { .. } => None,
    });
    let mut h = Sha256::new();
    h.update(manifest);
    for uri in buffers.chain(images).filter(|u| !u.starts_with("data:")) {
        // glTF URIs are percent-encoded (`my%20model.bin`); streamed, so a large .bin is never held in memory.
        let file = dir.join(percent_encoding::percent_decode_str(uri).decode_utf8_lossy().as_ref());
        let unreadable = |e: std::io::Error| IngestError::Invalid(format!("cannot read {}: {e}", file.display()));
        let mut f = std::fs::File::open(&file).map_err(unreadable)?;
        h.update(f.metadata().map_err(unreadable)?.len().to_le_bytes());
        let mut chunk = [0u8; 64 * 1024];
        loop {
            // Retry a signal-interrupted read, as std::fs::read does.
            let n = match std::io::Read::read(&mut f, &mut chunk) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(unreadable(e)),
            };
            h.update(&chunk[..n]);
        }
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/test/CesiumMan.glb");

    #[test]
    fn a_glb_becomes_a_content_addressed_skinned_asset_with_its_clips() {
        let d = tempfile::tempdir().unwrap();
        let blobs = BlobStore::open(d.path()).unwrap();
        let a = asset_from_gltf(Path::new(FIXTURE), &blobs).unwrap();
        assert_eq!((a.name.as_str(), a.instancing_mode, a.clips.len()), ("CesiumMan", InstancingMode::CloneSkinned, 1));
        assert!(a.id.starts_with("ASSET-") && Path::new(&a.source_uri).starts_with(d.path()), "{a:?}");
        assert!(a.clip_durations_sec.get("clip0").is_some_and(|duration| *duration > 0.0), "{:?}", a.clip_durations_sec);
        assert!(a.bounds.is_some() && !a.nodes.is_empty());
        assert!(matches!(asset_from_gltf(Path::new("x.obj"), &blobs), Err(IngestError::Invalid(_))));
    }

    #[test]
    fn animation_names_come_from_the_file() {
        assert_eq!(read_animation_names(Path::new(FIXTURE)).unwrap(), ["clip0"], "an unnamed animation is clip<index>");
        assert!(read_animation_names(Path::new("/no/such.glb")).is_err());
    }

    #[test]
    fn duplicate_animation_names_are_rejected() {
        let d = tempfile::tempdir().unwrap();
        let anim = r#"{"name":"walk","samplers":[],"channels":[]}"#;
        std::fs::write(d.path().join("m.gltf"), format!(r#"{{"asset":{{"version":"2.0"}},"animations":[{anim},{anim}]}}"#)).unwrap();
        let e = read_animation_names(&d.path().join("m.gltf")).unwrap_err().to_string();
        assert!(e.contains("two glTF animations are named `walk`"), "{e}");
    }

    #[test]
    fn inspection_includes_empty_parent_bounds_meshes_and_armatures() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("hierarchy.gltf");
        std::fs::write(
            &path,
            r#"{
              "asset":{"version":"2.0"},
              "scene":0,
              "scenes":[{"nodes":[0]}],
              "buffers":[{"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAA","byteLength":12}],
              "bufferViews":[{"buffer":0,"byteLength":12}],
              "accessors":[{"bufferView":0,"componentType":5126,"count":1,"type":"VEC3","min":[-1,0,-1],"max":[1,2,1]}],
              "meshes":[{"name":"body","primitives":[{"attributes":{"POSITION":0}}]}],
              "nodes":[
                {"name":"Avatar","translation":[0,2,0],"children":[1,2]},
                {"name":"MeshNode","translation":[0,1,0],"rotation":[0,0,0.70710677,0.70710677],"scale":[2,3,4],"mesh":0,"skin":0},
                {"name":"Armature"}
              ],
              "skins":[{"joints":[2],"skeleton":2}]
            }"#,
        )
        .unwrap();
        let inspected = inspect_gltf(&path).unwrap();
        let root = inspected.nodes.iter().find(|n| n.name == "Avatar").unwrap();
        assert!(root.selectable);
        assert_eq!(root.mesh_names, ["body"]);
        assert_eq!(root.armature_names, ["Armature"]);
        let bounds = root.bounds.as_ref().unwrap();
        for (actual, expected) in bounds.min.iter().zip([-6.0, 1.0, -4.0]).chain(bounds.max.iter().zip([0.0, 5.0, 4.0])) {
            assert!((actual - expected).abs() < 1e-5, "{bounds:?}");
        }
        assert!(inspected.forward_axis.is_none(), "glTF does not standardize an asset forward axis");
    }

    #[test]
    fn inspection_matches_scene_zero_and_recenters_selected_node_grounding_bounds() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("two-scenes.gltf");
        std::fs::write(
            &path,
            r#"{
              "asset":{"version":"2.0"},"scene":0,
              "scenes":[{"nodes":[0]},{"nodes":[1]}],
              "buffers":[{"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","byteLength":36}],
              "bufferViews":[{"buffer":0,"byteLength":12},{"buffer":0,"byteOffset":12,"byteLength":12}],
              "accessors":[
                {"bufferView":0,"componentType":5126,"count":1,"type":"VEC3","min":[-1,0,-1],"max":[1,2,1]},
                {"bufferView":1,"componentType":5126,"count":1,"type":"VEC3","min":[-1,-10,-1],"max":[1,-8,1]}
              ],
              "meshes":[
                {"primitives":[{"attributes":{"POSITION":0}}]},
                {"primitives":[{"attributes":{"POSITION":1}}]}
              ],
              "nodes":[
                {"name":"Visible","translation":[10,0,0],"mesh":0},
                {"name":"OtherScene","mesh":1}
              ]
            }"#,
        )
        .unwrap();
        let inspected = inspect_gltf(&path).unwrap();
        let visible = inspected.nodes.iter().find(|node| node.name == "Visible").unwrap();
        let other = inspected.nodes.iter().find(|node| node.name == "OtherScene").unwrap();
        assert!(visible.selectable);
        assert!(!other.selectable, "a node outside rendered scene 0 is not a valid source node");
        assert_eq!(inspected.bounds.as_ref().unwrap().min[1], 0.0);
        assert_eq!(inspected.bounds.as_ref().unwrap().max[1], 2.0);
        assert_eq!(visible.bounds.as_ref().unwrap().min[0], 9.0);
        assert_eq!(visible.grounding_bounds.as_ref().unwrap().min[0], -1.0);
        assert_eq!(visible.grounding_bounds.as_ref().unwrap().max[0], 1.0);

        let blobs = BlobStore::open(d.path().join("blobs")).unwrap();
        assert!(asset_from_gltf_selecting(&path, &blobs, Some("OtherScene")).is_err());
    }

    #[test]
    fn missing_position_accessor_bounds_make_node_and_scene_bounds_unknown() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("unknown-bounds.gltf");
        std::fs::write(
            &path,
            r#"{
              "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
              "buffers":[{"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAA","byteLength":12}],
              "bufferViews":[{"buffer":0,"byteLength":12}],
              "accessors":[{"bufferView":0,"componentType":5126,"count":1,"type":"VEC3"}],
              "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
              "nodes":[{"name":"Mesh","mesh":0}]
            }"#,
        )
        .unwrap();
        let inspected = inspect_gltf(&path).unwrap();
        assert!(inspected.bounds.is_none());
        assert!(inspected.nodes[0].bounds.is_none());
        let blobs = BlobStore::open(d.path().join("blobs")).unwrap();
        let error = asset_from_gltf(&path, &blobs).unwrap_err().to_string();
        assert!(error.contains("not a valid glTF"), "{error}");
    }

    #[test]
    fn invalid_source_node_is_rejected_before_copying_a_blob() {
        let d = tempfile::tempdir().unwrap();
        let path = Path::new(FIXTURE);
        let blobs = BlobStore::open(d.path()).unwrap();
        let error = asset_from_gltf_selecting(path, &blobs, Some("not a node")).unwrap_err().to_string();
        assert!(error.contains("not a unique named node"), "{error}");
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0, "invalid source selection must not write a blob");
    }

    #[test]
    fn gltf_dependency_paths_refuse_parent_traversal() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("m.gltf");
        std::fs::write(&path, r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"../outside.bin","byteLength":4}]}"#).unwrap();
        let error = gltf_dependency_paths(&path).unwrap_err().to_string();
        assert!(error.contains("escapes its model directory"), "{error}");
    }

    #[test]
    fn identical_gltf_manifests_with_different_buffers_get_different_ids() {
        let manifest = br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"data.bin","byteLength":4}]}"#;
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (d, bin) in [(&a, [1u8, 2, 3, 4]), (&b, [9u8, 9, 9, 9])] {
            std::fs::write(d.path().join("m.gltf"), manifest).unwrap();
            std::fs::write(d.path().join("data.bin"), bin).unwrap();
        }
        let blobs = BlobStore::open(a.path().join("blobs")).unwrap();
        let (ia, ib) = (asset_from_gltf(&a.path().join("m.gltf"), &blobs).unwrap(), asset_from_gltf(&b.path().join("m.gltf"), &blobs).unwrap());
        assert_ne!(ia.id, ib.id);
        // A percent-encoded side-file name resolves to the decoded file.
        let spaced = br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"my%20data.bin","byteLength":4}]}"#;
        std::fs::write(a.path().join("s.gltf"), spaced).unwrap();
        std::fs::write(a.path().join("my data.bin"), [1u8, 2, 3, 4]).unwrap();
        assert!(asset_from_gltf(&a.path().join("s.gltf"), &blobs).is_ok());
        std::fs::remove_file(b.path().join("data.bin")).unwrap();
        assert!(matches!(asset_from_gltf(&b.path().join("m.gltf"), &blobs), Err(IngestError::Invalid(_))), "a missing side file is an import error");
    }

    #[test]
    fn inspection_extracts_named_and_unnamed_morph_targets_from_scene_zero() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("morphs.gltf");
        // 3 vertices * 3 floats = 36 bytes (POSITION + 2 morph POSITION deltas share the same zeroed buffer view).
        let zeros = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
        std::fs::write(
            &path,
            format!(
                r#"{{
                  "asset":{{"version":"2.0"}},"scene":0,
                  "scenes":[{{"nodes":[0,1]}},{{"nodes":[2]}}],
                  "buffers":[{{"uri":"data:application/octet-stream;base64,{zeros}","byteLength":36}}],
                  "bufferViews":[{{"buffer":0,"byteLength":36}}],
                  "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,1]}}],
                  "meshes":[
                    {{"name":"body","extras":{{"targetNames":["body_fullness",""]}},"primitives":[{{"attributes":{{"POSITION":0}},"targets":[{{"POSITION":0}},{{"POSITION":0}}]}}]}},
                    {{"name":"shirt","extras":{{"targetNames":["body_fullness","muscularity"]}},"primitives":[{{"attributes":{{"POSITION":0}},"targets":[{{"POSITION":0}},{{"POSITION":0}}]}}]}},
                    {{"name":"other_scene","extras":{{"targetNames":["hidden_target"]}},"primitives":[{{"attributes":{{"POSITION":0}},"targets":[{{"POSITION":0}}]}}]}}
                  ],
                  "nodes":[
                    {{"name":"Body","mesh":0}},
                    {{"name":"Shirt","mesh":1}},
                    {{"name":"Hidden","mesh":2}}
                  ]
                }}"#
            ),
        )
        .unwrap();
        let inspected = inspect_gltf(&path).unwrap();
        assert_eq!(inspected.morph_targets, ["body_fullness", "target1", "muscularity"]);
        let blobs = BlobStore::open(d.path().join("blobs")).unwrap();
        let asset = asset_from_gltf(&path, &blobs).unwrap();
        assert_eq!(asset.morph_targets, ["body_fullness", "target1", "muscularity"]);
    }
}
