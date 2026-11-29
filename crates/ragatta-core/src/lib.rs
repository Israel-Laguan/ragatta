//! Ragatta core: pure, GPU-free authoritative state. No renderer handles ever enter `AppState`.

pub mod diff;
pub mod history;
pub mod model;
pub mod policy;

pub use diff::{Diff, ReconcileError, SideEffect, reconcile};
pub use history::History;
pub use model::*;
pub use policy::{PressureLevel, ResourceBlockReason, ResourcePolicy, ResourceSnapshot};

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("io error reading {path}: {source}")]
    Io { path: String, source: std::io::Error },
    #[error("invalid JSON in {path}: {source}")]
    Json { path: String, source: serde_json::Error },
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

/// Load a library file: a JSON array of `AssetDef`. Relative `sourceUri`s resolve against the file's directory.
pub fn load_library_file(path: &std::path::Path) -> Result<Vec<AssetDef>, LoadError> {
    let mut assets: Vec<AssetDef> = read_json(path)?;
    let base = path.parent().unwrap_or(std::path::Path::new("."));
    for a in &mut assets {
        if !a.source_uri.starts_with("builtin:") && std::path::Path::new(&a.source_uri).is_relative() {
            let joined = base.join(&a.source_uri);
            a.source_uri = joined.canonicalize().unwrap_or(joined).display().to_string();
        }
    }
    Ok(assets)
}
