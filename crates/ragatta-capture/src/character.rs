//! File-backed preparation. Core reconciliation stays deterministic and free of IO.
use crate::{blob::BlobStore, canonical::generate_scoped_profile, rebake};
use ragatta_core::{AppState, AssetDef, AssetKind, LibraryDoc, ReconcileError, SCHEMA_VERSION, assembly::Component};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub fn profile_asset(asset: &mut AssetDef) -> Result<(), String> {
    if asset.kind != AssetKind::Character || asset.source_uri.starts_with("builtin:") {
        return Ok(());
    }
    let path = Path::new(&asset.source_uri);
    if asset.rig_profile.is_none() && path.is_file() {
        let profile = generate_scoped_profile(path, &asset.legacy_map, asset.source_node.as_deref())?;
        if !profile.bones.is_empty() {
            profile.validate()?;
            asset.rig_profile = Some(profile);
        }
    }
    asset.upgrade_poses()
}

pub fn libraries(paths: &[PathBuf]) -> Result<LibraryDoc, String> {
    let mut all = LibraryDoc { schema_version: SCHEMA_VERSION, assets: vec![], characters: vec![] };
    let mut ids = BTreeSet::new();
    let mut characters = BTreeSet::new();
    for path in paths {
        let doc = ragatta_core::load_library_document(path).map_err(|e| e.to_string())?;
        for a in doc.assets {
            if !ids.insert(a.id.clone()) {
                return Err(format!("duplicate asset {}", a.id));
            }
            all.assets.push(a);
        }
        for c in doc.characters {
            if !characters.insert(c.id.clone()) {
                return Err(format!("duplicate character {}", c.id));
            }
            all.characters.push(c);
        }
    }
    for a in &mut all.assets {
        if a.rig_profile.is_some() || !a.legacy_map.is_empty() || !a.poses.is_empty() || all.characters.iter().any(|c| c.asset_id == a.id) {
            profile_asset(a).map_err(|e| format!("asset {}: {e}", a.id))?;
        }
    }
    Ok(all)
}

/// Prepare only the active scene. Cache artifact paths never become authored asset IDs.
pub fn prepare(state: &mut AppState, blobs: &BlobStore) -> Result<(), ReconcileError> {
    let mut compiled = BTreeMap::new();
    let mut shared = BTreeMap::new();
    let Some(scene) = state.active_scene() else {
        state.compiled.clear();
        return Ok(());
    };
    for p in state.effective_placements() {
        let Some(a) = state.library.get(&p.asset_id) else { continue };
        let character = p.character_id.as_ref().and_then(|id| state.character(scene, id));
        let mut asm = scene.assembly(a).cloned();
        let mut hidden = vec![];
        if let Some(asm) = &mut asm {
            for (slot, def) in &mut asm.slots {
                let Some(chosen) = p.assembly_choices.get(slot).or_else(|| def.variants.keys().next()).cloned() else { continue };
                if let Some(part) = def.variants.get(&chosen) {
                    for name in part.hidden() {
                        hidden.extend(asm.body_regions.get(name).into_iter().flatten().cloned());
                    }
                }
                // Keep all node switches so the renderer can hide unworn bundled meshes.
                def.variants.retain(|id, part| id == &chosen || matches!(part, Component::Node { .. }));
            }
        }
        if character.is_none() && hidden.is_empty() {
            continue;
        }
        let key = (&a.id, p.character_id.clone(), p.assembly_choices.clone());
        let baked = match shared.entry(key) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let mut base = a.clone();
                base.assembly = asm;
                let props = character.map(|c| c.proportions).unwrap_or_default();
                let result = rebake::compile(blobs, &blobs.root().join("characters"), &base, props, None, &hidden)
                    .map_err(|e| ReconcileError::Invalid(format!("compiling placement {}: {e}", p.id)))?;
                e.insert(result.asset)
            }
        };
        compiled.insert(p.id, baked.clone());
    }
    state.compiled = compiled;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn character_in_another_document_triggers_profiling_in_either_order() {
        let dir = tempfile::tempdir().unwrap();
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test/CesiumMan.glb");
        let assets = dir.path().join("assets.json");
        let cast = dir.path().join("cast.json");
        std::fs::write(&assets, serde_json::json!([{"id":"man","name":"Man","kind":"Character","sourceUri":model}]).to_string()).unwrap();
        std::fs::write(&cast, r#"{"schemaVersion":2,"assets":[],"characters":[{"id":"guest","assetId":"man"}]}"#).unwrap();
        let mut paths = [assets, cast];
        for _ in 0..2 {
            assert!(libraries(&paths).unwrap().assets[0].rig_profile.is_some());
            paths.reverse();
        }
    }
}
