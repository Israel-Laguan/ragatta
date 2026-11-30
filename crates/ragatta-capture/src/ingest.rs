//! glTF import: reads a `.glb`/`.gltf` and builds its library `AssetDef` (clips, material slots, memory estimate).
//! Shared by the API's `import_asset` and the desktop app's Asset Studio, so both produce identical entries.

use crate::blob::{BlobStore, sha256_hex};
use ragatta_core::{AssetDef, InstancingMode, MemoryEstimate};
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

/// An `AssetDef` for the file at `path` with default id (`ASSET-<hash12>`), name (file stem), kind and unit scale;
/// callers override those. A `.glb` is copied into `blobs` (self-contained); a `.gltf` keeps its canonical path,
/// because its external buffers and images resolve relative to it.
pub fn asset_from_gltf(path: &Path, blobs: &BlobStore) -> Result<AssetDef, IngestError> {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if ext != "glb" && ext != "gltf" {
        return Err(IngestError::Invalid("only .glb / .gltf files can be imported".into()));
    }
    let bytes = std::fs::read(path).map_err(|e| IngestError::Invalid(format!("cannot read {}: {e}", path.display())))?;
    let doc = gltf::Gltf::from_slice(&bytes).map_err(|e| IngestError::Invalid(format!("not a valid glTF: {e}")))?;
    let (hash, source_uri) = if ext == "glb" {
        let (hash, p) = blobs.put_bytes(&bytes, "glb").map_err(|e| IngestError::Io(e.to_string()))?;
        (hash, p.display().to_string())
    } else {
        let abs = path.canonicalize().map_err(|e| IngestError::Invalid(e.to_string()))?;
        (sha256_hex(&bytes), abs.display().to_string())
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
    Ok(AssetDef {
        id: format!("ASSET-{}", &hash[..12]),
        kind: Default::default(),
        name: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        source_uri,
        source_node: None,
        unit_scale: 1.0,
        content_hash: hash,
        instancing_mode: if joints > 0 { InstancingMode::CloneSkinned } else { InstancingMode::InstancedStatic },
        memory_estimate: MemoryEstimate {
            geometry_bytes: doc.buffers().map(|b| b.length() as u64).sum::<u64>().saturating_sub(images),
            texture_bytes: images,
            skinning_bytes: joints * 64,
        },
        material_slots: doc.materials().filter_map(|m| Some((m.name()?.to_string(), hex(m.pbr_metallic_roughness().base_color_factor())))).collect(),
        poses: BTreeMap::new(),
        bone_map: BTreeMap::new(),
        reset_to_bind_pose: false,
        clips: doc.animations().map(|a| a.name().map_or_else(|| format!("clip{}", a.index()), str::to_owned)).collect(),
        bone_tags: vec![],
        attribution: None,
        tags: doc.scenes().flat_map(|s| s.nodes().filter_map(|n| n.name().map(str::to_owned)).collect::<Vec<_>>()).collect(),
    })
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
        assert!(matches!(asset_from_gltf(Path::new("x.obj"), &blobs), Err(IngestError::Invalid(_))));
    }
}
