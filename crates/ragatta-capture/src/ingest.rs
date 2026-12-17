//! glTF import: reads a `.glb`/`.gltf` and builds its library `AssetDef` (clips, material slots, memory estimate).
//! Shared by the API's `import_asset` and the desktop app's Asset Studio, so both produce identical entries.

use crate::blob::BlobStore;
use ragatta_core::{AssetDef, InstancingMode, MemoryEstimate};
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
    let clips = animation_names(&doc)?; // before anything is written: a rejected model leaves no blob behind
    let (hash, source_uri) = if ext == "glb" {
        let (hash, p) = blobs.put_bytes(&bytes, "glb").map_err(|e| IngestError::Io(e.to_string()))?;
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
    Ok(AssetDef {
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
        material_slots: doc.materials().filter_map(|m| Some((m.name()?.to_string(), hex(m.pbr_metallic_roughness().base_color_factor())))).collect(),
        poses: BTreeMap::new(),
        bone_map: BTreeMap::new(),
        reset_to_bind_pose: false,
        clips,
        bone_tags: vec![],
        attribution: None,
        tags: doc.scenes().flat_map(|s| s.nodes().filter_map(|n| n.name().map(str::to_owned)).collect::<Vec<_>>()).collect(),
    })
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
    let doc = gltf::Gltf::from_slice(&bytes).map_err(|e| IngestError::Invalid(format!("not a valid glTF: {e}")))?;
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
}
