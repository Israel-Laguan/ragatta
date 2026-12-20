//! Transport-agnostic AI control plane (docs/ai-api.md). REST and MCP are thin adapters over this.
//! Every mutation is a `Diff` through `DiffBus` (policy gate + reconcile + undo history).

use ragatta_bus::{DiffBus, DispatchError};
use ragatta_capture::{CaptureRequest, Capturer, RuntimeError, blob::BlobStore, ingest};
use ragatta_core::*;
use ragatta_sysmon::Monitor;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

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
            DispatchError::Rejected(ReconcileError::NoActiveScene) => Self::new(409, "noActiveScene", "load a scene first"),
            DispatchError::Rejected(r) => {
                let status = match r {
                    ReconcileError::UnknownAsset(_)
                    | ReconcileError::UnknownScene(_)
                    | ReconcileError::UnknownPlacement(_)
                    | ReconcileError::UnknownGroup(_)
                    | ReconcileError::UnknownCut(_) => 404,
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
            RuntimeError::UnsupportedPass(_) | RuntimeError::InvalidSize(..) | RuntimeError::NoActiveScene | RuntimeError::MaskCollision(..) => 400,
            _ => 500,
        };
        Self::new(status, "capture", e.to_string())
    }
}

mod actions;
mod assembly;
mod authoring;
mod beats;
mod canonical;
mod capture;
mod cuts;
mod export;
mod facing;
mod frame;
mod framing;
mod groups;
mod pose_sheet;
mod poses;
mod scene;
mod sessions;
mod sheet;
pub use actions::UpsertActionReq;
pub use assembly::{SetAssemblyChoiceReq, SetLicenseAllowlistReq};
pub use authoring::*;
pub use canonical::{CheckCanonicalFkReq, ImportCanonicalClipReq, RebakeCharacterReq, SetPlacementAssetReq, UpsertCanonicalPoseReq};
pub use capture::CaptureStillReq;
pub(crate) use capture::Shot;
pub use cuts::{BulkCutOverrideReq, OverrideField, SetCutOverrideReq};
pub use facing::{FaceCameraReq, FacePlacementReq, FaceScope};
pub use frame::FrameReportReq;
pub use framing::{FrameCutReq, FrameTarget};
pub use groups::{RemoveGroupReq, RemovePlacementsReq, UpsertGroupReq};
pub use pose_sheet::PoseTestSheetReq;
pub use poses::UpsertPoseReq;
pub use scene::InspectSceneReq;
pub use sessions::{DuplicateSessionReq, SessionReq};
pub use sheet::ContactSheetReq;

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
    /// Attribution supplied by the library/source author.
    pub attribution: Option<Attribution>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LoadSceneReq {
    /// Server-local path to a scene.json manifest.
    pub path: Option<String>,
    /// Inline scene manifest (camelCase, see docs/schemas/scene-manifest.example.json).
    pub scene: Option<Value>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct InspectAssetReq {
    /// Desired real-world height in metres. Inspection only recommends a scale.
    pub target_height_m: Option<f32>,
    pub asset_id: Option<String>,
    /// Server-local glTF path, when inspecting an asset before import.
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SnapToGroundReq {
    pub id: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct OpenSessionReq {
    pub name: String,
    /// Reject unresolved library IDs, model files or glTF side files before switching sessions.
    #[serde(default)]
    pub strict: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SaveSessionReq {
    pub name: String,
    /// Revision returned by `list_sessions`, `open_session` or `save_session`.
    pub revision: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ExportSceneReq {
    /// New relative directory below the configured output directory.
    pub out_dir: Option<String>,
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

fn rotate_xyz(v: [f32; 3], r: [f32; 3]) -> [f32; 3] {
    let ((sa, ca), (sb, cb), (sc, cc)) = (r[0].sin_cos(), r[1].sin_cos(), r[2].sin_cos());
    let m = [[cb * cc, -cb * sc, sb], [sa * sb * cc + ca * sc, -sa * sb * sc + ca * cc, -sa * cb], [-ca * sb * cc + sa * sc, ca * sb * sc + sa * cc, ca * cb]];
    std::array::from_fn(|i| (0..3).map(|j| m[i][j] * v[j]).sum())
}

impl From<TransformReq> for Transform3D {
    fn from(t: TransformReq) -> Self {
        Self { pos: t.pos, rot: t.rot, scale: t.scale }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetCharacterReq {
    /// Null detaches the identity, retaining the base asset.
    pub character_id: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddPlacementReq {
    pub character_id: Option<String>,
    pub id: String,
    pub asset_id: String,
    pub name: Option<String>,
    pub transform: Option<TransformReq>,
    pub pose_or_anim: Option<String>,
    #[serde(default)]
    pub material_overrides: BTreeMap<String, String>,
    /// Morph target weights `{ name: weight }` applied to base and rebound garment meshes.
    #[serde(default)]
    pub morph_weights: BTreeMap<String, f32>,
    /// Seeded joint offsets layered on the pose or clip: `{ seed, maxDeg, joints }` (degrees, canonical bone names).
    pub pose_variation: Option<PoseVariation>,
}

/// Keeps an explicit `null` apart from an omitted field: omitted is `None`, `null` is `Some(None)`.
pub(crate) fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct UpdatePlacementReq {
    pub transform: Option<TransformReq>,
    pub pose_or_anim: Option<String>,
    /// Finite seconds, wrapped at clip duration. Omit pose_or_anim to seek the current base clip.
    pub anim_time_sec: Option<f32>,
    pub visible: Option<bool>,
    #[serde(default)]
    pub material_overrides: BTreeMap<String, String>,
    /// Replace the placement's morph target weights `{ name: weight }`; `{}` clears them. Omitted: unchanged.
    pub morph_weights: Option<BTreeMap<String, f32>>,
    /// Set the seeded pose variation `{ seed, maxDeg, joints }`, or `null` to clear it. Omitted: unchanged.
    #[serde(default, deserialize_with = "present")]
    pub pose_variation: Option<Option<PoseVariation>>,
    /// Replace the placements attached to this one's joints: `[{ joint, placementId, offsetM?, rotDeg? }]`; `[]` removes them.
    pub sockets: Option<Vec<Socket>>,
    /// `{ target: [x,y,z] | "placement:bone", joints? (default ["neck","head"]), weight? (0..=1, default 1) }`, or `null` to clear.
    #[serde(default, deserialize_with = "present")]
    pub look_at: Option<Option<LookAt>>,
    /// `{ joint, target: [x,y,z] | "placement:bone", axis? (+X..-Z, default +Y) }`, or `null` to clear.
    #[serde(default, deserialize_with = "present")]
    pub aim_at: Option<Option<AimAt>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlacementUpdateReq {
    pub id: String,
    #[serde(flatten)]
    pub update: UpdatePlacementReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdatePlacementsReq {
    pub updates: Vec<PlacementUpdateReq>,
}

fn placement_patch_diffs(state: &AppState, scene_id: &str, id: &str, r: UpdatePlacementReq) -> Result<Vec<Diff>, ApiError> {
    let scene = state.scenes.get(scene_id).ok_or_else(|| rejected(ReconcileError::UnknownScene(scene_id.to_owned())))?;
    let placement = scene.placements.get(id).ok_or_else(|| rejected(ReconcileError::UnknownPlacement(id.to_owned())))?;
    let mut diffs = Vec::new();
    if let Some(t) = r.transform {
        diffs.push(Diff::UpdateTransform { scene_id: scene_id.to_owned(), placement_id: id.to_owned(), transform: t.into() });
    }
    let mut selection = r.pose_or_anim.clone();
    if let Some(seconds) = r.anim_time_sec {
        if !seconds.is_finite() {
            return Err(ApiError::bad("anim_time_sec must be finite seconds"));
        }
        let asset = state.library.get(&placement.asset_id).ok_or_else(|| rejected(ReconcileError::UnknownAsset(placement.asset_id.clone())))?;
        selection = selection.or_else(|| placement.pose_or_anim.clone());
        if !selection.as_ref().is_some_and(|name| scene.plays_clip(asset, name)) {
            return Err(ApiError::bad(format!(
                "anim_time_sec requires a playing clip on placement `{id}`. Set pose_or_anim to a clip or an unfrozen clip pose."
            )));
        }
    }
    if let Some(pose_or_anim) = selection {
        diffs.push(Diff::SetPose { scene_id: scene_id.to_owned(), placement_id: id.to_owned(), pose_or_anim, anim_time_sec: r.anim_time_sec });
    }
    if let Some(visible) = r.visible {
        diffs.push(Diff::SetVisible { scene_id: scene_id.to_owned(), placement_id: id.to_owned(), visible });
    }
    if let Some(variation) = r.pose_variation {
        diffs.push(Diff::SetPoseVariation { scene_id: scene_id.to_owned(), placement_id: id.to_owned(), variation });
    }
    if r.sockets.is_some() || r.look_at.is_some() || r.aim_at.is_some() {
        // Omitted fields keep their value; references and cycles are checked by `reconcile`.
        diffs.push(Diff::SetRigging {
            scene_id: scene_id.to_owned(),
            placement_id: id.to_owned(),
            sockets: r.sockets.unwrap_or_else(|| placement.sockets.clone()),
            look_at: r.look_at.unwrap_or_else(|| placement.look_at.clone()),
            aim_at: r.aim_at.unwrap_or_else(|| placement.aim_at.clone()),
            contacts: placement.contacts.clone(),
        });
    }
    for (slot, value) in r.material_overrides {
        diffs.push(Diff::SetMaterialOverride { scene_id: scene_id.to_owned(), placement_id: id.to_owned(), slot, value });
    }
    if let Some(weights) = r.morph_weights {
        diffs.push(Diff::SetMorphWeights { scene_id: scene_id.to_owned(), placement_id: id.to_owned(), weights });
    }
    Ok(diffs)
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

#[derive(JsonSchema)]
#[schemars(rename_all = "lowercase")]
#[allow(dead_code, reason = "schema for the documented short pass names, legacy aliases still parse")]
enum PhotoPass {
    Pbr,
    Cel,
    Depth,
    Mask,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct CapturePhotoReq {
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// pbr | cel | depth | mask (default: the active render pass)
    #[schemars(with = "Option<PhotoPass>")]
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
    sessions: ragatta_session::SessionStore,
    /// Autosave and outside-change watch of the session last opened, created or saved; `None` after a scene is loaded by path.
    sync: Mutex<Option<sessions::Attached>>,
    /// Serializes scene mutations with session flushes, switches and reloads.
    transition: Mutex<()>,
    /// Protect writes through preview readback and contact sheet assembly.
    capture_write: Mutex<()>,
    /// Operation statuses for scene load, capture, session reload, and agent edits (F-025).
    statuses: Mutex<ragatta_core::OperationStatusMap>,
}

impl Service {
    pub fn new(engine: impl Capturer + 'static, out_dir: PathBuf, blob_dir: PathBuf) -> std::io::Result<Self> {
        let blobs = BlobStore::open(blob_dir)?;
        let compiler = blobs.clone();
        Ok(Self {
            bus: DiffBus::new(AppState::default()).with_preparer(move |s| ragatta_capture::character::prepare(s, &compiler)),
            engine: Box::new(engine),
            monitor: Monitor::spawn_default(),
            blobs,
            out_dir,
            sessions: ragatta_session::SessionStore::new(ragatta_session::DEFAULT_DIR),
            sync: Mutex::new(None),
            transition: Mutex::new(()),
            capture_write: Mutex::new(()),
            statuses: Mutex::new(ragatta_core::OperationStatusMap::new()),
        })
    }

    pub fn operation_statuses(&self) -> ragatta_core::OperationStatusMap {
        self.statuses.lock().unwrap().clone()
    }

    pub fn with_sessions_dir(mut self, dir: PathBuf) -> Self {
        self.sessions = ragatta_session::SessionStore::new(dir);
        self
    }

    pub fn shutdown(&self) {
        // The last second of edits is still inside the autosave debounce.
        let _transition = self.transition.lock().unwrap();
        if let Err(e) = self.flush_locked() {
            eprintln!("ragatta-api: {}", e.body);
        }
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
        let _transition = self.transition.lock().unwrap();
        self.dispatch_locked(diff)
    }

    /// Builds the Diff from the state under the bus lock (see `DiffBus::dispatch_with`).
    pub fn dispatch_with(&self, build: impl FnOnce(&AppState) -> Result<Diff, ReconcileError>) -> Result<Vec<SideEffect>, ApiError> {
        let _transition = self.transition.lock().unwrap();
        self.track_edit(|| self.bus.dispatch_with(build, &self.snapshot()))
    }

    /// Applies a Diff while the caller holds the transition lock.
    fn dispatch_locked(&self, mut diff: Diff) -> Result<Vec<SideEffect>, ApiError> {
        self.track_edit(|| {
            if let Diff::ImportAsset { asset } = &mut diff {
                hydrate_asset_nodes(asset);
            }
            self.bus.dispatch(diff, &self.snapshot())
        })
    }

    fn track_edit(&self, run: impl FnOnce() -> Result<Vec<SideEffect>, DispatchError>) -> Result<Vec<SideEffect>, ApiError> {
        self.statuses.lock().unwrap().set(OperationKind::AgentEdit, OperationStatus::InProgress { progress: 0.0 });
        let res = run();
        let status = match &res {
            Ok(_) => ragatta_core::OperationStatus::Completed,
            Err(e) => ragatta_core::OperationStatus::Failed { message: e.to_string() },
        };
        self.statuses.lock().unwrap().set(ragatta_core::OperationKind::AgentEdit, status);
        Ok(res?)
    }

    pub fn upsert_character(&self, character: CharacterDef) -> ApiResult {
        self.dispatch(Diff::UpsertCharacter { character: character.clone() })?;
        Ok(json!({"character":character}))
    }
    pub fn list_characters(&self) -> ApiResult {
        let state = self.bus.state();
        let mut all = state.characters.clone();
        if let Some(scene) = state.active_scene() {
            all.extend(scene.character_overrides.clone());
        }
        Ok(json!({"characters":all}))
    }
    pub fn set_placement_character(&self, id: String, r: SetCharacterReq) -> ApiResult {
        self.dispatch_with(|state| {
            Ok(Diff::SetPlacementCharacter {
                scene_id: state.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?,
                placement_id: id.clone(),
                character_id: r.character_id.clone(),
            })
        })?;
        Ok(json!({"placementId":id,"characterId":r.character_id}))
    }

    pub fn list_assets(&self) -> ApiResult {
        Ok(json!({ "assets": self.bus.state().library.into_values().collect::<Vec<_>>() }))
    }

    pub fn import_asset(&self, r: ImportAssetReq) -> ApiResult {
        let mut asset = ingest::asset_from_gltf_selecting(Path::new(&r.path), &self.blobs, r.source_node.as_deref()).map_err(|e| match e {
            ingest::IngestError::Invalid(m) => ApiError::bad(m),
            ingest::IngestError::Io(m) => ApiError::new(500, "io", m),
        })?;
        if let Some(k) = r.kind.as_deref() {
            asset.kind = parse_enum("kind", k)?;
        }
        asset.id = r.id.unwrap_or(asset.id);
        asset.name = r.name.unwrap_or(asset.name);
        asset.source_node = r.source_node;
        asset.unit_scale = r.unit_scale.unwrap_or(1.0);
        asset.attribution = r.attribution;
        ragatta_capture::character::profile_asset(&mut asset).map_err(ApiError::bad)?;
        self.dispatch(Diff::ImportAsset { asset: asset.clone() })?;
        Ok(json!({ "asset": asset }))
    }

    pub fn inspect_asset(&self, r: InspectAssetReq) -> ApiResult {
        if r.target_height_m.is_some_and(|h| !h.is_finite() || h <= 0.0) {
            return Err(ApiError::bad("target_height_m must be finite and positive"));
        }
        let (inspection, attribution, asset_id, selected_node, unit_scale) = match (r.asset_id, r.path) {
            (Some(id), None) => {
                let state = self.bus.state();
                let asset = state.library.get(&id).ok_or_else(|| ApiError::new(404, "notFound", format!("no asset `{id}`")))?;
                let mut inspection = if asset.nodes.is_empty() && asset.bounds.is_none() {
                    if asset.source_uri.starts_with("builtin:") {
                        return Err(ApiError::bad("built-in assets have no glTF metadata"));
                    }
                    ingest::inspect_gltf(Path::new(&asset.source_uri)).map_err(|e| ApiError::bad(e.to_string()))?
                } else {
                    ingest::GltfInspection {
                        nodes: asset.nodes.clone(),
                        bounds: asset.bounds.clone(),
                        clips: asset.clips.clone(),
                        clip_durations_sec: asset.clip_durations_sec.clone(),
                        morph_targets: asset.morph_targets.clone(),
                        forward_axis: asset.forward_axis,
                    }
                };
                // Morph metadata was added after node metadata; older library entries may have nodes
                // populated while still missing the morph target names.
                if inspection.morph_targets.is_empty() && !asset.source_uri.starts_with("builtin:") {
                    inspection.morph_targets = ingest::inspect_gltf(Path::new(&asset.source_uri)).map_err(|e| ApiError::bad(e.to_string()))?.morph_targets;
                }
                (inspection, asset.attribution.clone(), Some(id), asset.source_node.clone(), Some(asset.unit_scale))
            }
            (None, Some(path)) => (ingest::inspect_gltf(Path::new(&path)).map_err(|e| ApiError::bad(e.to_string()))?, None, None, None, None),
            _ => return Err(ApiError::bad("pass exactly one of `asset_id` or `path`")),
        };
        let bounds = match selected_node.as_ref() {
            Some(name) => inspection.nodes.iter().find(|node| node.name == *name && node.selectable).and_then(|node| node.bounds.clone()),
            None => inspection.bounds,
        };
        let height = bounds.as_ref().map(|b| b.max[1] - b.min[1]);
        let height_m = height.zip(unit_scale).map(|(h, scale)| h * scale);
        let bounds_known = bounds.is_some();
        let bind_pose_warning = bounds.as_ref().and_then(|b| {
            let dx = b.max[0] - b.min[0];
            let dy = b.max[1] - b.min[1];
            let dz = b.max[2] - b.min[2];
            (!inspection.clips.is_empty() && dy > 0.0 && dy < 0.5 * dx.max(dz)).then_some("bindPoseAppearsHorizontal")
        });
        let forward_axis_known = inspection.forward_axis.is_some();
        let selectable_nodes: Vec<_> = inspection.nodes.iter().filter(|node| node.selectable).map(|node| &node.name).collect();
        let clips_without_duration: Vec<_> = inspection.clips.iter().filter(|name| !inspection.clip_durations_sec.contains_key(*name)).collect();
        let mut report = json!({
            "assetId": asset_id,
            "nodes": inspection.nodes,
            "selectableNodes": selectable_nodes,
            "bounds": bounds,
            "boundsPose": "bindPose",
            "height": height,
            "heightMeters": height_m,
            "unitScale": unit_scale,
            "boundsKnown": bounds_known,
            "boundsStatus": if bounds_known { "known" } else { "positionBoundsUnavailable" },
            "forwardAxis": inspection.forward_axis,
            "forwardAxisKnown": forward_axis_known,
            "forwardAxisStatus": if forward_axis_known { "known" } else { "notProvidedByGltfMetadata" },
            "clips": inspection.clips,
            "clipDurationsSec": inspection.clip_durations_sec,
            "clipsWithoutDuration": clips_without_duration,
            "morphTargets": inspection.morph_targets,
            "attribution": attribution
        });
        if let Some(warning) = bind_pose_warning {
            report["bindPoseWarning"] = json!(warning);
        }
        if let Some(target) = r.target_height_m {
            let scale = height.filter(|h| *h > 0.0).map(|h| target / h).filter(|s| s.is_finite() && *s > 0.0);
            let placement_scale = scale.zip(unit_scale).filter(|(_, u)| *u > 0.0).map(|(s, u)| s / u);
            report["recommendedUnitScale"] = json!(scale);
            report["recommendedScaleTarget"] = json!("assetUnitScale");
            report["recommendedPlacementScale"] = json!(placement_scale);
        }
        Ok(report)
    }

    pub fn snap_to_ground(&self, r: SnapToGroundReq) -> ApiResult {
        let _transition = self.transition.lock().unwrap();
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        let placement = scene.placements.get(&r.id).ok_or_else(|| rejected(ReconcileError::UnknownPlacement(r.id.clone())))?;
        let asset = state.library.get(&placement.asset_id).ok_or_else(|| rejected(ReconcileError::UnknownAsset(placement.asset_id.clone())))?;
        let world = scene.world_transform(&r.id).ok_or_else(|| rejected(ReconcileError::UnknownPlacement(r.id.clone())))?;
        if state.compiled.contains_key(&r.id) || asset.rig_profile.is_some() || !placement.morph_weights.is_empty() {
            let mut probe = state.clone();
            probe.active_cut_id = None;
            let target = probe.scenes.get_mut(&scene.id).ok_or(ReconcileError::NoActiveScene).map_err(rejected)?;
            // Match observation IDs to the placement keys, even in older scenes with stale IDs.
            for (key, p) in &mut target.placements {
                p.id.clone_from(key);
                if key == &r.id {
                    p.visible = true;
                }
            }
            if let Some(group) = placement.group.as_ref().and_then(|id| target.groups.get_mut(id)) {
                group.visible = true;
            }
            let min = self
                .engine
                .observe(probe, 64, 64)?
                .into_iter()
                .find(|o| o.id == r.id)
                .and_then(|o| o.landmarks?.get("mesh.min").copied().flatten())
                .ok_or_else(|| ApiError::new(422, "boundsUnavailable", "no visible evaluated mesh"))?;
            return self.ground(scene, &r.id, world, min[1], None);
        }
        let node_bounds;
        let mut bounds_warning = None;
        let bounds = if let Some(node_name) = &asset.source_node {
            node_bounds = if asset.nodes.is_empty() {
                ingest::inspect_gltf(Path::new(&asset.source_uri))
                    .map_err(|e| ApiError::bad(e.to_string()))?
                    .nodes
                    .into_iter()
                    .find(|node| node.name == *node_name && node.selectable)
                    .and_then(|node| node.grounding_bounds.or(node.bounds))
            } else {
                let inspected = asset.nodes.iter().find(|node| node.name == *node_name && node.selectable);
                if let Some(bounds) = inspected.and_then(|node| node.grounding_bounds.clone()) {
                    Some(bounds)
                } else if asset.source_uri.starts_with("builtin:") {
                    inspected.and_then(|node| node.bounds.clone())
                } else {
                    match ingest::inspect_gltf(Path::new(&asset.source_uri)) {
                        Ok(fresh) => {
                            let fresh_bounds = fresh
                                .nodes
                                .into_iter()
                                .find(|node| node.name == *node_name && node.selectable)
                                .and_then(|node| node.grounding_bounds.or(node.bounds));
                            if fresh_bounds.is_some() {
                                fresh_bounds
                            } else if let Some(bounds) = inspected.and_then(|node| node.bounds.clone()) {
                                let warning = format!("could not re-inspect selected node `{node_name}`; using stored node bounds");
                                self.bus.log.push("warn", "ground snap used stored bounds", json!({"assetId": asset.id, "warning": warning}));
                                bounds_warning = Some(warning);
                                Some(bounds)
                            } else {
                                None
                            }
                        }
                        Err(error) => {
                            if let Some(bounds) = inspected.and_then(|node| node.bounds.clone()) {
                                let warning = format!("could not inspect `{}`: {error}; using stored node bounds", asset.source_uri);
                                self.bus.log.push("warn", "ground snap used stored bounds", json!({"assetId": asset.id, "warning": warning}));
                                bounds_warning = Some(warning);
                                Some(bounds)
                            } else {
                                return Err(ApiError::bad(error.to_string()));
                            }
                        }
                    }
                }
            };
            node_bounds.as_ref()
        } else if let Some(bounds) = &asset.bounds {
            Some(bounds)
        } else if !asset.source_uri.starts_with("builtin:") {
            node_bounds = ingest::inspect_gltf(Path::new(&asset.source_uri)).map_err(|e| ApiError::bad(e.to_string()))?.bounds;
            node_bounds.as_ref()
        } else {
            None
        }
        .ok_or_else(|| ApiError::new(422, "boundsUnavailable", format!("asset `{}` has no usable glTF position bounds", asset.id)))?;

        let mut lowest = f32::INFINITY;
        for x in [bounds.min[0], bounds.max[0]] {
            for y in [bounds.min[1], bounds.max[1]] {
                for z in [bounds.min[2], bounds.max[2]] {
                    let local = [
                        (x * asset.unit_scale - asset.pivot[0]) * world.scale[0],
                        (y * asset.unit_scale - asset.pivot[1]) * world.scale[1],
                        (z * asset.unit_scale - asset.pivot[2]) * world.scale[2],
                    ];
                    lowest = lowest.min(world.pos[1] + rotate_xyz(local, world.rot)[1]);
                }
            }
        }
        self.ground(scene, &r.id, world, lowest, bounds_warning)
    }

    fn ground(&self, scene: &SceneDoc, key: &str, world: Transform3D, lowest: f32, bounds_warning: Option<String>) -> ApiResult {
        if !lowest.is_finite() {
            return Err(ApiError::bad("asset bounds and placement transform must be finite"));
        }
        let mut grounded = world;
        grounded.pos[1] -= lowest;
        let local =
            scene.placements[key].group.as_ref().and_then(|id| scene.groups.get(id)).map_or(grounded.clone(), |group| group.transform.local_of(&grounded));
        self.dispatch_locked(Diff::UpdateTransform { scene_id: scene.id.clone(), placement_id: key.to_owned(), transform: local.clone() })?;
        Ok(json!({"placementId": key, "transform": local, "groundOffsetY": -lowest, "boundsWarning": bounds_warning}))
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
            "effectiveLights": s.active_scene().map(|scene| scene.effective_lights(s.active_cut(), s.active_anchor)),
        }))
    }

    pub fn load_scene(&self, r: LoadSceneReq) -> ApiResult {
        let scene: SceneDoc = match (r.path, r.scene) {
            (Some(p), None) => load_scene_file(Path::new(&p)).map_err(|e| ApiError::bad(e.to_string()))?,
            (None, Some(v)) => serde_json::from_value(v).map_err(|e| ApiError::bad(format!("invalid scene: {e}")))?,
            _ => return Err(ApiError::bad("pass exactly one of `path` or `scene`")),
        };
        let _transition = self.transition.lock().unwrap();
        self.flush_locked()?;
        let loaded = self.load_scene_doc_locked(scene)?;
        // An unrelated scene must never be autosaved over the session it replaced.
        self.detach_session();
        Ok(loaded)
    }

    /// The caller holds the transition lock across the flush, load and attachment update.
    fn load_scene_doc_locked(&self, scene: SceneDoc) -> ApiResult {
        let id = scene.id.clone();
        let unresolved = self.unresolved_dependencies(&scene);
        let missing: Vec<String> =
            unresolved.iter().filter(|item| item["reason"] == "missingAsset").filter_map(|item| item["assetId"].as_str().map(str::to_owned)).collect();
        self.dispatch_locked(Diff::LoadScene { scene })?;
        let selected_cut_id = self.bus.state().active_cut_id;
        Ok(json!({ "sceneId": id, "missingAssets": missing, "unresolvedDependencies": unresolved, "selectedCutId": selected_cut_id }))
    }

    pub(super) fn unresolved_dependencies(&self, scene: &SceneDoc) -> Vec<Value> {
        let state = self.bus.state();
        let mut used = std::collections::BTreeMap::<String, ()>::new();
        for placement in scene.placements.values() {
            used.insert(placement.asset_id.clone(), ());
        }
        let mut unresolved = Vec::new();
        let mut checked = std::collections::BTreeSet::new();
        for source in scene.placements.values() {
            let mut p = source.clone();
            state.apply_character(scene, &mut p);
            let Some(assembly) = state.library.get(&p.asset_id).and_then(|a| scene.assembly(a)) else { continue };
            for slot in assembly.slots.keys() {
                let Some((variant, ragatta_core::assembly::Component::Skin { source_uri, .. })) = assembly.worn(slot, &p.assembly_choices) else { continue };
                if !checked.insert((p.asset_id.clone(), slot, variant)) {
                    continue;
                }
                let issue = |reason: &str, path: &Path| json!({"assetId":p.asset_id,"slot":slot,"variant":variant,"reason":reason,"path":path});
                let path = Path::new(source_uri);
                if !path.is_file() {
                    unresolved.push(issue("missingGarmentFile", path));
                    continue;
                }
                match ingest::gltf_dependency_paths(path) {
                    Ok(paths) => unresolved.extend(paths.iter().filter(|p| !p.is_file()).map(|p| issue("missingGltfDependency", p))),
                    Err(_) => unresolved.push(issue("invalidGltfDependencies", path)),
                }
            }
        }
        for asset_id in used.keys() {
            let Some(asset) = state.library.get(asset_id) else {
                unresolved.push(json!({"assetId": asset_id, "reason": "missingAsset"}));
                continue;
            };
            if asset.source_uri.starts_with("builtin:") {
                continue;
            }
            let path = Path::new(&asset.source_uri);
            if !path.is_file() {
                unresolved.push(json!({"assetId": asset_id, "reason": "missingModelFile", "path": asset.source_uri}));
                continue;
            }
            if let Ok(paths) = ingest::gltf_dependency_paths(path) {
                for dependency in paths.into_iter().filter(|path| !path.is_file()) {
                    unresolved.push(json!({"assetId": asset_id, "reason": "missingGltfDependency", "path": dependency}));
                }
            } else {
                unresolved.push(json!({"assetId": asset_id, "reason": "invalidGltfDependencies", "path": asset.source_uri}));
            }
        }
        unresolved
    }

    pub fn add_placement(&self, r: AddPlacementReq) -> ApiResult {
        let placement = Placement {
            character_id: r.character_id,
            name: r.name.unwrap_or_else(|| r.id.clone()),
            id: r.id,
            asset_id: r.asset_id,
            transform: r.transform.map(Into::into).unwrap_or_default(),
            pose_or_anim: r.pose_or_anim,
            anim_time_sec: None,
            visible: true,
            material_overrides: r.material_overrides,
            assembly_choices: Default::default(),
            morph_weights: r.morph_weights,
            active_tags: vec![],
            group: None,
            pose_variation: r.pose_variation,
            sockets: vec![],
            look_at: None,
            aim_at: None,
            contacts: vec![],
        };
        let effects = self.dispatch_with(|state| {
            let scene_id = state.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            Ok(Diff::AddPlacement { scene_id, placement: placement.clone() })
        })?;
        Ok(json!({ "placement": placement, "effects": effects }))
    }

    pub fn update_placement(&self, id: String, r: UpdatePlacementReq) -> ApiResult {
        let _transition = self.transition.lock().unwrap();
        let state = self.bus.state();
        let scene = state.active_scene().ok_or(DispatchError::Rejected(ReconcileError::NoActiveScene))?;
        let scene_id = scene.id.clone();
        let diffs = placement_patch_diffs(&state, &scene_id, &id, r)?;
        // All fields apply together or not at all, as one undo step; an empty patch is a no-op.
        if !diffs.is_empty() {
            self.dispatch_locked(Diff::Batch { diffs })?;
        }
        let s = self.bus.state();
        Ok(json!({ "placement": s.scenes[&scene_id].placements.get(&id) }))
    }

    /// Apply typed updates to several placements atomically, recording a single history entry.
    pub fn update_placements(&self, r: UpdatePlacementsReq) -> ApiResult {
        if r.updates.is_empty() {
            return Err(ApiError::bad("updates must contain at least one placement patch"));
        }
        let _transition = self.transition.lock().unwrap();
        let state = self.bus.state();
        let scene = state.active_scene().ok_or(DispatchError::Rejected(ReconcileError::NoActiveScene))?;
        let scene_id = scene.id.clone();
        let mut ids = Vec::with_capacity(r.updates.len());
        let mut seen = std::collections::HashSet::new();
        let mut diffs = Vec::new();
        for update in r.updates {
            if !seen.insert(update.id.clone()) {
                return Err(ApiError::bad(format!("placement `{}` appears more than once in updates", update.id)));
            }
            ids.push(update.id.clone());
            diffs.extend(placement_patch_diffs(&state, &scene_id, &update.id, update.update)?);
        }
        if !diffs.is_empty() {
            self.dispatch_locked(Diff::Batch { diffs })?;
        }
        let updated = self.bus.state();
        let scene = updated.scenes.get(&scene_id).expect("active scene remains present");
        let placements: Vec<_> = ids.iter().map(|id| scene.placements.get(id).expect("validated placement remains present")).collect();
        Ok(json!({ "placements": placements }))
    }

    pub fn remove_placement(&self, id: String) -> ApiResult {
        self.dispatch_with(|state| {
            let scene_id = state.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            Ok(Diff::RemovePlacement { scene_id, placement_id: id.clone() })
        })?;
        Ok(json!({ "removed": id }))
    }

    pub fn set_camera(&self, r: SetCameraReq) -> ApiResult {
        let pass = r.render_pass.as_deref().map(|p| parse_enum::<RenderPassMode>("render_pass", p)).transpose()?;
        let _transition = self.transition.lock().unwrap();
        let mut camera = self.bus.state().active_camera;
        camera.pos = r.pos;
        camera.target = r.target;
        camera.focal_length_mm = r.focal_length_mm.unwrap_or(camera.focal_length_mm);
        camera.roll_deg = r.roll_deg.unwrap_or(camera.roll_deg);
        camera.sensor_height_mm = r.sensor_height_mm.unwrap_or(camera.sensor_height_mm);
        let move_camera = Diff::SetActiveCamera { camera: camera.clone() };
        self.dispatch_locked(match pass {
            Some(pass) => Diff::Batch { diffs: vec![move_camera, Diff::SetRenderPass { pass }] },
            None => move_camera,
        })?;
        Ok(json!({ "camera": camera, "verticalFovDeg": camera.vertical_fov_rad().to_degrees(), "renderPass": self.bus.state().render_pass }))
    }

    pub fn switch_cut(&self, id: String, r: CutAnchorReq) -> ApiResult {
        self.dispatch(Diff::SwitchCut { cut_id: id.clone(), anchor: anchor(&r.anchor)?, hard_cut: true })?;
        Ok(json!({ "activeCutId": id, "camera": self.bus.state().active_camera }))
    }

    pub fn save_camera_to_cut(&self, id: String, r: CutAnchorReq) -> ApiResult {
        let a = anchor(&r.anchor)?;
        self.dispatch(Diff::SaveCameraToCut { cut_id: id.clone(), anchor: a })?;
        Ok(json!({ "cutId": id, "anchor": a, "camera": self.bus.state().active_camera, "warnings": self.anchor_follow_warnings(&id, a) }))
    }

    /// `cameraFollowOverridesCamera` for an anchor whose camera was just edited.
    fn anchor_follow_warnings(&self, cut_id: &str, anchor: CutAnchorMode) -> Vec<Value> {
        let state = self.bus.state();
        let Some(scene) = state.active_scene() else { return vec![] };
        scene.cuts.iter().find(|c| c.id == cut_id).map_or_else(Vec::new, |c| beats::ref_warnings(scene, c, Some(anchor)))
    }

    /// Output paths are confined to `out_dir` (agents must not write arbitrary files).
    fn resolve_out(&self, rel: Option<String>) -> Result<PathBuf, ApiError> {
        let rel = rel.unwrap_or_else(|| format!("capture-{}.png", self.bus.log.snapshot().last().map_or(0, |e| e.seq)));
        let p = Path::new(&rel);
        if !rel.ends_with(".png") || rel.contains('\0') || p.extension().and_then(|e| e.to_str()) != Some("png") {
            return Err(ApiError::bad("out_path must be a relative .png path without `..`"));
        }
        let parent = p.parent().unwrap_or(Path::new(""));
        let file = p.file_name().ok_or_else(|| ApiError::bad("missing file name"))?;
        let dir = self.output_directory(parent)?;
        let dest = dir.join(file);
        Self::check_destination(&dest)?;
        Ok(dest)
    }

    // Inspect each existing component below the operator-selected root, including dangling links.
    fn output_directory(&self, rel: &Path) -> Result<PathBuf, ApiError> {
        if rel.as_os_str().as_encoded_bytes().contains(&0) {
            return Err(ApiError::bad("NUL in output path"));
        }
        let mut path = self.out_dir.clone();
        for c in rel.components() {
            match c {
                Component::CurDir => continue,
                Component::Normal(name) => path.push(name),
                _ => return Err(ApiError::bad("output path must be relative without `..`")),
            }
            Self::check_path_kind(&path, std::fs::Metadata::is_dir, "expected an output directory")?;
        }
        Ok(path)
    }

    fn check_destination(path: &Path) -> Result<(), ApiError> {
        Self::check_path_kind(path, std::fs::Metadata::is_file, "expected a regular output file")
    }

    fn check_path_kind(path: &Path, allowed: fn(&std::fs::Metadata) -> bool, message: &str) -> Result<(), ApiError> {
        match path.symlink_metadata() {
            Ok(m) if !allowed(&m) => Err(ApiError::bad(message)),
            Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => Err(ApiError::bad("invalid parent directory")),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(ApiError::new(500, "capture", e.to_string())),
            _ => Ok(()),
        }
    }

    fn valid_cut_filename(id: &str) -> bool {
        Path::new(id).file_name() == Some(id.as_ref()) && !id.contains(['\\', '\0'])
    }

    /// Blocking: renders every requested frame in order through the warm engine and logs per-frame progress.
    pub fn render_sequence(&self, r: RenderSequenceReq) -> ApiResult {
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        if !Self::valid_cut_filename(&r.cut_id) {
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
        let dir = self.output_directory(Path::new(&rel))?;
        let filename = |frame: u32, pass: RenderPassMode| dir.join(format!("{}-{frame:05}-{}.png", r.cut_id, pass.tag()));
        for frame in first..=last {
            for &pass in &passes {
                Self::check_destination(&filename(frame, pass))?;
            }
        }
        let (w, h) = (r.width.unwrap_or(scene.render_width), r.height.unwrap_or(scene.render_height));
        let mut results = Vec::new();
        for frame in first..=last {
            let at = state_at(&state, &r.cut_id, frame).map_err(rejected)?;
            for &pass in &passes {
                let out_path = filename(frame, pass);
                let _guard = self.capture_write.lock().unwrap();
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

fn hydrate_asset_nodes(asset: &mut AssetDef) {
    if !asset.nodes.is_empty() || asset.source_uri.starts_with("builtin:") {
        return;
    }
    let path = Path::new(&asset.source_uri);
    if path.is_file()
        && let Ok(inspection) = ingest::inspect_gltf(path)
    {
        asset.nodes = inspection.nodes;
        if asset.bounds.is_none() {
            asset.bounds = inspection.bounds;
        }
        if asset.morph_targets.is_empty() {
            asset.morph_targets = inspection.morph_targets;
        }
    }
}
