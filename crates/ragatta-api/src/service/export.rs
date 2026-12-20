use super::*;
use std::fs;

impl Service {
    /// Writes a standalone scene bundle without changing the active session.
    pub fn export_scene(&self, r: ExportSceneReq) -> ApiResult {
        let state = self.bus.state();
        let scene = state.active_scene().cloned().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        let out_dir = r.out_dir.as_deref().unwrap_or("scene-export");
        if out_dir.contains('\0') {
            return Err(ApiError::bad("NUL in output path"));
        }
        let rel = Path::new(out_dir);
        let name = rel.file_name().ok_or_else(|| ApiError::bad("out_dir must name a new relative directory"))?;
        let parent_rel = rel.parent().unwrap_or(Path::new(""));
        let parent = self.output_directory(parent_rel)?;
        fs::create_dir_all(&parent).map_err(|e| ApiError::new(500, "io", e.to_string()))?;
        Self::check_path_kind(&parent, fs::Metadata::is_dir, "expected an output directory")?;
        let destination = parent.join(name);
        match fs::create_dir(&destination) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(ApiError::new(409, "exists", format!("export directory already exists: {}", destination.display())));
            }
            Err(e) => return Err(ApiError::new(500, "io", e.to_string())),
        }

        let result = (|| {
            let mut library = Vec::new();
            let mut unresolved = Vec::new();
            let mut skins = 0;
            let characters: Vec<_> = state
                .characters
                .values()
                .filter(|c| !scene.character_overrides.contains_key(&c.id) && scene.placements.values().any(|p| p.character_id.as_ref() == Some(&c.id)))
                .cloned()
                .collect();
            let ids: std::collections::BTreeSet<_> = scene
                .placements
                .values()
                .map(|p| p.asset_id.as_str())
                .chain(scene.character_overrides.values().chain(&characters).map(|c| c.asset_id.as_str()))
                .collect();
            for placement in scene.placements.values() {
                for (slot, path) in placement.material_overrides.iter().filter(|(_, value)| !value.starts_with('#')) {
                    unresolved.push(json!({
                        "assetId": placement.asset_id,
                        "placementId": placement.id,
                        "slot": slot,
                        "reason": "externalMaterialTexture",
                        "path": path
                    }));
                }
            }
            for (index, id) in ids.iter().enumerate() {
                let Some(asset) = state.library.get(*id) else {
                    unresolved.push(json!({"assetId": id, "reason": "missingAsset"}));
                    continue;
                };
                let mut portable = asset.clone();
                // The scene's assembly wins; the bundle's library carries it, so the scene file drops its copy below.
                portable.assembly = scene.assembly(asset).cloned();
                let variant_textures = portable.assembly.iter().flat_map(|a| a.materials.iter()).flat_map(|(slot, v)| v.values().map(move |path| (slot, path)));
                for (slot, path) in variant_textures.filter(|(_, path)| !path.starts_with('#')) {
                    unresolved.push(json!({"assetId": asset.id, "slot": slot, "reason": "externalMaterialTexture", "path": path}));
                }
                for (slot, path) in asset.material_slots.iter().filter(|(_, value)| !value.starts_with('#')) {
                    unresolved.push(json!({
                        "assetId": asset.id,
                        "slot": slot,
                        "reason": "externalMaterialTexture",
                        "path": path
                    }));
                }
                if !asset.source_uri.starts_with("builtin:") {
                    match copy_asset(&destination, index, asset) {
                        Ok((uri, issues)) => {
                            if let Some(uri) = uri {
                                portable.source_uri = uri;
                            }
                            unresolved.extend(issues);
                        }
                        Err(error) => return Err(ApiError::new(500, "io", error)),
                    }
                }
                // T-069: garment files travel with the export, and the assembly points at the copies.
                if let Some(assembly) = portable.assembly.as_mut() {
                    for part in assembly.slots.values_mut().flat_map(|slot| slot.variants.values_mut()) {
                        if let ragatta_core::assembly::Component::Skin { source_uri, .. } = part {
                            skins += 1;
                            let garment = AssetDef { source_uri: source_uri.clone(), ..asset.clone() };
                            match copy_asset(&destination, ids.len() + skins, &garment) {
                                Ok((uri, issues)) => {
                                    if let Some(uri) = uri {
                                        *source_uri = uri;
                                    }
                                    unresolved.extend(issues);
                                }
                                Err(error) => return Err(ApiError::new(500, "io", error)),
                            }
                        }
                    }
                }
                library.push(portable);
            }

            write_new(&destination.join("scene.json"), &ragatta_core::SceneDoc { assembly_overrides: Default::default(), ..scene.clone() })?;
            let attribution = ragatta_core::attribution_notice(&library);
            write_new(&destination.join("library.json"), &LibraryDoc { schema_version: SCHEMA_VERSION, assets: library, characters })?;
            write_text_new(&destination.join("ATTRIBUTION.md"), &format!("# Third-party assets\n\n{attribution}"))?;
            Ok(json!({
                "directory": destination,
                "scene": destination.join("scene.json"),
                "library": destination.join("library.json"),
                "attribution": destination.join("ATTRIBUTION.md"),
                "unresolvedDependencies": unresolved
            }))
        })();
        match result {
            Err(error) => match fs::remove_dir_all(&destination) {
                Ok(()) => Err(error),
                Err(cleanup) if cleanup.kind() == std::io::ErrorKind::NotFound => Err(error),
                Err(cleanup) => Err(ApiError::new(500, "io", format!("{}; export cleanup also failed: {cleanup}", error.body))),
            },
            success => success,
        }
    }
}

