//! T-059: a per-rig pose test sheet. Every probed canonical bone is rotated by -angle and +angle about each local axis, one
//! render per probe, through the asset's `boneMap` exactly as a pose would be. Each render uses a throwaway state (the
//! asset alone, a key light, a 3/4 camera framed on its rest pose), so the active scene, the library and the undo history are untouched.

use super::*;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PoseTestSheetReq {
    pub asset_id: String,
    /// Canonical bones to probe (default: every `boneMap` entry, in name order).
    pub bones: Option<Vec<String>>,
    /// Probe rotation in degrees, in `0 < angle <= 180` (default 45).
    pub angle_deg: Option<f32>,
    /// Size of each probe render (default 360 x 480).
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Relative directory below the server output directory (default `pose-test-<asset_id>`).
    pub out_dir: Option<String>,
}

const AXES: [&str; 3] = ["X", "Y", "Z"];

impl Service {
    pub fn pose_test_sheet(&self, r: PoseTestSheetReq) -> ApiResult {
        let state = self.bus.state();
        let asset = state.library.get(&r.asset_id).ok_or_else(|| rejected(ReconcileError::UnknownAsset(r.asset_id.clone())))?;
        let joint_nodes = asset.joint_nodes();
        let bones = r.bones.unwrap_or_else(|| joint_nodes.keys().cloned().collect());
        if bones.is_empty() {
            return Err(ApiError::bad(format!("asset `{}` has no boneMap; pass `bones` (node names)", asset.id)));
        }
        if let Some(b) = bones.iter().find(|b| !Self::valid_cut_filename(b) || b.contains(' ')) {
            return Err(ApiError::bad(format!("bone `{b}` cannot name a file: use canonical names without spaces or path separators")));
        }
        // The renderer skips a node the model lacks, which would pass rest-pose renders off as probes. Raw node names stay
        // valid; only an unreadable model (whose render fails anyway) goes unchecked.
        let inspected;
        let nodes = if asset.nodes.is_empty() && !asset.source_uri.starts_with("builtin:") {
            inspected = ingest::inspect_gltf(Path::new(&asset.source_uri)).map(|i| i.nodes).unwrap_or_default();
            &inspected
        } else {
            &asset.nodes
        };
        let node_of = |b: &str| joint_nodes.get(b).map_or(b.to_string(), |t| t.node().to_string());
        let missing: Vec<String> = bones.iter().map(|b| node_of(b)).filter(|n| !nodes.is_empty() && !nodes.iter().any(|x| &x.name == n)).collect();
        if !missing.is_empty() {
            return Err(ApiError::bad(format!("asset `{}` has no node(s) {missing:?}; check `bones` and the boneMap", asset.id)));
        }
        let angle = r.angle_deg.unwrap_or(45.0);
        if !angle.is_finite() || angle <= 0.0 || angle > 180.0 {
            return Err(ApiError::bad("angle_deg must be finite and in 0 < angle <= 180"));
        }
        let rows: Vec<String> = bones.iter().flat_map(|b| AXES.map(|a| format!("{b}.{a}"))).collect();
        if rows.len() * 2 > MAX_SEQUENCE_IMAGES as usize {
            return Err(ApiError::bad(format!("{} renders in one sheet; the limit is {MAX_SEQUENCE_IMAGES}, pass fewer bones", rows.len() * 2)));
        }
        let (width, height) = (r.width.unwrap_or(360), r.height.unwrap_or(480));
        ragatta_capture::sheet::check_size(width, height, rows.len()).map_err(ApiError::bad)?;
        let _guard = self.capture_write.lock().unwrap();
        let dir = self.output_directory(Path::new(r.out_dir.as_deref().unwrap_or(&format!("pose-test-{}", asset.id))))?;
        let file = |row: &str, col: &str| dir.join(format!("{row}-{col}-pbr.png"));
        for f in ["contact-sheet.png", "contact-sheet.html"] {
            Self::check_destination(&dir.join(f))?;
        }
        for row in &rows {
            Self::check_destination(&file(row, "neg"))?;
            Self::check_destination(&file(row, "pos"))?;
        }
        // Frame from the rest pose as rendered (stored glTF bounds are raw mesh space: unscaled, often Z-up).
        let rest = probe_state(&state, asset, probe_camera(asset, None), &bones[0], [0.0; 3])?;
        let observed = self.engine.observe(rest, width, height).ok().and_then(|o| o.into_iter().find(|o| o.id == "probe"));
        let head = observed.and_then(|o| {
            let lm = o.landmarks?;
            lm.get("head.top").or_else(|| lm.get("mesh.max")).or_else(|| lm.get("head")).copied().flatten()
        });
        let camera = probe_camera(asset, head);
        let mut probes = Vec::new();
        for bone in &bones {
            let target = joint_nodes.get(bone);
            for (axis, name) in AXES.iter().enumerate() {
                let row = format!("{bone}.{name}");
                for (col, sign) in [("neg", -1.0), ("pos", 1.0)] {
                    let mut rot = [0.0; 3];
                    rot[axis] = sign * angle;
                    let probe = probe_state(&state, asset, camera.clone(), bone, rot)?;
                    self.engine.capture(probe, CaptureRequest { width, height, pass: RenderPassMode::PbrLit, out_path: file(&row, col) })?;
                }
                let mut unit = [0.0; 3];
                unit[axis] = 1.0;
                probes.push(json!({
                    "bone": bone, "axis": name,
                    "node": target.map_or(bone.as_str(), BoneTarget::node),
                    "nodeAxes": target.map_or(unit, |t| t.apply(unit)),
                    "neg": file(&row, "neg"), "pos": file(&row, "pos"),
                }));
            }
        }
        let title = format!("Pose test sheet: {} (rows bone.axis, columns -{angle} / +{angle} degrees)", asset.id);
        ragatta_capture::sheet::write_grid(&dir, &rows, ["neg", "pos"], "pbr", &title).map_err(|e| ApiError::new(500, "capture", e))?;
        Ok(json!({ "assetId": asset.id, "angleDeg": angle, "html": dir.join("contact-sheet.html"), "png": dir.join("contact-sheet.png"), "probes": probes }))
    }
}

