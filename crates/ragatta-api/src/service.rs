//! Transport-agnostic AI control plane (docs/ai-api.md). REST and MCP are thin adapters over this.
//! Every mutation is a `Diff` through `DiffBus` (policy gate + reconcile + undo history).

use ragatta_bus::{DiffBus, DispatchError};
use ragatta_capture::{
    CaptureRequest, Capturer, RuntimeError,
    blob::{self, BlobStore},
};
use ragatta_core::*;
use ragatta_sysmon::Monitor;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub body: Value,
}

impl ApiError {
    fn new(status: u16, error: &str, detail: impl serde::Serialize) -> Self {
        Self { status, body: json!({ "error": error, "detail": detail }) }
    }
    fn bad(msg: impl Into<String>) -> Self {
        Self::new(400, "badRequest", msg.into())
    }
}

impl From<DispatchError> for ApiError {
    fn from(e: DispatchError) -> Self {
        match e {
            DispatchError::Blocked(reason) => Self::new(503, "resourceBlocked", reason),
            DispatchError::Rejected(r) => {
                let status = match r {
                    ReconcileError::UnknownAsset(_) | ReconcileError::UnknownScene(_) | ReconcileError::UnknownPlacement(_) | ReconcileError::UnknownCut(_) => {
                        404
                    }
                    ReconcileError::DuplicatePlacement(_) => 409,
                    _ => 422,
                };
                Self::new(status, "rejected", json!({ "message": r.to_string(), "reason": r }))
            }
        }
    }
}

impl From<RuntimeError> for ApiError {
    fn from(e: RuntimeError) -> Self {
        let status = match e {
            RuntimeError::UnsupportedPass(_) | RuntimeError::InvalidSize(..) | RuntimeError::NoActiveScene => 400,
            _ => 500,
        };
        Self::new(status, "capture", e.to_string())
    }
}

mod beats;