fn copy_asset(destination: &Path, index: usize, asset: &AssetDef) -> Result<(Option<String>, Vec<Value>), String> {
    let source = Path::new(&asset.source_uri);
    if !source.is_file() {
        return Ok((None, vec![json!({"assetId": asset.id, "reason": "missingModelFile", "path": asset.source_uri})]));
    }
    let Some(file_name) = source.file_name() else {
        return Ok((None, vec![json!({"assetId": asset.id, "reason": "invalidModelPath", "path": asset.source_uri})]));
    };
    let asset_dir = Path::new("assets").join(format!("asset-{index}"));
    let export_asset_dir = destination.join(&asset_dir);
    fs::create_dir_all(&export_asset_dir).map_err(|e| e.to_string())?;
    let exported_model = export_asset_dir.join(file_name);
    fs::copy(source, &exported_model).map_err(|e| e.to_string())?;
    let mut unresolved = Vec::new();

    match ragatta_capture::ingest::gltf_dependency_paths(source) {
        Ok(paths) => {
            let source_root = source.parent().unwrap_or(Path::new(".")).canonicalize().map_err(|e| e.to_string())?;
            for path in paths {
                let relative =
                    path.strip_prefix(source.parent().unwrap_or(Path::new("."))).map_err(|_| "glTF dependency escaped its source directory".to_owned())?;
                let canonical = match path.canonicalize() {
                    Ok(path) if path.starts_with(&source_root) && path.is_file() => path,
                    Ok(_) => {
                        unresolved.push(json!({"assetId": asset.id, "reason": "unsafeGltfDependency", "path": path}));
                        continue;
                    }
                    Err(_) => {
                        unresolved.push(json!({"assetId": asset.id, "reason": "missingGltfDependency", "path": path}));
                        continue;
                    }
                };
                let target = export_asset_dir.join(relative);
                let parent = target.parent().ok_or_else(|| "invalid export dependency path".to_owned())?;
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                fs::copy(canonical, target).map_err(|e| e.to_string())?;
            }
        }
        Err(error) => unresolved.push(json!({"assetId": asset.id, "reason": "invalidGltfDependencies", "detail": error.to_string()})),
    }

    let uri = format!("{}/{}", asset_dir.to_string_lossy(), file_name.to_string_lossy());
    Ok((Some(uri), unresolved))
}

fn write_new(path: &Path, value: &impl serde::Serialize) -> Result<(), ApiError> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| ApiError::new(500, "serialization", e.to_string()))?;
    write_bytes_new(path, &bytes)
}

fn write_text_new(path: &Path, text: &str) -> Result<(), ApiError> {
    write_bytes_new(path, text.as_bytes())
}

fn write_bytes_new(path: &Path, bytes: &[u8]) -> Result<(), ApiError> {
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| ApiError::new(500, "io", e.to_string()))?;
    std::io::Write::write_all(&mut file, bytes)
        .and_then(|()| if bytes.last() == Some(&b'\n') { Ok(()) } else { std::io::Write::write_all(&mut file, b"\n") })
        .map_err(|e| ApiError::new(500, "io", e.to_string()))
}
