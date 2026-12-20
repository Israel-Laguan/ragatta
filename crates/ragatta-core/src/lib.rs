//! Ragatta core: pure, GPU-free authoritative state. No renderer handles ever enter `AppState`.

pub mod action;
pub mod assembly;
pub mod beat;
pub mod canonical;
pub mod character;
pub use character::{CharacterDef, CharacterId, Proportions};
pub mod diff;
pub mod group;
pub mod history;
mod lighting;
pub mod model;
pub mod particles;
pub mod policy;
pub mod pose;
pub mod rig;
pub mod sequence;
pub mod status;

pub use action::PathSpan;
pub use beat::{CutBeat, KnownBeat};
pub use canonical::{
    BoneFkError, BoneProfile, CANONICAL_CLIP_PREFIX, CANONICAL_POSE_PREFIX, CanonicalBone, CanonicalClip, CanonicalPose, FkCheckReport, QuatArr, RigProfile,
    parse_canonical_clip_id, parse_canonical_pose_id,
};
pub use diff::{Diff, ReconcileError, SideEffect, reconcile};
pub use history::{History, UndoWatch};
pub use model::*;
pub use particles::Particle;
pub use policy::{PressureLevel, ResourceBlockReason, ResourcePolicy, ResourceSnapshot};
pub use pose::PoseVariation;
pub use rig::{AimAt, ContactConstraint, ContactLimb, LookAt, RigTarget, Socket, SocketOffsetMode, solve_two_bone_ik};
pub use sequence::{state_at, state_at_anchor};
pub use status::{OperationKind, OperationStatus, OperationStatusMap, can_capture, can_edit, can_load_scene, can_reload_session, can_start};

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("io error reading {path}: {source}")]
    Io { path: String, source: std::io::Error },
    #[error("invalid JSON in {path}: {source}")]
    Json { path: String, source: serde_json::Error },
    #[error("asset `{id}` is defined in both {first} and {second}")]
    DuplicateAsset { id: String, first: String, second: String },
}

fn read_json<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Result<T, LoadError> {
    let p = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|source| LoadError::Io { path: p.clone(), source })?;
    serde_json::from_str(&text).map_err(|source| LoadError::Json { path: p, source })
}

/// Load a `scene.json` manifest.
pub fn load_scene_file(path: &std::path::Path) -> Result<SceneDoc, LoadError> {
    read_json(path)
}

/// One "Third-party assets" line per distinct source URL, for NOTICE; assets without attribution are skipped.
pub fn attribution_notice(assets: &[AssetDef]) -> String {
    // Credits are distinct by author, license and URL: two authors in one repository are both named.
    let mut seen = std::collections::BTreeSet::new();
    let mut out = String::new();
    for a in assets.iter().filter_map(|a| a.attribution.as_ref()) {
        if seen.insert((&a.author, &a.license, &a.source_url)) {
            out += &format!("  - {}, {}, {}\n", a.author, a.license, a.source_url);
        }
    }
    // T-069: every component of a character assembly carries its own provenance.
    let parts = assets.iter().filter_map(|a| a.assembly.as_ref()).flat_map(|a| a.slots.values()).flat_map(|s| s.variants.values());
    for p in parts.map(|c| c.provenance()) {
        if seen.insert((&p.author, &p.license, &p.source_url)) {
            out += &format!("  - {}, {}, {}\n", p.author, p.license, p.source_url);
        }
    }
    out
}

pub const SCHEMA_VERSION: u32 = 2;
fn scene_version<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    match <u32 as serde::Deserialize>::deserialize(d)? {
        1 | 2 => Ok(SCHEMA_VERSION),
        other => Err(serde::de::Error::custom(format!("unsupported schemaVersion {other}"))),
    }
}

#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryDoc {
    #[serde(deserialize_with = "scene_version")]
    pub schema_version: u32,
    pub assets: Vec<AssetDef>,
    #[serde(default)]
    pub characters: Vec<CharacterDef>,
}

impl LibraryDoc {
    pub fn parse(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'[') {
            Ok(Self { schema_version: SCHEMA_VERSION, assets: serde_json::from_slice(bytes)?, characters: Vec::new() })
        } else {
            serde_json::from_slice(bytes)
        }
    }
}

/// Compatibility helper for asset-only consumers such as attribution generation.
pub fn load_library_file(path: &std::path::Path) -> Result<Vec<AssetDef>, LoadError> {
    Ok(load_library_document(path)?.assets)
}

pub fn load_library_document(path: &std::path::Path) -> Result<LibraryDoc, LoadError> {
    let p = path.display().to_string();
    let bytes = std::fs::read(path).map_err(|source| LoadError::Io { path: p.clone(), source })?;
    let mut doc = LibraryDoc::parse(&bytes).map_err(|source| LoadError::Json { path: p, source })?;
    let assets = &mut doc.assets;
    let base = path.parent().unwrap_or(std::path::Path::new("."));
    for a in assets {
        if !a.source_uri.starts_with("builtin:") && std::path::Path::new(&a.source_uri).is_relative() {
            let joined = base.join(&a.source_uri);
            a.source_uri = joined.canonicalize().unwrap_or(joined).display().to_string();
        }
        // Garment files resolve like the model itself.
        for uri in a.assembly.iter_mut().flat_map(|asm| asm.skin_uris_mut()).filter(|u| std::path::Path::new(u.as_str()).is_relative()) {
            let joined = base.join(&*uri);
            *uri = joined.canonicalize().unwrap_or(joined).display().to_string();
        }
    }
    Ok(doc)
}

/// Load several library files in order (T-050). An asset id defined by two of them is an error, never a silent override.
pub fn load_libraries(paths: &[std::path::PathBuf]) -> Result<Vec<AssetDef>, LoadError> {
    let mut all = Vec::new();
    let mut origin: std::collections::HashMap<String, &std::path::Path> = Default::default();
    for path in paths {
        for a in load_library_file(path)? {
            if let Some(first) = origin.insert(a.id.clone(), path) {
                return Err(LoadError::DuplicateAsset { id: a.id, first: first.display().to_string(), second: path.display().to_string() });
            }
            all.push(a);
        }
    }
    Ok(all)
}

#[cfg(test)]
mod attribution_tests {
    use super::*;

    fn asset(id: &str, attribution: Option<Attribution>) -> AssetDef {
        serde_json::from_value(serde_json::json!({ "id": id, "name": id, "sourceUri": "builtin:room" }))
            .map(|mut a: AssetDef| {
                a.attribution = attribution;
                a
            })
            .unwrap()
    }

    #[test]
    fn notice_dedups_by_url_and_skips_unattributed() {
        let at = |u: &str| Some(Attribution { author: "Ann".into(), license: "CC Attribution".into(), source_url: u.into() });
        let out = attribution_notice(&[asset("a", at("https://x/1")), asset("b", at("https://x/1")), asset("c", None), asset("d", at("https://x/2"))]);
        assert_eq!(out, "  - Ann, CC Attribution, https://x/1\n  - Ann, CC Attribution, https://x/2\n");
    }

    #[test]
    fn attribution_is_optional_on_the_wire() {
        let a = asset("a", None);
        assert!(serde_json::to_value(&a).unwrap().get("attribution").is_none());
        let b: AssetDef = serde_json::from_value(serde_json::json!({
            "id": "b", "name": "b", "sourceUri": "x.glb",
            "attribution": { "author": "A", "license": "L", "sourceUrl": "U" }
        }))
        .unwrap();
        assert_eq!(b.attribution.unwrap().source_url, "U");
    }
}