pub type ApiResult = Result<Value, ApiError>;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ImportAssetReq {
    /// Server-local path to a .glb or .gltf file.
    pub path: String,
    pub id: Option<String>,
    pub name: Option<String>,
    /// Character | Environment | Prop | Vehicle
    pub kind: Option<String>,
    /// Named top-level node to keep when the file holds several models.
    pub source_node: Option<String>,
    /// Multiplier converting file units to metres.
    pub unit_scale: Option<f32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LoadSceneReq {
    /// Server-local path to a scene.json manifest.
    pub path: Option<String>,
    /// Inline scene manifest (camelCase, see docs/schemas/scene-manifest.example.json).
    pub scene: Option<Value>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TransformReq {
    pub pos: [f32; 3],
    #[serde(default)]
    pub rot: [f32; 3],
    #[serde(default = "unit")]
    pub scale: [f32; 3],
}

fn unit() -> [f32; 3] {
    [1.0; 3]
}

impl From<TransformReq> for Transform3D {
    fn from(t: TransformReq) -> Self {
        Self { pos: t.pos, rot: t.rot, scale: t.scale }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddPlacementReq {
    pub id: String,
    pub asset_id: String,
    pub name: Option<String>,
    pub transform: Option<TransformReq>,
    pub pose_or_anim: Option<String>,
    #[serde(default)]
    pub material_overrides: BTreeMap<String, String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct UpdatePlacementReq {
    pub transform: Option<TransformReq>,
    pub pose_or_anim: Option<String>,
    pub anim_time_sec: Option<f32>,
    pub visible: Option<bool>,
    #[serde(default)]
    pub material_overrides: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetCameraReq {
    pub pos: [f32; 3],
    pub target: [f32; 3],
    pub focal_length_mm: Option<f32>,
    pub roll_deg: Option<f32>,
    pub sensor_height_mm: Option<f32>,
    /// pbr | cel | depth | mask
    pub render_pass: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct CutAnchorReq {
    /// start (default) | end
    pub anchor: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct CapturePhotoReq {
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// pbr | cel | depth | mask (default: the active render pass)
    pub pass: Option<String>,
    /// Relative .png path inside the server's output directory.
    pub out_path: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RenderSequenceReq {
    /// Cut to render. Frame 0 is its start anchor and the last frame its end anchor.
    pub cut_id: String,
    /// Passes to render for every frame: pbr | cel | depth | mask (default: the active render pass).
    pub passes: Option<Vec<String>>,
    /// First frame (default 0) and last frame, inclusive (default: the cut's last frame).
    pub from: Option<u32>,
    pub to: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Relative directory inside the server's output directory (default `sequence-<cut_id>`).
    pub out_dir: Option<String>,
}

/// A core validation error as the same 4xx the dispatch path would give.
fn rejected(e: ReconcileError) -> ApiError {
    DispatchError::Rejected(e).into()
}

/// A request renders at most this many images (frames x passes); larger ranges must be split with `from`/`to`.
pub const MAX_SEQUENCE_IMAGES: u32 = 600;

fn parse_enum<T: serde::de::DeserializeOwned>(field: &str, v: &str) -> Result<T, ApiError> {
    serde_json::from_value(Value::String(v.into())).map_err(|_| ApiError::bad(format!("invalid {field}: `{v}`")))
}

fn anchor(a: &Option<String>) -> Result<CutAnchorMode, ApiError> {
    a.as_deref().map_or(Ok(CutAnchorMode::Start), |v| parse_enum("anchor", v))
}

pub struct Service {
    pub bus: DiffBus,
    engine: Box<dyn Capturer>,
    monitor: Monitor,
    blobs: BlobStore,
    out_dir: PathBuf,
}

impl Service {
    pub fn new(engine: impl Capturer + 'static, out_dir: PathBuf, blob_dir: PathBuf) -> std::io::Result<Self> {
        Ok(Self {
            bus: DiffBus::new(AppState::default()),
            engine: Box::new(engine),
            monitor: Monitor::spawn_default(),
            blobs: BlobStore::open(blob_dir)?,
            out_dir,
        })
    }

    pub fn shutdown(&self) {
        self.engine.shutdown();
    }

    /// Latest telemetry and where its VRAM figures came from. DRM sysfs VRAM (device-wide) wins when readable; otherwise the
    /// renderer's Vulkan memory budget (T-011, this process only, as of the last capture) fills the VRAM fields.
    fn snapshot_with_source(&self) -> (ResourceSnapshot, Option<&'static str>) {
        let mut s = self.monitor.latest();
        if s.vram_total_mb.is_some() {
            return (s, Some("drm"));
        }
        let Some((used, total)) = self.engine.gpu_memory_mb() else { return (s, None) };
        (s.vram_used_mb, s.vram_total_mb) = (Some(used), Some(total));
        s.pressure_level = s.classify();
        (s, Some("vulkan"))
    }

    fn snapshot(&self) -> ResourceSnapshot {
        self.snapshot_with_source().0
    }

    pub fn dispatch(&self, diff: Diff) -> Result<Vec<SideEffect>, ApiError> {
        Ok(self.bus.dispatch(diff, &self.snapshot())?)
    }

    fn scene_id(&self) -> Result<String, ApiError> {
        self.bus.state().active_scene_id.ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))
    }

    pub fn list_assets(&self) -> ApiResult {
        Ok(json!({ "assets": self.bus.state().library.into_values().collect::<Vec<_>>() }))
    }

    pub fn import_asset(&self, r: ImportAssetReq) -> ApiResult {
        let path = Path::new(&r.path);
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
        if ext != "glb" && ext != "gltf" {
            return Err(ApiError::bad("only .glb / .gltf files can be imported"));
        }
        let bytes = std::fs::read(path).map_err(|e| ApiError::bad(format!("cannot read {}: {e}", r.path)))?;
        let doc = gltf::Gltf::from_slice(&bytes).map_err(|e| ApiError::bad(format!("not a valid glTF: {e}")))?;
        // GLB is self-contained, so the library can own a content-addressed copy; .gltf keeps
        // its original path because external buffers/images resolve relative to it.
        let (hash, source_uri) = if ext == "glb" {
            let (hash, p) = self.blobs.put_bytes(&bytes, "glb").map_err(|e| ApiError::new(500, "io", e.to_string()))?;
            (hash, p.display().to_string())
        } else {
            let abs = path.canonicalize().map_err(|e| ApiError::bad(e.to_string()))?;
            (blob::sha256_hex(&bytes), abs.display().to_string())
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
            id: r.id.unwrap_or_else(|| format!("ASSET-{}", &hash[..12])),
            kind: r.kind.as_deref().map(|k| parse_enum("kind", k)).transpose()?.unwrap_or_default(),
            name: r.name.unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned()),
            source_uri,
            source_node: r.source_node,
            unit_scale: r.unit_scale.unwrap_or(1.0),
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
        };
        self.dispatch(Diff::ImportAsset { asset: asset.clone() })?;
        Ok(json!({ "asset": asset }))
    }

    pub fn get_scene(&self) -> ApiResult {
        let s = self.bus.state();
        Ok(json!({
            "scene": s.active_scene(),
            "activeCutId": s.active_cut_id,
            "activeAnchor": s.active_anchor,
            "activeCamera": s.active_camera,
            "renderPass": s.render_pass,
            "effectivePlacements": s.effective_placements(),
        }))
    }

    pub fn load_scene(&self, r: LoadSceneReq) -> ApiResult {
        let scene: SceneDoc = match (r.path, r.scene) {
            (Some(p), None) => load_scene_file(Path::new(&p)).map_err(|e| ApiError::bad(e.to_string()))?,
            (None, Some(v)) => serde_json::from_value(v).map_err(|e| ApiError::bad(format!("invalid scene: {e}")))?,
            _ => return Err(ApiError::bad("pass exactly one of `path` or `scene`")),
        };
        let id = scene.id.clone();
        let missing: Vec<String> = {
            let lib = self.bus.state().library;
            scene.placements.values().filter(|p| !lib.contains_key(&p.asset_id)).map(|p| p.asset_id.clone()).collect()
        };
        self.dispatch(Diff::LoadScene { scene })?;
        Ok(json!({ "sceneId": id, "missingAssets": missing }))
    }

    pub fn add_placement(&self, r: AddPlacementReq) -> ApiResult {
        let placement = Placement {
            name: r.name.unwrap_or_else(|| r.id.clone()),
            id: r.id,
            asset_id: r.asset_id,
            transform: r.transform.map(Into::into).unwrap_or_default(),
            pose_or_anim: r.pose_or_anim,
            anim_time_sec: None,
            visible: true,
            material_overrides: r.material_overrides,
            active_tags: vec![],
        };
        let effects = self.dispatch(Diff::AddPlacement { scene_id: self.scene_id()?, placement: placement.clone() })?;
        Ok(json!({ "placement": placement, "effects": effects }))
    }

    pub fn update_placement(&self, id: String, r: UpdatePlacementReq) -> ApiResult {
        let scene_id = self.scene_id()?;
        let exists = self.bus.state().scenes.get(&scene_id).is_some_and(|s| s.placements.contains_key(&id));
        if !exists {
            return Err(ApiError::from(DispatchError::Rejected(ReconcileError::UnknownPlacement(id))));
        }
        // shortcut: one Diff per field (one undo step each); add a batched Diff if agents need atomic multi-field edits.
        let p = |placement_id: &str| (scene_id.clone(), placement_id.to_string());
        if let Some(t) = r.transform {
            let (scene_id, placement_id) = p(&id);
            self.dispatch(Diff::UpdateTransform { scene_id, placement_id, transform: t.into() })?;
        }
        if let Some(pose_or_anim) = r.pose_or_anim {
            let (scene_id, placement_id) = p(&id);
            self.dispatch(Diff::SetPose { scene_id, placement_id, pose_or_anim, anim_time_sec: r.anim_time_sec })?;
        }
        if let Some(visible) = r.visible {
            let (scene_id, placement_id) = p(&id);
            self.dispatch(Diff::SetVisible { scene_id, placement_id, visible })?;
        }
        for (slot, value) in r.material_overrides {
            let (scene_id, placement_id) = p(&id);
            self.dispatch(Diff::SetMaterialOverride { scene_id, placement_id, slot, value })?;
        }
        let s = self.bus.state();
        Ok(json!({ "placement": s.scenes[&scene_id].placements.get(&id) }))
    }

    pub fn remove_placement(&self, id: String) -> ApiResult {
        self.dispatch(Diff::RemovePlacement { scene_id: self.scene_id()?, placement_id: id.clone() })?;
        Ok(json!({ "removed": id }))
    }

    pub fn set_camera(&self, r: SetCameraReq) -> ApiResult {
        let mut camera = self.bus.state().active_camera;
        camera.pos = r.pos;
        camera.target = r.target;
        camera.focal_length_mm = r.focal_length_mm.unwrap_or(camera.focal_length_mm);
        camera.roll_deg = r.roll_deg.unwrap_or(camera.roll_deg);
        camera.sensor_height_mm = r.sensor_height_mm.unwrap_or(camera.sensor_height_mm);
        let pass = r.render_pass.as_deref().map(|p| parse_enum::<RenderPassMode>("render_pass", p)).transpose()?;
        self.dispatch(Diff::SetActiveCamera { camera: camera.clone() })?;
        if let Some(pass) = pass {
            self.dispatch(Diff::SetRenderPass { pass })?;
        }
        Ok(json!({ "camera": camera, "verticalFovDeg": camera.vertical_fov_rad().to_degrees(), "renderPass": self.bus.state().render_pass }))
    }

    pub fn switch_cut(&self, id: String, r: CutAnchorReq) -> ApiResult {
        self.dispatch(Diff::SwitchCut { cut_id: id.clone(), anchor: anchor(&r.anchor)?, hard_cut: true })?;
        Ok(json!({ "activeCutId": id, "camera": self.bus.state().active_camera }))
    }

    pub fn save_camera_to_cut(&self, id: String, r: CutAnchorReq) -> ApiResult {
        let a = anchor(&r.anchor)?;
        self.dispatch(Diff::SaveCameraToCut { cut_id: id.clone(), anchor: a })?;
        Ok(json!({ "cutId": id, "anchor": a, "camera": self.bus.state().active_camera }))
    }

    /// Output paths are confined to `out_dir` (agents must not write arbitrary files).
    fn resolve_out(&self, rel: Option<String>) -> Result<PathBuf, ApiError> {
        let rel = rel.unwrap_or_else(|| format!("capture-{}.png", self.bus.log.snapshot().last().map_or(0, |e| e.seq)));
        let p = Path::new(&rel);
        let safe = p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        if !safe || p.extension().and_then(|e| e.to_str()) != Some("png") {
            return Err(ApiError::bad("out_path must be a relative .png path without `..`"));
        }
        Ok(self.out_dir.join(p))
    }

    /// Blocking: waits for `seek_and_settle()` and the PNG readback.
    pub fn capture_photo(&self, r: CapturePhotoReq) -> ApiResult {
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        let pass = r.pass.as_deref().map(|p| parse_enum("pass", p)).transpose()?.unwrap_or(state.render_pass);
        let req = CaptureRequest {
            width: r.width.unwrap_or(scene.render_width),
            height: r.height.unwrap_or(scene.render_height),
            pass,
            out_path: self.resolve_out(r.out_path)?,
        };
        let result = self.engine.capture(state, req)?;
        self.bus.log.push("info", "photo captured", json!({ "path": result.path, "sha256": result.sha256 }));
        Ok(serde_json::to_value(result).expect("serializable"))
    }

    /// Blocking: renders every requested frame in order through the warm engine and logs per-frame progress.
    pub fn render_sequence(&self, r: RenderSequenceReq) -> ApiResult {
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        if !matches!(Path::new(&r.cut_id).components().collect::<Vec<_>>()[..], [Component::Normal(_)]) {
            return Err(ApiError::bad("cut_id must be a single file name component"));
        }
        let frames = scene
            .cuts
            .iter()
            .find(|c| c.id == r.cut_id)
            .map(|c| c.duration_frames.max(1))
            .ok_or_else(|| rejected(ReconcileError::UnknownCut(r.cut_id.clone())))?;
        let (first, last) = (r.from.unwrap_or(0), r.to.unwrap_or(frames - 1));
        if first > last || last >= frames {
            return Err(ApiError::bad(format!("frame range {first}..={last} must lie inside 0..{frames}")));
        }
        let passes: Vec<RenderPassMode> = match &r.passes {
            Some(p) if !p.is_empty() => {
                let mut modes: Vec<RenderPassMode> = Vec::new();
                for mode in p.iter().map(|p| parse_enum::<RenderPassMode>("passes", p)).collect::<Result<Vec<_>, _>>()? {
                    if !modes.contains(&mode) {
                        modes.push(mode);
                    }
                }
                modes
            }
            _ => vec![state.render_pass],
        };
        let images = (last - first + 1).saturating_mul(passes.len() as u32);
        if images > MAX_SEQUENCE_IMAGES {
            return Err(ApiError::bad(format!("{images} images in one request; the limit is {MAX_SEQUENCE_IMAGES}, split the range with from/to")));
        }
        let rel = r.out_dir.clone().unwrap_or_else(|| format!("sequence-{}", r.cut_id));
        if !Path::new(&rel).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
            return Err(ApiError::bad("out_dir must be a relative directory without `..`"));
        }
        let dir = self.out_dir.join(&rel);
        let (w, h) = (r.width.unwrap_or(scene.render_width), r.height.unwrap_or(scene.render_height));
        let mut results = Vec::new();
        for frame in first..=last {
            let at = state_at(&state, &r.cut_id, frame).map_err(rejected)?;
            for &pass in &passes {
                let out_path = dir.join(format!("{}-{frame:05}-{}.png", r.cut_id, pass.tag()));
                let res = self.engine.capture(at.clone(), CaptureRequest { width: w, height: h, pass, out_path })?;
                self.bus.log.push("info", "sequence frame", json!({ "cutId": r.cut_id, "frame": frame, "last": last, "path": res.path, "sha256": res.sha256 }));
                results.push(res);
            }
        }
        Ok(json!({ "cutId": r.cut_id, "frames": results }))
    }

    pub fn get_resource_status(&self) -> ApiResult {
        let (s, vram_source) = self.snapshot_with_source();
        Ok(json!({
            "ram_used_mb": s.ram_used_mb(),
            "ram_available_mb": s.ram_available_mb,
            "ram_total_mb": s.ram_total_mb,
            "rss_mb": s.rss_mb,
            "psi_memory_avg10": s.psi_memory_some_avg10,
            "psi_memory_full_avg10": s.psi_memory_full_avg10,
            // B-003: false means the PSI stall values above are a constant 0, not "no pressure"; the ladder then runs on the RAM and VRAM ratios.
            "psi_available": std::fs::read_to_string("/proc/pressure/memory").is_ok(),
            // "drm" (device-wide sysfs), "vulkan" (this process, as of the last capture) or null (no VRAM figure).
            "vram_source": vram_source,
            "vram_used_mb": s.vram_used_mb,
            "vram_total_mb": s.vram_total_mb,
            "pressure_level": s.pressure_level,
        }))
    }
}