/// The asset alone at the origin, showing a one-bone scene pose, lit and framed by `camera`.
fn probe_state(base: &AppState, asset: &AssetDef, camera: CameraDef, bone: &str, rot: [f32; 3]) -> Result<AppState, ApiError> {
    let scene = json!({
        "schemaVersion": 2, "id": "pose-test-sheet", "name": "Pose test sheet",
        "lights": { "key": { "id": "key", "kind": "directional", "colorHex": "#ffffff", "intensity": 1.5, "pos": [2, 4, 3], "target": [0, 1, 0] } },
        "placements": { "probe": { "id": "probe", "assetId": asset.id, "poseOrAnim": "probe" } },
        "poseOverrides": { asset.id.clone(): { "probe": { "id": "probe", "label": "probe", "boneOverrides": { bone: rot } } } }
    });
    let mut scene: SceneDoc = serde_json::from_value(scene).map_err(|e| ApiError::new(500, "capture", e.to_string()))?;
    scene.pose_overrides.get_mut(&asset.id).unwrap().get_mut("probe").unwrap().upgrade(asset).map_err(ApiError::bad)?;
    let mut s = AppState { library: base.library.clone(), active_camera: camera, active_scene_id: Some(scene.id.clone()), ..AppState::default() };
    s.scenes.insert(scene.id.clone(), scene);
    Ok(s)
}

/// A 3/4 front view of a figure standing on y=0 using its measured top, from the asset's
/// forward axis when known (else +Z).
/// shortcut: a figure without an evaluated head is assumed 1.8 m tall; add a framing parameter if such a rig misframes.
fn probe_camera(asset: &AssetDef, head: Option<[f32; 3]>) -> CameraDef {
    let top = head.map_or(1.8, |h| h[1]).max(0.2);
    let center = head.map_or([0.0, 0.9, 0.0], |h| [h[0], top / 2.0, h[2]]);
    let fwd = asset.forward_axis.unwrap_or([0.0, 0.0, 1.0]);
    // Right of the figure is fwd x up; a quarter turn toward it shows X and Z rotations at once.
    let dir = [fwd[0] - 0.6 * fwd[2], 0.25, fwd[2] + 0.6 * fwd[0]];
    let len = dir.iter().map(|v| v * v).sum::<f32>().sqrt();
    let mut camera = CameraDef::default();
    let dist = 0.65 * top / (camera.vertical_fov_rad() / 2.0).tan();
    camera.pos = std::array::from_fn(|i| center[i] + dir[i] / len * dist);
    camera.target = center;
    camera
}
