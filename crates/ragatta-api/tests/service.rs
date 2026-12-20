//! `Service` against a fake `Capturer`: no Bevy, no GPU, no glTF assets.

use ragatta_api::service::{
    AddPlacementReq, CapturePhotoReq, CloneCutReq, CutAnchorReq, ExportSceneReq, ImportAssetReq, InspectAssetReq, InspectSceneReq, LoadSceneReq, PatchCutReq,
    RemoveGroupReq, RemovePlacementsReq, RenderSequenceReq, Service, SetCutOverrideReq, SnapToGroundReq, UpdatePlacementReq, UpsertGroupReq,
};
use ragatta_capture::{CaptureRequest, CaptureResult, Capturer, RuntimeError};
use ragatta_core::{AppState, Diff};
use serde_json::json;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Fake {
    seen: Arc<Mutex<Vec<CaptureRequest>>>,
    /// Camera x of every captured state, in call order.
    camera_x: Arc<Mutex<Vec<f32>>>,
    sheet_states: Option<Arc<Mutex<Vec<AppState>>>>,
    fail_with_unsupported: bool,
    gpu_mb: Option<(u64, u64)>,
}

impl Capturer for Fake {
    fn capture(&self, state: AppState, req: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        if self.fail_with_unsupported {
            return Err(RuntimeError::UnsupportedPass(req.pass));
        }
        self.seen.lock().unwrap().push(req.clone());
        self.camera_x.lock().unwrap().push(state.active_camera.pos[0]);
        if let Some(states) = &self.sheet_states {
            states.lock().unwrap().push(state);
            std::fs::create_dir_all(req.out_path.parent().unwrap())?;
            image::RgbaImage::new(req.width, req.height).save(&req.out_path).unwrap();
        }
        Ok(CaptureResult { path: req.out_path, width: req.width, height: req.height, pass: req.pass, sha256: "fake".into() })
    }
    fn shutdown(&self) {}
    fn gpu_memory_mb(&self) -> Option<(u64, u64)> {
        self.gpu_mb
    }
}

fn service(fake: Fake) -> (Service, tempfile::TempDir) {
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(fake, d.path().join("out"), d.path().join("blobs")).unwrap();
    (svc, d)
}

#[test]
fn builder_dispatch_tracks_failures_and_recovery() {
    use ragatta_core::{OperationKind::AgentEdit, OperationStatus, ReconcileError};
    let (svc, _dir) = service(Fake::default());
    let status = || svc.operation_statuses().get(AgentEdit);
    assert!(svc.dispatch_with(|_| Err(ReconcileError::NoActiveScene)).is_err());
    assert!(matches!(status(), OperationStatus::Failed { .. }));
    svc.dispatch_with(|_| {
        assert!(status().is_active());
        Ok(Diff::Undo)
    })
    .unwrap();
    assert_eq!(status(), OperationStatus::Completed);
    assert!(svc.dispatch_with(|_| Ok(Diff::Batch { diffs: vec![] })).is_err());
    assert!(matches!(status(), OperationStatus::Failed { .. }));
}

fn with_scene(svc: &Service) {
    let scene = json!({ "schemaVersion": 1, "id": "S", "name": "s", "renderWidth": 640, "renderHeight": 360 });
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
}

fn photo(out_path: &str) -> CapturePhotoReq {
    CapturePhotoReq { out_path: Some(out_path.into()), ..Default::default() }
}

fn bounded_gltf(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("hierarchy.gltf");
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
            {"name":"Avatar","translation":[10,2,0],"children":[1,2]},
            {"name":"MeshNode","translation":[0,1,0],"scale":[2,3,4],"mesh":0,"skin":0},
            {"name":"Armature"}
          ],
          "skins":[{"joints":[2],"skeleton":2}]
        }"#,
    )
    .unwrap();
    path
}

#[test]
fn asset_inspection_and_ground_snap_use_selected_hierarchy_and_transformed_pivot_bounds() {
    let (svc, d) = service(Fake::default());
    with_scene(&svc);
    let path = bounded_gltf(d.path());
    let inspected = svc.inspect_asset(InspectAssetReq { target_height_m: Some(1.5), asset_id: None, path: Some(path.display().to_string()) }).unwrap();
    assert_eq!(inspected["selectableNodes"], json!(["Avatar", "MeshNode", "Armature"]));
    assert_eq!(inspected["nodes"][0]["bounds"]["min"], json!([8.0, 3.0, -4.0]));
    assert_eq!(inspected["nodes"][0]["groundingBounds"]["min"], json!([-2.0, 3.0, -4.0]));
    assert_eq!(inspected["height"], 6.0);
    assert_eq!(inspected["recommendedUnitScale"], 0.25);
    for target in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            svc.inspect_asset(InspectAssetReq { target_height_m: Some(target), asset_id: None, path: Some(path.display().to_string()) }).unwrap_err().status,
            400
        );
    }
    assert_eq!(inspected["forwardAxisKnown"], false);
    let no_bounds = d.path().join("no-bounds.gltf");
    std::fs::write(&no_bounds, r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"name":"Empty"}]}"#).unwrap();
    let unknown = svc.inspect_asset(InspectAssetReq { target_height_m: Some(1.5), asset_id: None, path: Some(no_bounds.display().to_string()) }).unwrap();
    assert_eq!(unknown["bounds"], serde_json::Value::Null);
    assert_eq!(unknown.get("recommendedUnitScale"), Some(&serde_json::Value::Null));
    assert_eq!(unknown["height"], serde_json::Value::Null);
    assert_eq!(unknown["boundsStatus"], "positionBoundsUnavailable");

    let req: ImportAssetReq = serde_json::from_value(json!({
        "path": path,
        "id": "A",
        "source_node": "Avatar",
        "unit_scale": 0.5,
        "attribution": {"author":"Ada","license":"CC-BY","sourceUrl":"https://example.test/model"}
    }))
    .unwrap();
    let mut asset: ragatta_core::AssetDef = serde_json::from_value(svc.import_asset(req).unwrap()["asset"].clone()).unwrap();
    asset.pivot = [0.0, 1.0, 0.0];
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    svc.add_placement(
        serde_json::from_value(json!({
            "id":"p","asset_id":"A","transform":{"pos":[0,3,0],"rot":[0,0,1.5707964],"scale":[1,2,1]}
        }))
        .unwrap(),
    )
    .unwrap();
    let snapped = svc.snap_to_ground(SnapToGroundReq { id: "p".into() }).unwrap();
    assert!((snapped["groundOffsetY"].as_f64().unwrap() + 2.0).abs() < 1e-5, "{snapped}");
    assert!((snapped["transform"]["pos"][1].as_f64().unwrap() - 1.0).abs() < 1e-5, "{snapped}");
    let imported = svc.inspect_asset(InspectAssetReq { target_height_m: Some(1.5), asset_id: Some("A".into()), path: None }).unwrap();
    assert_eq!(imported["attribution"]["author"], "Ada");
    assert_eq!(imported["heightMeters"], 3.0);
    assert_eq!(imported["recommendedUnitScale"], 0.25);
    let unchanged = svc.inspect_asset(InspectAssetReq { asset_id: Some("A".into()), path: None, target_height_m: None }).unwrap();
    assert_eq!(unchanged["unitScale"], 0.5);
    assert!(unchanged.get("recommendedUnitScale").is_none());
}

#[test]
fn zero_height_does_not_suggest_an_infinite_scale() {
    let (svc, d) = service(Fake::default());
    let path = bounded_gltf(d.path());
    let flat = std::fs::read_to_string(&path).unwrap().replace("[1,2,1]", "[1,0,1]");
    std::fs::write(&path, flat).unwrap();
    let report = svc.inspect_asset(InspectAssetReq { asset_id: None, path: Some(path.display().to_string()), target_height_m: Some(1.8) }).unwrap();
    assert_eq!(report["height"], 0.);
    assert_eq!(report.get("recommendedUnitScale"), Some(&serde_json::Value::Null));
}

#[test]
fn invalid_source_node_does_not_import_an_asset() {
    let (svc, d) = service(Fake::default());
    let path = bounded_gltf(d.path());
    let req: ImportAssetReq = serde_json::from_value(json!({"path":path,"id":"bad","source_node":"missing"})).unwrap();
    assert_eq!(svc.import_asset(req).unwrap_err().status, 400);
    assert_eq!(svc.list_assets().unwrap()["assets"], json!([]));
}

#[test]
fn snap_to_ground_uses_legacy_node_bounds_when_the_source_file_is_missing() {
    let (svc, d) = service(Fake::default());
    with_scene(&svc);
    let asset: ragatta_core::AssetDef = serde_json::from_value(json!({
        "id":"CACHED",
        "name":"cached",
        "sourceUri":d.path().join("missing.glb"),
        "sourceNode":"Root",
        "nodes":[{
            "name":"Root",
            "index":0,
            "selectable":true,
            "bounds":{"min":[-1,0,-1],"max":[1,2,1]}
        }]
    }))
    .unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    svc.add_placement(serde_json::from_value(json!({"id":"p","asset_id":"CACHED"})).unwrap()).unwrap();

    let mut scene = svc.bus.state().active_scene().unwrap().clone();
    scene.placements.get_mut("p").unwrap().id = "stale".into();
    svc.dispatch(Diff::LoadScene { scene }).unwrap();
    let snapped = svc.snap_to_ground(SnapToGroundReq { id: "p".into() }).unwrap();
    assert_eq!(snapped["placementId"], "p");
    assert_eq!(snapped["groundOffsetY"], 0.0);
    assert!(snapped["boundsWarning"].as_str().unwrap().contains("using stored node bounds"));
}

#[test]
fn malformed_gltf_reinspection_falls_back_without_poisoning_scene_edits() {
    let (svc, d) = service(Fake::default());
    with_scene(&svc);
    let source = d.path().join("malformed.gltf");
    std::fs::write(&source, r#"{"asset":{"version":"2.0"},"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]}"#).unwrap();
    let asset: ragatta_core::AssetDef = serde_json::from_value(json!({
        "id":"CACHED",
        "name":"cached",
        "sourceUri":source,
        "sourceNode":"Root",
        "nodes":[{
            "name":"Root",
            "index":0,
            "selectable":true,
            "bounds":{"min":[-1,0,-1],"max":[1,2,1]}
        }]
    }))
    .unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    svc.add_placement(serde_json::from_value(json!({"id":"p","asset_id":"CACHED"})).unwrap()).unwrap();

    let snapped = svc.snap_to_ground(SnapToGroundReq { id: "p".into() }).unwrap();
    assert!(snapped["boundsWarning"].as_str().unwrap().contains("using stored node bounds"));
    svc.add_placement(serde_json::from_value(json!({"id":"still-editable","asset_id":"CACHED"})).unwrap()).unwrap();
    assert!(svc.get_scene().unwrap()["scene"]["placements"].get("still-editable").is_some());
}

#[test]
fn export_reports_external_asset_and_placement_material_textures() {
    let (svc, d) = service(Fake::default());
    with_scene(&svc);
    let asset: ragatta_core::AssetDef = serde_json::from_value(json!({
        "id":"BOX",
        "name":"box",
        "sourceUri":"builtin:box",
        "materialSlots":{"base":"/tmp/library-texture.png","tint":"#fff"}
    }))
    .unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    svc.add_placement(
        serde_json::from_value(json!({
            "id":"p",
            "asset_id":"BOX",
            "material_overrides":{"albedo":"/tmp/placement-texture.png","color":"#fff"}
        }))
        .unwrap(),
    )
    .unwrap();

    let exported = svc.export_scene(ExportSceneReq { out_dir: Some("texture-export".into()) }).unwrap();
    let unresolved = exported["unresolvedDependencies"].as_array().unwrap();
    assert_eq!(unresolved.len(), 2);
    assert!(unresolved.iter().any(|dependency| dependency["path"] == "/tmp/library-texture.png"));
    assert!(unresolved.iter().any(|dependency| dependency["path"] == "/tmp/placement-texture.png"));
    assert!(unresolved.iter().all(|dependency| dependency["reason"] == "externalMaterialTexture"));
    assert!(!unresolved.iter().any(|dependency| dependency["path"] == "#fff"));
    assert!(d.path().join("out/texture-export/scene.json").is_file());
}

#[test]
fn portable_export_reopens_with_copied_glb_and_attribution_without_saving_the_session() {
    let (svc, d) = sessions_service();
    svc.new_session("keep".into()).unwrap();
    let req: ImportAssetReq = serde_json::from_value(json!({
        "path": concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/test/CesiumMan.glb"),
        "id":"CESIUM","attribution":{"author":"Ada","license":"CC-BY","sourceUrl":"https://example.test/cesium"}
    }))
    .unwrap();
    svc.import_asset(req).unwrap();
    svc.add_placement(serde_json::from_value(json!({"id":"actor","asset_id":"CESIUM"})).unwrap()).unwrap();

    let exported = svc.export_scene(ExportSceneReq { out_dir: Some("bundles/shot".into()) }).unwrap();
    let directory = std::path::PathBuf::from(exported["directory"].as_str().unwrap());
    assert_eq!(exported["unresolvedDependencies"], json!([]));
    let library_path = directory.join("library.json");
    let assets = ragatta_core::load_library_file(&library_path).unwrap();
    assert_eq!(assets.len(), 1);
    assert!(std::path::Path::new(&assets[0].source_uri).is_file(), "the exported library reopens with its copied glTF");
    assert_eq!(assets[0].attribution.as_ref().unwrap().author, "Ada");
    assert!(std::fs::read_to_string(directory.join("ATTRIBUTION.md")).unwrap().contains("https://example.test/cesium"));
    let reopened = ragatta_core::load_scene_file(&directory.join("scene.json")).unwrap();
    assert!(reopened.placements.contains_key("actor"));
    assert!(ragatta_core::load_libraries(&[library_path]).is_ok());

    let session = ragatta_core::load_scene_file(&d.path().join("sessions/keep.json")).unwrap();
    assert!(session.placements.is_empty(), "export must not save or replace the active session");
    assert_eq!(svc.list_sessions().unwrap()["current"], "keep");
    assert_eq!(svc.export_scene(ExportSceneReq { out_dir: Some("../escape".into()) }).unwrap_err().status, 400);
    assert_eq!(svc.export_scene(ExportSceneReq { out_dir: Some("bad\0name".into()) }).unwrap_err().status, 400);

    let side_path = d.path().join("missing-side.gltf");
    std::fs::write(&side_path, r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"missing.bin","byteLength":4}]}"#).unwrap();
    let side_asset: ragatta_core::AssetDef = serde_json::from_value(json!({"id":"SIDE","name":"side","sourceUri":side_path})).unwrap();
    svc.dispatch(Diff::ImportAsset { asset: side_asset }).unwrap();
    svc.add_placement(serde_json::from_value(json!({"id":"side","asset_id":"SIDE"})).unwrap()).unwrap();
    let incomplete = svc.export_scene(ExportSceneReq { out_dir: Some("bundles/incomplete".into()) }).unwrap();
    assert!(incomplete["unresolvedDependencies"].as_array().unwrap().iter().any(|d| d["reason"] == "missingGltfDependency"), "{incomplete}");
}

#[cfg(target_os = "linux")]
#[test]
fn portable_export_preserves_backslashes_in_linux_model_filenames() {
    let (svc, d) = sessions_service();
    with_scene(&svc);
    let source = d.path().join("model\\name.gltf");
    std::fs::write(&source, r#"{"asset":{"version":"2.0"}}"#).unwrap();
    let asset: ragatta_core::AssetDef = serde_json::from_value(json!({"id":"BACKSLASH","name":"model","sourceUri":source})).unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    svc.add_placement(serde_json::from_value(json!({"id":"p","asset_id":"BACKSLASH"})).unwrap()).unwrap();

    let exported = svc.export_scene(ExportSceneReq { out_dir: Some("backslash-export".into()) }).unwrap();
    let directory = std::path::PathBuf::from(exported["directory"].as_str().unwrap());
    let raw_library: serde_json::Value = serde_json::from_slice(&std::fs::read(directory.join("library.json")).unwrap()).unwrap();
    assert_eq!(raw_library["assets"][0]["sourceUri"], "assets/asset-0/model\\name.gltf");
    let library = ragatta_core::load_library_file(&directory.join("library.json")).unwrap();
    assert!(std::path::Path::new(&library[0].source_uri).is_file());
}

#[test]
fn capture_needs_a_scene() {
    let (svc, _d) = service(Fake::default());
    assert_eq!(svc.capture_photo(photo("a.png")).unwrap_err().status, 409);
}

#[test]
fn capture_passes_scene_defaults_and_confined_path_to_the_capturer() {
    let fake = Fake::default();
    let (svc, d) = service(fake.clone());
    with_scene(&svc);
    let r = svc.capture_photo(photo("a.png")).unwrap();
    assert_eq!(r["sha256"], "fake");
    let seen = fake.seen.lock().unwrap();
    assert_eq!((seen[0].width, seen[0].height), (640, 360));
    assert_eq!(seen[0].out_path, d.path().join("out/a.png"));
}

#[test]
fn capture_rejects_paths_outside_out_dir_before_rendering() {
    let fake = Fake::default();
    let (svc, _d) = service(fake.clone());
    with_scene(&svc);
    for bad in ["../x.png", "/etc/x.png", "a.jpg"] {
        assert_eq!(svc.capture_photo(photo(bad)).unwrap_err().status, 400, "{bad}");
    }
    assert!(fake.seen.lock().unwrap().is_empty());
}

#[test]
fn capture_rejects_unknown_pass_and_maps_runtime_errors() {
    let (svc, _d) = service(Fake::default());
    with_scene(&svc);
    let bad_pass = CapturePhotoReq { pass: Some("sepia".into()), ..photo("a.png") };
    assert_eq!(svc.capture_photo(bad_pass).unwrap_err().status, 400);

    let (svc, _d) = service(Fake { fail_with_unsupported: true, ..Default::default() });
    with_scene(&svc);
    let cel = CapturePhotoReq { pass: Some("cel".into()), ..photo("a.png") };
    assert_eq!(svc.capture_photo(cel).unwrap_err().status, 400, "UnsupportedPass is a client error");
}

fn with_moving_cut(svc: &Service, frames: u32) {
    let cam = |x: f32| json!({ "pos": [x, 1.0, 4.0], "target": [0, 1, 0], "focalLengthMm": 35 });
    let anchor = |x: f32| json!({ "camera": cam(x), "placements": {} });
    let cut = json!({ "id": "CUT-A", "order": 1, "name": "a", "durationFrames": frames, "deterministicSeed": 1, "start": anchor(0.0), "end": anchor(2.0), "beats": [] });
    let scene = json!({ "schemaVersion": 1, "id": "S", "name": "s", "renderWidth": 320, "renderHeight": 180, "cuts": [cut] });
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
}

fn sequence(cut: &str) -> RenderSequenceReq {
    RenderSequenceReq { cut_id: cut.into(), ..Default::default() }
}

#[test]
fn sequence_renders_interpolated_frames_in_order_with_per_frame_progress() {
    let fake = Fake::default();
    let (svc, d) = service(fake.clone());
    with_moving_cut(&svc, 3);
    let r = svc.render_sequence(RenderSequenceReq { passes: Some(vec!["depth".into()]), ..sequence("CUT-A") }).unwrap();
    assert_eq!(r["frames"].as_array().unwrap().len(), 3);
    assert_eq!(*fake.camera_x.lock().unwrap(), vec![0.0, 1.0, 2.0], "frames are interpolated from the start to the end anchor");
    let seen = fake.seen.lock().unwrap();
    assert_eq!(seen[2].out_path, d.path().join("out/sequence-CUT-A/CUT-A-00002-depth.png"));
    assert_eq!((seen[0].width, seen[0].height), (320, 180));
    let progress = svc.bus.log.snapshot().iter().filter(|e| e.message == "sequence frame").count();
    assert_eq!(progress, 3, "one progress entry per frame");
}

#[test]
fn sequence_honours_the_frame_range_and_rejects_bad_requests_before_rendering() {
    let fake = Fake::default();
    let (svc, _d) = service(fake.clone());
    assert_eq!(svc.render_sequence(sequence("CUT-A")).unwrap_err().status, 409, "needs a scene");
    with_moving_cut(&svc, 5);
    svc.render_sequence(RenderSequenceReq { from: Some(1), to: Some(2), ..sequence("CUT-A") }).unwrap();
    assert_eq!(fake.seen.lock().unwrap().len(), 2);
    let before = fake.seen.lock().unwrap().len();
    let bad = |req: RenderSequenceReq| svc.render_sequence(req).unwrap_err().status;
    assert!((400..500).contains(&bad(sequence("NOPE"))), "unknown cut");
    assert_eq!(bad(sequence("../x")), 400);
    assert_eq!(bad(RenderSequenceReq { from: Some(3), to: Some(9), ..sequence("CUT-A") }), 400);
    assert_eq!(bad(RenderSequenceReq { passes: Some(vec!["bogus".into()]), ..sequence("CUT-A") }), 400);
    assert_eq!(bad(RenderSequenceReq { out_dir: Some("../escape".into()), ..sequence("CUT-A") }), 400);
    assert_eq!(bad(RenderSequenceReq { out_dir: Some("/abs".into()), ..sequence("CUT-A") }), 400);
    assert_eq!(fake.seen.lock().unwrap().len(), before, "rejected requests render nothing");
}

#[test]
fn sequence_caps_the_images_per_request() {
    let (svc, _d) = service(Fake::default());
    with_moving_cut(&svc, 400);
    let two_passes = RenderSequenceReq { passes: Some(vec!["pbr".into(), "mask".into()]), ..sequence("CUT-A") };
    assert_eq!(svc.render_sequence(two_passes).unwrap_err().status, 400, "400 frames x 2 passes is over the limit");
    assert!(
        svc.render_sequence(RenderSequenceReq { from: Some(0), to: Some(99), passes: Some(vec!["pbr".into(), "mask".into()]), ..sequence("CUT-A") }).is_ok()
    );
}

#[test]
fn beats_are_edited_through_the_service_and_change_the_rendered_frames() {
    let fake = Fake::default();
    let (svc, _d) = service(fake.clone());
    with_moving_cut(&svc, 3);
    let shake = json!({ "kind": "camera_shake", "id": "s", "startFrame": 1, "endFrame": 1, "amplitudeM": 0.5, "amplitudeRollDeg": 0.0, "frequencyHz": 3.0 });
    let r = svc.upsert_beat("CUT-A".into(), shake.clone()).unwrap();
    assert_eq!(r["beats"], json!([shake]));
    svc.render_sequence(sequence("CUT-A")).unwrap();
    let x = fake.camera_x.lock().unwrap().clone();
    assert_eq!((x[0], x[2]), (0.0, 2.0), "frames outside the beat are unchanged");
    assert_ne!(x[1], 1.0, "the shaken frame moved off the interpolated 1.0");
    assert_eq!(
        svc.upsert_beat("CUT-A".into(), json!({ "kind": "sparkle", "id": "p" })).unwrap()["beats"].as_array().unwrap().len(),
        2,
        "unknown kinds are stored"
    );
    assert_eq!(svc.remove_beat("CUT-A".into(), "s".into()).unwrap()["beats"].as_array().unwrap().len(), 1);
    assert_eq!(svc.remove_beat("CUT-A".into(), "s".into()).unwrap_err().status, 422, "already gone");
    let bad = |cut: &str, beat: serde_json::Value| svc.upsert_beat(cut.into(), beat).unwrap_err().status;
    assert_eq!(bad("CUT-A", json!({ "kind": "camera_shake", "id": "s" })), 422, "malformed known kind");
    assert!((400..500).contains(&bad("NOPE", shake)));
    assert_eq!(svc.list_beats("NOPE").unwrap_err().status, 404);
}

#[test]
fn resource_status_says_whether_psi_is_readable() {
    let (svc, _d) = service(Fake::default());
    let r = svc.get_resource_status().unwrap();
    assert_eq!(r["psi_available"], std::fs::read_to_string("/proc/pressure/memory").is_ok());
}

#[test]
fn renderer_gpu_memory_fills_vram_only_when_sysfs_has_none() {
    let (svc, _d) = service(Fake { gpu_mb: Some((300, 1000)), ..Default::default() });
    let r = svc.get_resource_status().unwrap();
    if ragatta_sysmon::sample().vram_total_mb.is_none() {
        assert_eq!((r["vram_used_mb"].as_u64(), r["vram_total_mb"].as_u64(), r["vram_source"].as_str()), (Some(300), Some(1000), Some("vulkan")));
    } else {
        assert_eq!(r["vram_source"], "drm");
        assert!(r["vram_total_mb"].as_u64().is_some(), "DRM sysfs VRAM takes precedence over the renderer's figure");
    }
    let (svc, _d) = service(Fake::default());
    if ragatta_sysmon::sample().vram_total_mb.is_none() {
        let r = svc.get_resource_status().unwrap();
        assert!(r["vram_total_mb"].is_null() && r["vram_source"].is_null(), "no source: stays unknown");
    }
}

#[test]
fn update_placement_applies_every_field_or_none_as_one_undo_step() {
    let (svc, _d) = service(Fake::default());
    with_scene(&svc);
    let asset = serde_json::from_value(json!({ "id": "A", "name": "a", "sourceUri": "builtin:box" })).unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    let add: AddPlacementReq = serde_json::from_value(json!({ "id": "p", "asset_id": "A" })).unwrap();
    svc.add_placement(add).unwrap();
    let patch = |value: &str| -> UpdatePlacementReq {
        serde_json::from_value(json!({ "transform": { "pos": [1.0, 2.0, 3.0] }, "visible": false, "material_overrides": { "Skin": value } })).unwrap()
    };
    // A bad colour rejects the whole patch: the transform and visibility stay as they were.
    assert_eq!(svc.update_placement("p".into(), patch("#zzz")).unwrap_err().status, 422);
    let p = svc.update_placement("p".into(), UpdatePlacementReq::default()).unwrap()["placement"].clone();
    assert_eq!((p["visible"].clone(), p["transform"]["pos"].clone()), (json!(true), json!([0.0, 0.0, 0.0])));
    let p = svc.update_placement("p".into(), patch("#ff0000")).unwrap()["placement"].clone();
    assert_eq!((p["visible"].clone(), p["transform"]["pos"].clone()), (json!(false), json!([1.0, 2.0, 3.0])));
    // One undo step reverts all of it.
    svc.dispatch(Diff::Undo).unwrap();
    let p = svc.update_placement("p".into(), UpdatePlacementReq::default()).unwrap()["placement"].clone();
    assert_eq!(p["visible"], json!(true));
}

fn two_placements(svc: &Service) {
    with_scene(svc);
    let asset = serde_json::from_value(json!({ "id": "A", "name": "a", "sourceUri": "builtin:box" })).unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    for id in ["p1", "p2"] {
        svc.add_placement(serde_json::from_value(json!({ "id": id, "asset_id": "A", "transform": { "pos": [1.0, 0.0, 0.0] } })).unwrap()).unwrap();
    }
}

fn group_req(v: serde_json::Value) -> UpsertGroupReq {
    serde_json::from_value(v).unwrap()
}

#[test]
fn groups_are_edited_atomically_and_keep_world_transforms() {
    let (svc, _d) = service(Fake::default());
    two_placements(&svc);
    let r = svc.upsert_group("g".into(), group_req(json!({ "transform": { "pos": [10.0, 0.0, 0.0] }, "members": ["p1", "p2"] }))).unwrap();
    assert_eq!(r["groups"][0]["members"], json!(["p1", "p2"]));
    let eff = |id: &str| {
        let scene = svc.get_scene().unwrap();
        scene["effectivePlacements"].as_array().unwrap().iter().find(|p| p["id"] == id).map_or(serde_json::Value::Null, |p| p["transform"]["pos"].clone())
    };
    assert_eq!(eff("p1"), json!([1.0, 0.0, 0.0]), "joining keeps the world position");
    // Moving the group moves its members; p2 leaves and stays where it is.
    svc.upsert_group("g".into(), group_req(json!({ "transform": { "pos": [0.0, 5.0, 0.0] }, "members": ["p1"] }))).unwrap();
    assert_eq!(eff("p1")[1], json!(5.0));
    assert_eq!(eff("p2"), json!([1.0, 0.0, 0.0]));
    // An unknown member rejects the whole request, nothing changes.
    let before = svc.list_groups().unwrap();
    assert_eq!(svc.upsert_group("g".into(), group_req(json!({ "members": ["p1", "nope"] }))).unwrap_err().status, 404);
    assert_eq!(svc.list_groups().unwrap(), before);
    // Ungroup on delete keeps the world transform; deleting with contents removes them.
    svc.remove_group("g".into(), RemoveGroupReq::default()).unwrap();
    assert_eq!(eff("p1")[1], json!(5.0));
    assert_eq!(svc.remove_group("g".into(), RemoveGroupReq::default()).unwrap_err().status, 404);
    svc.upsert_group("g2".into(), group_req(json!({ "members": ["p1"] }))).unwrap();
    svc.remove_group("g2".into(), RemoveGroupReq { delete_members: true }).unwrap();
    assert_eq!(eff("p1"), serde_json::Value::Null);
}

#[test]
fn remove_placements_is_all_or_nothing_and_one_undo_step() {
    let (svc, _d) = service(Fake::default());
    two_placements(&svc);
    let ids = |v: &[&str]| RemovePlacementsReq { ids: v.iter().map(|s| s.to_string()).collect() };
    assert_eq!(svc.remove_placements(ids(&["p1", "nope"])).unwrap_err().status, 404);
    let count = || svc.get_scene().unwrap()["scene"]["placements"].as_object().unwrap().len();
    assert_eq!(count(), 2);
    svc.remove_placements(ids(&["p1", "p2"])).unwrap();
    assert_eq!(count(), 0);
    svc.dispatch(Diff::Undo).unwrap();
    assert_eq!(count(), 2);
}

#[test]
fn upsert_group_without_a_scene_is_409_and_removed_ids_are_deduplicated() {
    let (svc, _d) = service(Fake::default());
    assert_eq!(svc.upsert_group("g".into(), group_req(json!({}))).unwrap_err().status, 409);
    two_placements(&svc);
    let r = svc.remove_placements(RemovePlacementsReq { ids: vec!["p1".into(), "p1".into()] }).unwrap();
    assert_eq!(r["removed"], json!(["p1"]));
}

/// F-021: sessions are scene manifests in a directory; every one of them goes through the bus.
fn sessions_service() -> (Service, tempfile::TempDir) {
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(Fake::default(), d.path().join("out"), d.path().join("blobs")).unwrap().with_sessions_dir(d.path().join("sessions"));
    (svc, d)
}

fn active_scene_id(svc: &Service) -> Option<String> {
    svc.get_scene().unwrap()["scene"]["id"].as_str().map(str::to_owned)
}

#[test]
fn new_session_writes_a_blank_manifest_and_makes_it_active() {
    let (svc, d) = sessions_service();
    assert_eq!(svc.list_sessions().unwrap()["sessions"], json!([]));
    svc.new_session("class_a".into()).unwrap();
    assert!(d.path().join("sessions/class_a.json").is_file());
    assert_eq!(active_scene_id(&svc).as_deref(), Some("class_a"));
    let l = svc.list_sessions().unwrap();
    assert_eq!((l["sessions"].clone(), l["current"].clone()), (json!(["class_a"]), json!("class_a")));
    assert_eq!(svc.new_session("class_a".into()).unwrap_err().status, 409, "never replaces");
}

#[test]
fn save_then_open_round_trips_and_open_is_one_undoable_diff() {
    let (svc, _d) = sessions_service();
    with_scene(&svc); // scene "S", 640x360
    svc.save_session("s1".into()).unwrap();
    svc.new_session("other".into()).unwrap();
    assert_eq!(active_scene_id(&svc).as_deref(), Some("other"));
    svc.open_session("s1".into()).unwrap();
    assert_eq!(svc.get_scene().unwrap()["scene"]["renderWidth"], 640);
    assert_eq!(svc.list_sessions().unwrap()["current"], "s1");
    svc.dispatch(Diff::Undo).unwrap();
    assert_eq!(active_scene_id(&svc).as_deref(), Some("other"), "the open went through History");
}

#[test]
fn duplicate_session_copies_without_opening() {
    let (svc, _d) = sessions_service();
    with_scene(&svc);
    svc.save_session("a".into()).unwrap();
    svc.duplicate_session("a".into(), "b".into()).unwrap();
    assert_eq!(svc.list_sessions().unwrap()["sessions"], json!(["a", "b"]));
    assert_eq!(svc.list_sessions().unwrap()["current"], "a");
    assert_eq!(svc.duplicate_session("a".into(), "b".into()).unwrap_err().status, 409);
    assert_eq!(svc.duplicate_session("zzz".into(), "c".into()).unwrap_err().status, 404);
}

#[test]
fn strict_session_open_rejects_missing_dependencies_before_replacing_the_active_session() {
    let (svc, d) = sessions_service();
    svc.new_session("current".into()).unwrap();
    let asset: ragatta_core::AssetDef = serde_json::from_value(json!({"id":"BROKEN","name":"broken","sourceUri":d.path().join("missing.glb")})).unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    let side_path = d.path().join("side-file.gltf");
    std::fs::write(&side_path, r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"missing.bin","byteLength":4}]}"#).unwrap();
    let side_asset: ragatta_core::AssetDef = serde_json::from_value(json!({"id":"SIDE","name":"side","sourceUri":side_path})).unwrap();
    svc.dispatch(Diff::ImportAsset { asset: side_asset }).unwrap();
    let broken = json!({
        "schemaVersion":1,"id":"broken","name":"broken",
        "placements":{
            "unknown":{"id":"unknown","assetId":"MISSING"},
            "missingFile":{"id":"missingFile","assetId":"BROKEN"},
            "missingSideFile":{"id":"missingSideFile","assetId":"SIDE"}
        }
    });
    std::fs::write(d.path().join("sessions/broken.json"), broken.to_string()).unwrap();

    let error = svc.open_session_with_options("broken".into(), true).unwrap_err();
    assert_eq!(error.status, 409);
    let dependencies = &error.body["detail"]["unresolvedDependencies"];
    assert!(dependencies.as_array().unwrap().iter().any(|d| d["reason"] == "missingAsset"));
    assert!(dependencies.as_array().unwrap().iter().any(|d| d["reason"] == "missingModelFile"));
    assert!(dependencies.as_array().unwrap().iter().any(|d| d["reason"] == "missingGltfDependency"));
    assert_eq!(active_scene_id(&svc).as_deref(), Some("current"));
    assert_eq!(svc.list_sessions().unwrap()["current"], "current");

    let opened = svc.open_session_with_options("broken".into(), false).unwrap();
    assert_eq!(opened["unresolvedDependencies"].as_array().unwrap().len(), 3);
}

#[test]
fn strict_reopen_can_flush_a_dirty_session_before_the_second_dependency_check() {
    let (svc, d) = sessions_service();
    svc.new_session("current".into()).unwrap();
    let source = d.path().join("model.glb");
    std::fs::write(&source, b"model").unwrap();
    let asset: ragatta_core::AssetDef = serde_json::from_value(json!({
        "id":"MODEL","name":"model","sourceUri":source
    }))
    .unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    svc.add_placement(serde_json::from_value(json!({"id":"p","asset_id":"MODEL"})).unwrap()).unwrap();
    std::fs::remove_file(source).unwrap();

    let error = svc.open_session_with_options("current".into(), true).unwrap_err();
    assert_eq!(error.status, 409);
    assert_eq!(active_scene_id(&svc).as_deref(), Some("current"));
    let saved = ragatta_core::load_scene_file(&d.path().join("sessions/current.json")).unwrap();
    assert!(saved.placements.contains_key("p"), "the pending scene was flushed before the second check");
}

#[test]
fn session_revisions_reject_stale_explicit_saves() {
    let (svc, d) = sessions_service();
    with_scene(&svc);
    let first = svc.save_session("shot".into()).unwrap()["revision"].as_str().unwrap().to_owned();
    let store = ragatta_session::SessionStore::new(d.path().join("sessions"));
    let mut outside = store.load("shot").unwrap();
    outside.render_width = 777;
    store.save("shot", &outside).unwrap();
    let before = std::fs::read_to_string(d.path().join("sessions/shot.json")).unwrap();
    let error = svc.save_session_with_revision("shot".into(), Some(first)).unwrap_err();
    assert_eq!(error.status, 409);
    assert_eq!(error.body["error"], "staleRevision");
    assert_eq!(std::fs::read_to_string(d.path().join("sessions/shot.json")).unwrap(), before);
}

#[test]
fn reopening_a_dirty_attached_session_flushes_then_returns_its_exact_revision() {
    let (svc, d) = sessions_service();
    with_scene(&svc);
    let asset: ragatta_core::AssetDef = serde_json::from_value(json!({"id":"BOX","name":"box","sourceUri":"builtin:box"})).unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    svc.save_session("shot".into()).unwrap();
    svc.add_placement(serde_json::from_value(json!({"id":"p","asset_id":"BOX"})).unwrap()).unwrap();

    let opened = svc.open_session("shot".into()).unwrap();
    assert_eq!(opened["revision"], svc.list_sessions().unwrap()["revisions"]["shot"]);
    assert!(svc.get_scene().unwrap()["scene"]["placements"].get("p").is_some());
    let store = ragatta_session::SessionStore::new(d.path().join("sessions"));
    let snapshot = store.load_snapshot("shot").unwrap();
    assert_eq!(opened["revision"], snapshot.revision);
    assert!(snapshot.scene.placements.contains_key("p"));
    assert!(svc.save_session_with_revision("shot".into(), Some(snapshot.revision)).is_ok());
}

#[test]
fn session_round_trip_restores_selected_cut_and_falls_back_to_first_when_stale() {
    let (svc, d) = sessions_service();
    let camera = json!({"pos":[0,1,4],"target":[0,1,0],"focalLengthMm":35});
    let cut = |id: &str, order| {
        json!({
            "id":id,"name":id,"order":order,"durationFrames":2,"deterministicSeed":1,
            "start":{"camera":camera},"end":{"camera":camera}
        })
    };
    svc.load_scene(LoadSceneReq { path: None, scene: Some(json!({"schemaVersion":1,"id":"S","name":"scene","cuts":[cut("first",1),cut("second",2)]})) })
        .unwrap();
    svc.switch_cut("second".into(), CutAnchorReq::default()).unwrap();
    svc.save_session("shot".into()).unwrap();
    svc.new_session("other".into()).unwrap();
    svc.open_session("shot".into()).unwrap();
    assert_eq!(svc.get_scene().unwrap()["activeCutId"], "second");
    assert_eq!(svc.get_scene().unwrap()["scene"]["selectedCutId"], "second");

    let store = ragatta_session::SessionStore::new(d.path().join("sessions"));
    let mut stale_selection = store.load("shot").unwrap();
    stale_selection.selected_cut_id = Some("removed".into());
    store.save("shot", &stale_selection).unwrap();
    let opened = svc.open_session_with_options("shot".into(), false).unwrap();
    assert_eq!(opened["selectedCutId"], "first");
    assert_eq!(svc.get_scene().unwrap()["activeCutId"], "first");
}

#[test]
fn session_errors_are_structured_4xx() {
    let (svc, d) = sessions_service();
    assert_eq!(svc.open_session("nope".into()).unwrap_err().status, 404);
    assert_eq!(svc.save_session("x".into()).unwrap_err().status, 409, "no scene to save");
    for bad in ["../x", "a/b", ".h", ""] {
        assert_eq!(svc.new_session(bad.into()).unwrap_err().status, 400, "{bad:?}");
    }
    std::fs::create_dir_all(d.path().join("sessions")).unwrap();
    std::fs::write(d.path().join("sessions/bad.json"), "{").unwrap();
    assert_eq!(svc.open_session("bad".into()).unwrap_err().status, 400);
    assert_eq!(active_scene_id(&svc), None, "a failed open changes nothing");
}

/// F-022: autosave and outside-change reload, driven by `sync_tick` with explicit times.
mod sync {
    use super::*;
    use ragatta_bus::BusEvent;
    use std::time::{Duration, Instant, SystemTime};

    struct Fx {
        svc: Service,
        dir: std::path::PathBuf,
        rx: tokio::sync::broadcast::Receiver<BusEvent>,
        t0: Instant,
        _d: tempfile::TempDir,
    }

    /// Session "a" (blank scene "a") is open and watched, with the bus subscribed after that load.
    fn fx() -> Fx {
        let (svc, d) = sessions_service();
        svc.new_session("a".into()).unwrap();
        // Backdated so any later write has a different mtime (file timestamps are coarse).
        let file = d.path().join("sessions/a.json");
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() - Duration::from_secs(100)).unwrap();
        svc.open_session("a".into()).unwrap(); // starts watching the backdated file
        let t0 = Instant::now();
        let rx = svc.bus.subscribe();
        Fx { dir: d.path().join("sessions"), svc, rx, t0, _d: d }
    }

    impl Fx {
        fn at(&self, secs: f64) -> Instant {
            self.t0 + Duration::from_secs_f64(secs)
        }
        fn file(&self) -> String {
            std::fs::read_to_string(self.dir.join("a.json")).unwrap()
        }
        fn edit(&self, intensity: f64) {
            let light = serde_json::from_value(json!({ "id": "L", "kind": "point", "colorHex": "#ffffff", "intensity": intensity, "pos": [0, 1, 0] })).unwrap();
            self.svc.dispatch(Diff::UpsertLight { scene_id: "a".into(), light }).unwrap();
        }
        fn outside_write(&self, render_width: u32) {
            self.outside_write_json(json!({ "schemaVersion": 1, "id": "a", "name": "a", "renderWidth": render_width }));
        }
        fn outside_write_json(&self, doc: serde_json::Value) {
            let path = self.dir.join("a.json");
            std::fs::write(&path, doc.to_string()).unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() + Duration::from_secs(10)).unwrap();
        }
        fn events(&mut self) -> Vec<BusEvent> {
            std::iter::from_fn(|| self.rx.try_recv().ok()).collect()
        }
    }

    #[test]
    fn autosave_follows_an_applied_diff_after_the_debounce_and_emits_saved_to() {
        let mut f = fx();
        f.edit(2.0);
        f.svc.sync_tick(f.at(0.1));
        f.svc.sync_tick(f.at(0.8));
        assert!(!f.file().contains("\"L\""), "inside the debounce nothing is written");
        f.events();
        f.svc.sync_tick(f.at(1.5));
        assert!(f.file().contains("\"L\""));
        let ev = f.events();
        assert!(matches!(ev.as_slice(), [BusEvent::SavedTo { path, conflict: None }] if path.ends_with("a.json")), "{ev:?}");
        f.svc.sync_tick(f.at(3.0));
        assert!(f.events().is_empty(), "idle afterwards");
    }

    #[test]
    fn an_outside_edit_reloads_as_one_undoable_load_scene_and_is_not_saved_back() {
        let mut f = fx();
        f.outside_write(777);
        f.svc.sync_tick(f.at(1.0));
        let ev = f.events();
        assert!(matches!(ev.as_slice(), [BusEvent::Applied { op, .. }, BusEvent::SessionReloaded { .. }] if op == "loadScene"), "{ev:?}");
        assert_eq!(f.svc.get_scene().unwrap()["scene"]["renderWidth"], 777);
        let on_disk = f.file();
        for t in [2.0, 3.5, 6.0] {
            f.svc.sync_tick(f.at(t));
        }
        assert!(f.events().is_empty(), "no echo save, no second reload");
        assert_eq!(f.file(), on_disk);
        f.svc.dispatch(Diff::Undo).unwrap();
        assert_ne!(f.svc.get_scene().unwrap()["scene"]["renderWidth"], 777, "the reload was one history step");
        f.svc.sync_tick(f.at(6.1));
        f.svc.sync_tick(f.at(8.0));
        assert!(f.svc.list_sessions().unwrap()["current"].is_null());
        assert_eq!(f.file(), on_disk, "undo must preserve the outside edit");
    }

    #[test]
    fn outside_reload_with_missing_cut_selection_does_not_autosave_normalization() {
        let mut f = fx();
        let camera = json!({"pos":[0,1,4],"target":[0,1,0],"focalLengthMm":35});
        let outside = json!({
            "schemaVersion":1,
            "id":"a",
            "name":"a",
            "cuts":[{
                "id":"first","name":"first","order":1,"durationFrames":2,"deterministicSeed":1,
                "start":{"camera":camera},"end":{"camera":camera}
            }]
        });
        f.outside_write_json(outside);
        let on_disk = f.file();
        f.svc.sync_tick(f.at(1.0));
        assert_eq!(f.svc.get_scene().unwrap()["scene"]["selectedCutId"], "first");
        let events = f.events();
        assert!(matches!(events.as_slice(), [BusEvent::Applied { op, .. }, BusEvent::SessionReloaded { .. }] if op == "loadScene"), "{events:?}");
        for t in [2.0, 3.5, 6.0] {
            f.svc.sync_tick(f.at(t));
        }
        assert_eq!(f.file(), on_disk, "the normalized selection is the sync baseline, not an autosave");
        assert!(f.events().is_empty());
    }

    #[test]
    fn saving_over_an_outside_edit_keeps_it_as_a_conflict_copy() {
        let mut f = fx();
        f.edit(2.0);
        f.svc.sync_tick(f.at(0.1));
        f.outside_write(777);
        f.svc.sync_tick(f.at(1.5));
        let ev = f.events();
        let Some(BusEvent::SavedTo { conflict: Some(c), .. }) = ev.last() else { panic!("{ev:?}") };
        assert!(std::fs::read_to_string(c).unwrap().contains("777"));
        assert!(f.file().contains("\"L\""), "last writer wins");
        assert_eq!(f.svc.list_sessions().unwrap()["sessions"], json!(["a"]));
    }

    #[test]
    fn explicit_save_emits_saved_to_and_is_not_seen_as_an_outside_change() {
        let mut f = fx();
        f.edit(2.0);
        f.svc.save_session("a".into()).unwrap();
        assert!(matches!(f.events().last(), Some(BusEvent::SavedTo { .. })));
        for t in [1.0, 2.0, 4.0] {
            f.svc.sync_tick(f.at(t));
        }
        assert!(f.events().is_empty());
    }

    #[test]
    fn loading_a_scene_by_path_or_inline_detaches_the_session() {
        let scene = json!({ "schemaVersion": 1, "id": "S", "name": "s" });
        for by_path in [false, true] {
            let f = fx();
            let req = if by_path {
                let p = f.dir.join("other.scene");
                std::fs::write(&p, scene.to_string()).unwrap();
                LoadSceneReq { path: Some(p.display().to_string()), scene: None }
            } else {
                LoadSceneReq { path: None, scene: Some(scene.clone()) }
            };
            f.svc.load_scene(req).unwrap();
            assert_eq!(f.svc.list_sessions().unwrap()["current"], serde_json::Value::Null, "by_path={by_path}");
            let before = f.file();
            f.svc.sync_tick(f.at(0.1));
            f.svc.sync_tick(f.at(5.0));
            assert_eq!(f.file(), before, "autosave must not overwrite the session with an unrelated scene (by_path={by_path})");
        }
    }

    #[test]
    fn undoing_the_load_that_opened_a_session_detaches_it() {
        let f = fx();
        f.svc.new_session("b".into()).unwrap(); // scene "b" replaces scene "a"; session b is current
        let before = std::fs::read_to_string(f.dir.join("b.json")).unwrap();
        assert_eq!(f.svc.undo().unwrap()["changed"], true); // back to scene "a": session b must not be rewritten with it
        f.svc.sync_tick(f.at(0.1));
        f.svc.sync_tick(f.at(5.0));
        assert_eq!(f.svc.list_sessions().unwrap()["current"], serde_json::Value::Null);
        assert_eq!(std::fs::read_to_string(f.dir.join("b.json")).unwrap(), before, "b.json is untouched");
    }

    #[test]
    fn undoing_an_edit_inside_a_session_keeps_it_attached_and_autosaves_the_undo() {
        let f = fx();
        f.edit(2.0);
        f.svc.sync_tick(f.at(0.1));
        f.svc.sync_tick(f.at(1.5));
        assert!(f.file().contains("\"L\""), "the edit was autosaved");
        f.svc.dispatch(Diff::Undo).unwrap(); // our own edit, not the load
        f.svc.sync_tick(f.at(1.6));
        f.svc.sync_tick(f.at(3.0));
        assert_eq!(f.svc.list_sessions().unwrap()["current"], "a", "still attached");
        assert!(!f.file().contains("\"L\""), "the undo was autosaved too");
    }

    #[test]
    fn a_pending_undo_of_the_load_is_seen_before_shutdown_flushes() {
        let f = fx();
        f.svc.new_session("b".into()).unwrap();
        let before = std::fs::read_to_string(f.dir.join("b.json")).unwrap();
        f.svc.dispatch(Diff::Undo).unwrap(); // scene "a" is active again; no tick has run yet
        f.svc.shutdown();
        assert_eq!(std::fs::read_to_string(f.dir.join("b.json")).unwrap(), before, "b.json must not receive scene a");
        assert_eq!(f.svc.list_sessions().unwrap()["current"], serde_json::Value::Null);
    }

    #[test]
    fn saving_under_a_new_name_keeps_undoing_edits_attached_but_undoing_the_load_detaches() {
        let f = fx();
        f.edit(2.0);
        f.svc.save_session("b".into()).unwrap(); // save as: no LoadScene is dispatched
        f.svc.dispatch(Diff::Undo).unwrap(); // undoes the edit, not an opening load
        f.svc.sync_tick(f.at(0.1));
        assert_eq!(f.svc.list_sessions().unwrap()["current"], "b");
        f.svc.dispatch(Diff::Undo).unwrap(); // undoes the load that opened session a
        f.svc.sync_tick(f.at(0.2));
        assert_eq!(f.svc.list_sessions().unwrap()["current"], serde_json::Value::Null);
    }

    #[test]
    fn a_failed_flush_stops_the_switch_and_keeps_the_session_dirty() {
        let f = fx();
        f.svc.save_session("other".into()).unwrap();
        f.svc.open_session("a".into()).unwrap();
        for i in 0..300 {
            f.edit(2.0 + f64::from(i)); // overflow the event feed before the failed flush
        }
        let (dir, moved) = (f.dir.clone(), f.dir.with_file_name("sessions-moved"));
        std::fs::rename(&dir, &moved).unwrap();
        std::fs::write(&dir, "a file where the sessions directory was").unwrap(); // the write now fails
        let err = f.svc.open_session("other".into()).unwrap_err();
        assert_eq!(err.status, 500, "{:?}", err.body);
        std::fs::remove_file(&dir).unwrap();
        std::fs::rename(&moved, &dir).unwrap();
        assert_eq!(f.svc.list_sessions().unwrap()["current"], "a", "still attached");
        f.svc.sync_tick(f.at(2.0));
        f.svc.sync_tick(f.at(3.5));
        assert!(f.file().contains("\"L\""), "the edit was not lost: it is saved once the directory is back");
    }

    #[test]
    fn an_undone_opening_load_detaches_even_after_its_event_is_dropped() {
        let mut f = fx();
        f.svc.new_session("b".into()).unwrap();
        let before = std::fs::read_to_string(f.dir.join("b.json")).unwrap();
        f.svc.dispatch(Diff::Undo).unwrap();
        for i in 0..300 {
            f.edit(2.0 + f64::from(i)); // edits now affect a, and the Undo event falls out of the feed
        }
        assert!(matches!(f.rx.try_recv(), Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_))));
        f.svc.shutdown();
        assert_eq!(f.svc.list_sessions().unwrap()["current"], serde_json::Value::Null);
        assert_eq!(std::fs::read_to_string(f.dir.join("b.json")).unwrap(), before);
    }

    #[test]
    fn switching_session_inside_the_debounce_keeps_the_last_edits() {
        let f = fx();
        f.svc.save_session("other".into()).unwrap(); // a second session to switch to
        f.svc.open_session("a".into()).unwrap();
        f.edit(2.0); // inside the 1 s debounce: not on disk yet
        assert!(!f.file().contains("\"L\""));
        f.svc.open_session("other".into()).unwrap();
        assert!(f.file().contains("\"L\""), "leaving a session writes its pending edits");
    }

    #[test]
    fn shutdown_writes_the_pending_edits() {
        let f = fx();
        f.edit(2.0);
        assert!(!f.file().contains("\"L\""));
        f.svc.shutdown();
        assert!(f.file().contains("\"L\""));
    }

    #[test]
    fn a_rejected_outside_edit_is_never_silently_overwritten() {
        let mut f = fx();
        // Parses, but the core refuses it: a light with a negative intensity.
        f.outside_write_json(json!({ "schemaVersion": 1, "id": "a", "name": "a", "renderWidth": 777,
            "lights": { "L": { "id": "L", "kind": "point", "colorHex": "#ffffff", "intensity": -1, "pos": [0, 0, 0] } } }));
        f.svc.sync_tick(f.at(1.0));
        assert!(f.events().iter().all(|e| !matches!(e, BusEvent::SessionReloaded { .. })), "not reported as reloaded");
        assert_ne!(f.svc.get_scene().unwrap()["scene"]["renderWidth"], 777);
        assert!(f.file().contains("777"));
        f.svc.sync_tick(f.at(4.0));
        assert!(f.file().contains("777"), "a clean session does not write over it");
        f.edit(2.0);
        f.svc.sync_tick(f.at(4.5));
        f.svc.sync_tick(f.at(6.0));
        let ev = f.events();
        let Some(BusEvent::SavedTo { conflict: Some(c), .. }) = ev.last() else { panic!("{ev:?}") };
        assert!(std::fs::read_to_string(c).unwrap().contains("777"), "the rejected version survives as a conflict copy");
    }
}

#[test]
fn clone_preserves_group_and_history_on_failure() {
    use ragatta_api::service::ClonePlacementReq;
    let (svc, _dir) = service(Fake::default());
    assert_eq!(svc.undo().unwrap()["changed"], false);
    two_placements(&svc);
    svc.upsert_group("g".into(), group_req(json!({"members":["p1"], "transform":{"pos":[0,0,0],"scale":[2,2,2]}}))).unwrap();
    let before = svc.bus.state();
    let clone = |new_id| svc.clone_placement(ClonePlacementReq { id: "p1".into(), new_id });
    assert_eq!(clone(None).unwrap()["placementId"], "p1_1");
    let after = svc.bus.state();
    let scene = after.active_scene().unwrap();
    assert_eq!(scene.placements["p1_1"].group.as_deref(), Some("g"));
    assert_eq!(scene.world_transform("p1_1").unwrap().pos[0], scene.world_transform("p1").unwrap().pos[0] + 0.5);
    assert_eq!(clone(Some("p2".into())).unwrap_err().status, 409);
    assert_eq!(svc.bus.state(), after);
    svc.undo().unwrap();
    assert_eq!(svc.bus.state(), before);
    svc.redo().unwrap();
    assert_eq!(svc.bus.state(), after);
}

#[test]
fn sheet_preflights_all_cut_ids_and_bounds_before_rendering() {
    use ragatta_api::service::ContactSheetReq;
    let fake = Fake::default();
    let (svc, _d) = service(fake.clone());
    let export = |v| svc.export_contact_sheet(serde_json::from_value::<ContactSheetReq>(v).unwrap()).unwrap_err().status;
    assert_eq!(export(json!({})), 409);
    with_scene(&svc);
    assert_eq!(export(json!({})), 400);
    with_moving_cut(&svc, 2);
    let mut scene = svc.bus.state().active_scene().unwrap().clone();
    scene.cuts.push(scene.cuts[0].clone());
    svc.dispatch(Diff::LoadScene { scene }).unwrap();
    assert_eq!(export(json!({})), 400);
    svc.undo().unwrap();
    for v in [json!({"out_dir":"bad\0dir"}), json!({"out_dir":"../x"}), json!({"pass":"bad"}), json!({"width":16,"height":8192})] {
        assert_eq!(export(v), 400);
    }
    let mut cut = svc.bus.state().active_scene().unwrap().cuts[0].clone();
    cut.id = "../escape".into();
    svc.dispatch(Diff::UpsertCut { cut }).unwrap();
    assert_eq!(export(json!({})), 400);
    assert!(fake.seen.lock().unwrap().is_empty());
}

#[test]
fn sheet_renders_evaluated_anchors_with_beats_and_keeps_live_state() {
    use ragatta_core::{CutAnchorMode, state_at_anchor};
    let states = Arc::new(Mutex::new(vec![]));
    let (svc, _d) = service(Fake { sheet_states: Some(states.clone()), ..Default::default() });
    let mut scene: serde_json::Value = serde_json::from_str(include_str!("../../../docs/schemas/storyboard.example.json")).unwrap();
    scene["cuts"][1]["beats"][0]["endFrame"] = json!(23);
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    svc.switch_cut("close".into(), Default::default()).unwrap();
    let before = svc.bus.state();
    svc.export_contact_sheet(serde_json::from_value(json!({"width":64,"height":32})).unwrap()).unwrap();
    let states = states.lock().unwrap();
    assert_eq!(states.len(), 4);
    for (i, cut) in ["wide", "close"].iter().enumerate() {
        for (j, anchor) in [CutAnchorMode::Start, CutAnchorMode::End].into_iter().enumerate() {
            assert_eq!(states[2 * i + j], state_at_anchor(&before, cut, anchor).unwrap());
        }
    }
    assert_eq!(states[3].active_scene().unwrap().lights["key"].intensity, 0.5);
    assert_eq!(svc.bus.state(), before);
}

#[test]
fn camera_and_pass_undo_as_one_edit() {
    let (svc, _d) = service(Fake::default());
    with_scene(&svc);
    let before = svc.bus.state();
    let req = json!({"pos":[1,2,3],"target":[0,0,0],"render_pass":"depth"});
    svc.set_camera(serde_json::from_value(req).unwrap()).unwrap();
    assert_eq!(svc.bus.state().render_pass, ragatta_core::RenderPassMode::Depth);
    svc.undo().unwrap();
    assert_eq!(svc.bus.state(), before);
}

#[cfg(unix)]
#[test]
fn capture_preflight_rejects_symlinked_directories_and_files() {
    use std::os::unix::fs::symlink;
    let fake = Fake::default();
    let (svc, d) = service(fake.clone());
    with_moving_cut(&svc, 2);
    let out = d.path().join("out");
    std::fs::create_dir_all(out.join("contact-sheet")).unwrap();
    symlink(d.path(), out.join("link")).unwrap();
    symlink(d.path().join("missing"), out.join("contact-sheet/contact-sheet.html")).unwrap();
    assert_eq!(svc.capture_photo(photo("link/photo.png")).unwrap_err().status, 400);
    let req = RenderSequenceReq { out_dir: Some("link/sub".into()), ..sequence("CUT-A") };
    assert_eq!(svc.render_sequence(req).unwrap_err().status, 400);
    assert_eq!(svc.export_contact_sheet(Default::default()).unwrap_err().status, 400);
    assert!(fake.seen.lock().unwrap().is_empty());
}

#[test]
fn capture_rejects_non_directory_parents_and_non_file_outputs() {
    let fake = Fake::default();
    let (svc, d) = service(fake.clone());
    with_moving_cut(&svc, 2);
    let out = d.path().join("out");
    std::fs::create_dir_all(out.join("folder.png")).unwrap();
    std::fs::write(out.join("file"), "keep").unwrap();
    for path in ["folder.png", "file/sub.png", "folder.png/", "bad\0.png"] {
        assert_eq!(svc.capture_photo(photo(path)).unwrap_err().status, 400);
    }
    let req = RenderSequenceReq { out_dir: Some("file".into()), ..sequence("CUT-A") };
    assert_eq!(svc.render_sequence(req).unwrap_err().status, 400);
    std::fs::create_dir_all(out.join("contact-sheet/contact-sheet.png")).unwrap();
    assert_eq!(svc.export_contact_sheet(Default::default()).unwrap_err().status, 400);
    assert!(fake.seen.lock().unwrap().is_empty());
}

#[test]
fn clone_uses_selected_entry_even_if_its_embedded_id_is_stale() {
    let (svc, _d) = service(Fake::default());
    two_placements(&svc);
    let mut scene = svc.bus.state().active_scene().unwrap().clone();
    scene.placements.get_mut("p1").unwrap().id = "p2".into();
    scene.placements.get_mut("p2").unwrap().transform.pos[0] = 8.;
    svc.dispatch(Diff::LoadScene { scene }).unwrap();
    svc.clone_placement(serde_json::from_value(json!({"id":"p1","new_id":"copy"})).unwrap()).unwrap();
    assert_eq!(svc.bus.state().active_scene().unwrap().placements["copy"].transform.pos[0], 1.5);
}

#[path = "common/stills.rs"]
mod stills;

#[test]
fn seek_inherits_a_playing_pose_and_rejects_invalid_edits_atomically() {
    let (svc, _d) = service(Fake::default());
    with_scene(&svc);
    let asset = serde_json::from_value(json!({"id":"A","name":"a","sourceUri":"fixture.glb","clips":["walk"],"poses":{
        "moving":{"id":"moving","label":"Moving","sourceClip":"walk"},
        "frozen":{"id":"frozen","label":"Frozen","sourceClip":"walk","sampleTimeSec":0.5}
    }}))
    .unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    svc.add_placement(serde_json::from_value(json!({"id":"p","asset_id":"A","pose_or_anim":"moving"})).unwrap()).unwrap();
    let seek = |time, name: Option<&str>| {
        svc.update_placement(
            "p".into(),
            UpdatePlacementReq { visible: Some(false), anim_time_sec: Some(time), pose_or_anim: name.map(str::to_owned), ..Default::default() },
        )
    };
    let before = svc.bus.state();
    assert_eq!(seek(f32::INFINITY, None).unwrap_err().status, 400);
    assert_eq!(seek(0.5, Some("unknown")).unwrap_err().status, 400);
    assert_eq!(seek(1.0, Some("frozen")).unwrap_err().status, 400);
    assert_eq!(svc.bus.state(), before);
    let v = seek(-0.25, None).unwrap();
    assert_eq!(v["placement"]["poseOrAnim"], "moving");
    assert_eq!(v["placement"]["animTimeSec"], -0.25);
    svc.undo().unwrap();
    assert_eq!(svc.bus.state(), before);
    assert_eq!(seek(0.0, Some("walk")).unwrap()["placement"]["animTimeSec"], 0.0);
}

#[test]
fn agent_three_shot_path_replaces_local_position_before_group_composition() {
    let (svc, _d) = service(Fake::default());
    let mut scene: serde_json::Value = serde_json::from_str(include_str!("../../../docs/schemas/storyboard.example.json")).unwrap();
    let cut = &mut scene["cuts"][1];
    cut["id"] = json!("AGENT-3SHOT");
    cut["beats"] = json!([{"kind":"placement_path","id":"walk","placementId":"actor","startFrame":1,"endFrame":12,
        "waypoints":[[3,0,0],[4,0,0]],"speedMetersPerSec":1}]);
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    let before = svc.bus.state();
    let at = ragatta_core::state_at(&before, "AGENT-3SHOT", 1).unwrap();
    assert_eq!(at.active_scene().unwrap().placements["actor"].transform.pos, [3.0, 0.0, 0.0]);
    assert_eq!(at.effective_placements().iter().find(|p| p.id == "actor").unwrap().transform.pos, [4.0, 0.0, 0.0]);
    for frame in [0, 1, 12, 13, 23] {
        let req = serde_json::from_value(json!({"cut_id":"AGENT-3SHOT","frame":frame})).unwrap();
        let shot = svc.capture_still(req).unwrap();
        let path = shot["warnings"].as_array().unwrap().iter().find(|w| w["reason"] == "placementPathOverridesPosition");
        assert_eq!(path.is_some(), (1..=12).contains(&frame));
    }
    assert_eq!(svc.bus.state(), before);

    // Removing the placement leaves its anchor overrides and path in the cut.
    svc.remove_placement("actor".into()).unwrap();
    let cut = before.active_scene().unwrap().cuts[1].clone();
    let saved = svc.upsert_cut(ragatta_api::service::UpsertCutReq { cut }).unwrap();
    assert_eq!(saved["warnings"], json!([]));
    assert_eq!(svc.list_beats("AGENT-3SHOT").unwrap()["warnings"], json!([]));
    let req = serde_json::from_value(json!({"cut_id":"AGENT-3SHOT","frame":1})).unwrap();
    let shot = svc.capture_still(req).unwrap();
    assert!(shot["warnings"].as_array().unwrap().iter().all(|w| w["placementId"] != "actor"));
}

#[test]
fn cut_authoring_clone_patch_and_scene_reads_are_scoped() {
    let (svc, _d) = service(Fake::default());
    let mut scene: serde_json::Value = serde_json::from_str(include_str!("../../../docs/schemas/scene-manifest.example.json")).unwrap();
    scene["cuts"][1]["start"]["placements"]["pl_subject"] = json!({ "animTimeSec": 0.35 });
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();

    let listed = svc.list_cuts().unwrap();
    assert_eq!(listed["cuts"].as_array().unwrap().len(), 2);
    assert_eq!(listed["cuts"][1]["id"], "CUT-02");
    let inspected = svc.inspect_cut("CUT-02").unwrap();
    assert!((inspected["cut"]["start"]["placements"]["pl_subject"]["animTimeSec"].as_f64().unwrap() - 0.35).abs() < 1e-6);

    let cloned = svc.clone_cut("CUT-02".into(), CloneCutReq::default()).unwrap();
    assert_eq!(cloned["cutId"], "CUT-02_1");
    assert_eq!(cloned["order"], 3);
    let copy = svc.inspect_cut("CUT-02_1").unwrap()["cut"].clone();
    assert_eq!(copy["start"], inspected["cut"]["start"]);
    assert_eq!(copy["end"], inspected["cut"]["end"]);
    assert_eq!(copy["beats"], inspected["cut"]["beats"]);

    let original_anchor = svc.inspect_cut("CUT-02").unwrap()["cut"]["start"].clone();
    let patched = svc.patch_cut("CUT-02".into(), PatchCutReq { name: Some("Revised Close".into()), ..Default::default() }).unwrap();
    assert_eq!(patched["cut"]["name"], "Revised Close");
    assert_eq!(patched["cut"]["start"], original_anchor, "metadata patch preserves samples and anchors");
    assert_eq!(svc.patch_cut("CUT-02".into(), PatchCutReq::default()).unwrap_err().status, 400);
    assert_eq!(svc.clone_cut("CUT-02".into(), CloneCutReq { new_id: Some("CUT-01".into()) }).unwrap_err().status, 409);

    let summary = svc.get_scene_summary().unwrap();
    assert_eq!(summary["sceneId"], "classroom_demo");
    assert_eq!(
        summary["counts"],
        json!({
            "placements": 15,
            "groups": 1,
            "cuts": 3,
            "lights": 1,
            "actions": 0,
            "canonicalPoses": 0,
            "canonicalClips": 0
        })
    );
    let scoped = svc
        .inspect_scene(InspectSceneReq {
            placement_ids: vec!["pl_subject".into()],
            group_ids: vec!["grp_window_wall".into()],
            cut_ids: vec!["CUT-01".into()],
            light_ids: vec!["sun_key".into()],
        })
        .unwrap();
    assert_eq!(scoped["placements"].as_array().unwrap().len(), 1);
    assert_eq!(scoped["placements"][0]["base"]["id"], "pl_subject");
    assert_eq!(scoped["placements"][0]["effective"]["id"], "pl_subject");
    assert_eq!(scoped["groups"].as_array().unwrap().len(), 1);
    assert_eq!(scoped["cuts"].as_array().unwrap().len(), 1);
    assert_eq!(scoped["lights"].as_array().unwrap().len(), 1);
    assert_eq!(svc.inspect_scene(InspectSceneReq::default()).unwrap_err().status, 400);
    assert_eq!(svc.inspect_scene(serde_json::from_value(json!({ "placement_ids": ["missing"] })).unwrap()).unwrap_err().status, 404);
}

#[test]
fn multi_placement_updates_are_atomic_and_undo_as_one_edit() {
    let (svc, _d) = service(Fake::default());
    two_placements(&svc);
    let before = svc.bus.state();
    let changed = svc
        .update_placements(
            serde_json::from_value(json!({ "updates": [
        { "id": "p1", "visible": false, "transform": { "pos": [2, 0, 0] } },
        { "id": "p2", "visible": false, "material_overrides": { "Paint": "#abc" } }
    ] }))
            .unwrap(),
        )
        .unwrap();
    assert_eq!(changed["placements"].as_array().unwrap().len(), 2);
    assert_eq!(svc.bus.state().active_scene().unwrap().placements["p1"].transform.pos, [2.0, 0.0, 0.0]);
    assert!(!svc.bus.state().active_scene().unwrap().placements["p2"].visible);
    svc.undo().unwrap();
    assert_eq!(svc.bus.state(), before, "one undo restores both placements");

    let failed = svc.update_placements(
        serde_json::from_value(json!({ "updates": [
        { "id": "p1", "visible": false },
        { "id": "missing", "transform": { "pos": [9, 0, 0] } }
    ] }))
        .unwrap(),
    );
    assert_eq!(failed.unwrap_err().status, 404);
    assert_eq!(svc.bus.state(), before, "a rejected batch changes no placement");
    assert_eq!(
        svc.update_placements(
            serde_json::from_value(json!({ "updates": [
        { "id": "p1" }, { "id": "p1", "visible": false }
    ] }))
            .unwrap()
        )
        .unwrap_err()
        .status,
        400
    );
    svc.undo().unwrap();
    assert!(!svc.bus.state().active_scene().unwrap().placements.contains_key("p2"), "failed batch did not add an undo entry");
}

#[test]
fn cut_anchor_animation_time_is_validated_and_interpolated() {
    let (svc, _d) = service(Fake::default());
    let asset = serde_json::from_value(json!({ "id":"A", "name":"a", "sourceUri":"fixture.glb", "clips":["walk"], "poses": {
        "moving":{"id":"moving","label":"Moving","sourceClip":"walk"},
        "frozen":{"id":"frozen","label":"Frozen","sourceClip":"walk","sampleTimeSec":0.5}
    }}))
    .unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    let cam = json!({ "pos":[0,1,4], "target":[0,1,0], "focalLengthMm":35 });
    let anchor = json!({ "camera":cam, "placements":{} });
    let scene = json!({ "schemaVersion":1, "id":"S", "name":"s", "fps":24, "placements": {
        "p":{"id":"p","assetId":"A","poseOrAnim":"moving","animTimeSec":0.25}
    }, "cuts":[{"id":"C","order":1,"name":"c","durationFrames":5,"deterministicSeed":1,"start":anchor,"end":anchor}] });
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();

    let set = |anim_time_sec, pose_or_anim: Option<&str>| SetCutOverrideReq {
        at: CutAnchorReq { anchor: Some("start".into()) },
        anim_time_sec: Some(anim_time_sec),
        pose_or_anim: pose_or_anim.map(str::to_owned),
        ..Default::default()
    };
    assert_eq!(svc.set_cut_override("C".into(), "p".into(), set(f32::INFINITY, None)).unwrap_err().status, 400);
    assert_eq!(svc.set_cut_override("C".into(), "p".into(), set(0.8, Some("frozen"))).unwrap_err().status, 400);
    let before = svc.bus.state();
    svc.set_cut_override("C".into(), "p".into(), set(0.75, None)).unwrap();
    let state = svc.bus.state();
    let time_at = |frame| ragatta_core::state_at(&state, "C", frame).unwrap().active_scene().unwrap().placements["p"].anim_time_sec.unwrap();
    assert!((time_at(0) - 0.75).abs() < 1e-6);
    assert!((time_at(2) - 0.5).abs() < 1e-6);
    assert!((time_at(4) - 0.25).abs() < 1e-6);
    assert_eq!(state.active_scene().unwrap().placements["p"].anim_time_sec, before.active_scene().unwrap().placements["p"].anim_time_sec);
}

#[test]
fn batched_base_edits_keep_override_precedence_on_both_sharing_cuts() {
    let (svc, _d) = service(Fake::default());
    let scene: serde_json::Value = serde_json::from_str(include_str!("../../../docs/schemas/scene-manifest.example.json")).unwrap();
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    // Both cuts hide pl_observer at both anchors; the base edit must move it but not unhide it.
    let edit = json!({ "updates": [{ "id": "pl_observer", "visible": true, "transform": { "pos": [4, 0, 0] } }, { "id": "pl_subject", "visible": false }] });
    svc.update_placements(serde_json::from_value(edit).unwrap()).unwrap();
    for cut in ["CUT-01", "CUT-02"] {
        for anchor in ["start", "end"] {
            svc.switch_cut(cut.into(), CutAnchorReq { anchor: Some(anchor.into()) }).unwrap();
            let state = svc.bus.state();
            let observer = state.effective_placements().into_iter().find(|p| p.id == "pl_observer").unwrap();
            assert!(!observer.visible, "{cut} {anchor}: the cut override still wins");
            assert_eq!(observer.transform.pos, [4.0, 0.0, 0.0], "{cut} {anchor}: the base transform shows through");
        }
    }
}

#[test]
fn cloned_cuts_edit_independently_and_cut_patches_reject_taken_orders() {
    let (svc, _d) = service(Fake::default());
    let scene: serde_json::Value = serde_json::from_str(include_str!("../../../docs/schemas/scene-manifest.example.json")).unwrap();
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    svc.clone_cut("CUT-01".into(), CloneCutReq { new_id: Some("CUT-01b".into()) }).unwrap();
    let source = svc.inspect_cut("CUT-01").unwrap()["cut"].clone();
    let show = SetCutOverrideReq { at: CutAnchorReq { anchor: Some("end".into()) }, visible: Some(true), ..Default::default() };
    svc.set_cut_override("CUT-01b".into(), "pl_observer".into(), show).unwrap();
    svc.patch_cut("CUT-01b".into(), PatchCutReq { duration_frames: Some(12), ..Default::default() }).unwrap();
    assert_eq!(svc.inspect_cut("CUT-01").unwrap()["cut"], source, "editing the clone leaves the source untouched");
    assert_eq!(svc.inspect_cut("CUT-01b").unwrap()["cut"]["end"]["placements"]["pl_observer"]["visible"], true);

    let err = svc.patch_cut("CUT-01b".into(), PatchCutReq { order: Some(2), ..Default::default() }).unwrap_err();
    assert_eq!((err.status, svc.inspect_cut("CUT-01b").unwrap()["cut"]["order"].clone()), (409, json!(3)));
    svc.patch_cut("CUT-01b".into(), PatchCutReq { order: Some(3), ..Default::default() }).unwrap();
}

#[test]
fn anchor_fields_unset_individually_and_ignored_samples_warn() {
    let (svc, _d) = service(Fake::default());
    let asset = serde_json::from_value(json!({ "id":"A", "name":"a", "sourceUri":"fixture.glb", "clips":["walk"], "poses": {
        "frozen":{"id":"frozen","label":"Frozen","sourceClip":"walk","sampleTimeSec":0.5}
    }}))
    .unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    let anchor = json!({ "camera":{ "pos":[0,1,4], "target":[0,1,0], "focalLengthMm":35 }, "placements":{} });
    let scene = json!({ "schemaVersion":1, "id":"S", "name":"s", "fps":24, "placements": { "p":{"id":"p","assetId":"A","poseOrAnim":"walk"} },
        "cuts":[{"id":"C","order":1,"name":"c","durationFrames":5,"deterministicSeed":1,"start":anchor,"end":anchor}] });
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    let req = |v: serde_json::Value| serde_json::from_value::<SetCutOverrideReq>(v).unwrap();

    svc.set_cut_override("C".into(), "p".into(), req(json!({ "anim_time_sec": 0.4, "visible": true }))).unwrap();
    assert!(svc.inspect_cut("C").unwrap()["warnings"].as_array().unwrap().is_empty());
    // Freezing the base selection afterwards leaves the stored sample without effect.
    svc.update_placement("p".into(), UpdatePlacementReq { pose_or_anim: Some("frozen".into()), ..Default::default() }).unwrap();
    assert_eq!(svc.inspect_cut("C").unwrap()["warnings"][0]["reason"], "animSampleIgnored");

    let unset = svc.set_cut_override("C".into(), "p".into(), req(json!({ "unset": ["anim_time_sec"] }))).unwrap();
    assert_eq!(unset["override"], json!({ "visible": true }), "only the sample falls back to the base");
    assert!(svc.inspect_cut("C").unwrap()["warnings"].as_array().unwrap().is_empty());
    assert_eq!(svc.set_cut_override("C".into(), "p".into(), req(json!({ "visible": false, "unset": ["visible"] }))).unwrap_err().status, 400);
    assert!(serde_json::from_value::<SetCutOverrideReq>(json!({ "unset": ["colour"] })).is_err());
    let emptied = svc.set_cut_override("C".into(), "p".into(), req(json!({ "unset": ["visible"] }))).unwrap();
    assert_eq!(emptied["override"], json!(null), "unsetting the last field removes the override");
    assert!(svc.inspect_cut("C").unwrap()["cut"]["start"]["placements"].as_object().unwrap().is_empty());
}

#[test]
fn override_unsets_validate_the_merged_selection_and_unchanged_edits_keep_history() {
    let (svc, _d) = service(Fake::default());
    let asset = serde_json::from_value(json!({ "id":"A", "name":"a", "sourceUri":"fixture.glb", "clips":["walk"], "poses": {
        "frozen":{"id":"frozen","label":"Frozen","sourceClip":"walk","sampleTimeSec":0.5}
    }}))
    .unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    let cam = json!({ "pos":[0,1,4], "target":[0,1,0], "focalLengthMm":35 });
    let anchor = |placements: serde_json::Value| json!({ "camera":cam, "placements":placements });
    let cut = |id: &str, order: u32, frames: u32, end: serde_json::Value| json!({"id":id,"order":order,"name":id,"durationFrames":frames,"deterministicSeed":1,"start":anchor(json!({})),"end":anchor(end)});
    // Listed out of order on purpose; the one-frame cut's end sample can never show.
    let scene = json!({ "schemaVersion":1, "id":"S", "name":"s", "fps":24,
        "placements": { "p":{"id":"p","assetId":"A"}, "q":{"id":"q","assetId":"A","poseOrAnim":"walk"}, "k":{"id":"other","assetId":"A"} },
        "cuts":[cut("B", 2, 1, json!({ "q": { "animTimeSec": 0.2 } })), cut("C", 1, 5, json!({}))] });
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    assert_eq!(svc.list_cuts().unwrap()["cuts"][0]["id"], "C", "listing follows order, not the manifest array");
    assert_eq!(svc.inspect_cut("B").unwrap()["warnings"][0]["reason"], "animSampleIgnored");
    let mismatch = svc.inspect_scene(InspectSceneReq { placement_ids: vec!["k".into()], ..Default::default() }).unwrap();
    assert_eq!(mismatch["placements"][0]["effective"]["id"], "other", "a map key that differs from Placement.id still resolves, no panic");

    let req = |v: serde_json::Value| serde_json::from_value::<SetCutOverrideReq>(v).unwrap();
    let set = |v| svc.set_cut_override("C".into(), "p".into(), req(v));
    set(json!({ "pose_or_anim": "walk", "anim_time_sec": 0.4 })).unwrap();
    assert_eq!(set(json!({ "unset": ["pose_or_anim"] })).unwrap_err().status, 400, "the base p has no clip to keep the sample playing");
    set(json!({ "pose_or_anim": "frozen", "unset": ["anim_time_sec"] })).unwrap();
    let q = |v| svc.set_cut_override("C".into(), "q".into(), req(v));
    q(json!({ "pose_or_anim": "frozen" })).unwrap();
    // Unsetting the frozen anchor pose exposes q's playing base clip, so the sample is valid.
    assert_eq!(q(json!({ "anim_time_sec": 0.5, "unset": ["pose_or_anim"] })).unwrap()["override"], json!({ "animTimeSec": 0.5 }));
    assert_eq!(q(json!({ "clear": true, "visible": true, "unset": ["visible"] })).unwrap()["override"], json!(null), "clear ignores the other fields");

    set(json!({ "visible": false })).unwrap();
    svc.undo().unwrap();
    let after_undo = svc.bus.state();
    let same = set(json!({ "unset": ["transform"] })).unwrap();
    assert_eq!(same["override"], json!({ "poseOrAnim": "frozen" }));
    assert_eq!(svc.bus.state(), after_undo, "an unchanged override is not dispatched");
    assert_eq!(svc.redo().unwrap()["changed"], true, "so redo survives");
}

#[test]
fn b022_socket_accepts_hydrated_raw_gltf_node_and_rejects_unknown() {
    let (svc, _dir) = service(Fake::default());
    let glb = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test/RiggedFigure.glb");
    let asset: ragatta_core::AssetDef = serde_json::from_value(json!({
        "id": "FIG",
        "kind": "Character",
        "name": "RiggedFigure",
        "sourceUri": glb.display().to_string(),
        "clips": ["clip0"]
    }))
    .unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    svc.load_scene(LoadSceneReq { path: None, scene: Some(json!({ "schemaVersion": 1, "id": "b022", "name": "b022", "placements": {}, "cuts": [] })) })
        .unwrap();
    svc.add_placement(serde_json::from_value(json!({ "id": "p1", "asset_id": "FIG" })).unwrap()).unwrap();
    svc.add_placement(serde_json::from_value(json!({ "id": "p2", "asset_id": "FIG" })).unwrap()).unwrap();

    // Real raw glTF node name listed by inspect_asset (hydrated on ImportAsset).
    svc.update_placement("p1".into(), serde_json::from_value(json!({ "sockets": [{ "joint": "arm_joint_R_2", "placementId": "p2" }] })).unwrap()).unwrap();

    let err = svc
        .update_placement("p1".into(), serde_json::from_value(json!({ "sockets": [{ "joint": "NONEXISTENT_NODE_999", "placementId": "p2" }] })).unwrap())
        .unwrap_err();
    assert_eq!(err.status, 422);
}

#[test]
fn t083_capture_still_overlay_filters_require_overlay_and_valid_kinds() {
    let (svc, _dir) = service(Fake::default());
    let cam = json!({ "pos": [0, 1, 5], "target": [0, 0, 0], "focalLengthMm": 35 });
    svc.load_scene(LoadSceneReq {
        path: None,
        scene: Some(json!({
            "schemaVersion": 1, "id": "t083", "name": "t083", "placements": {},
            "cuts": [{ "id": "C1", "name": "C1", "order": 0, "durationFrames": 10, "deterministicSeed": 1, "start": { "camera": cam }, "end": { "camera": cam } }]
        })),
    })
    .unwrap();

    let no_overlay = serde_json::from_value(json!({
        "cut_id": "C1",
        "overlay": false,
        "overlay_placements": ["p1"]
    }))
    .unwrap();
    assert_eq!(svc.capture_still(no_overlay).unwrap_err().status, 400);

    let bad_kind = serde_json::from_value(json!({
        "cut_id": "C1",
        "overlay": true,
        "overlay_kinds": ["NotAKind"]
    }))
    .unwrap();
    assert_eq!(svc.capture_still(bad_kind).unwrap_err().status, 400);

    let valid = serde_json::from_value(json!({
        "cut_id": "C1",
        "overlay": true,
        "overlay_placements": ["p1"],
        "overlay_kinds": ["Character"],
        "out_path": "t083.png"
    }))
    .unwrap();
    // Validation & filtering succeed (Fake capturer does not write a PNG on disk, so draw_overlay returns 500).
    assert_ne!(svc.capture_still(valid).unwrap_err().status, 400);
}

#[test]
fn t081_inspect_asset_reports_scale_target_placement_scale_and_bind_pose() {
    let (svc, _dir) = service(Fake::default());
    let glb = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test/RiggedFigure.glb");
    let by_path = svc.inspect_asset(InspectAssetReq { target_height_m: Some(1.5), asset_id: None, path: Some(glb.display().to_string()) }).unwrap();
    assert_eq!(by_path["boundsPose"], "bindPose");
    assert_eq!(by_path["recommendedScaleTarget"], "assetUnitScale");
    assert_eq!(by_path["recommendedPlacementScale"], json!(null));

    let mut asset: ragatta_core::AssetDef = serde_json::from_value(json!({
        "id": "SCALED",
        "kind": "Character",
        "name": "Scaled",
        "sourceUri": glb.display().to_string(),
        "unitScale": 2.0
    }))
    .unwrap();
    asset.clips = vec!["clip0".into()];
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    let by_id = svc.inspect_asset(InspectAssetReq { target_height_m: Some(1.5), asset_id: Some("SCALED".into()), path: None }).unwrap();
    let rec_unit = by_id["recommendedUnitScale"].as_f64().unwrap();
    let rec_place = by_id["recommendedPlacementScale"].as_f64().unwrap();
    assert!((rec_place * 2.0 - rec_unit).abs() < 1e-6);
}

#[test]
fn t088_t089_inspect_morph_targets_and_edit_morph_weights_with_undo() {
    let (svc, dir) = service(Fake::default());
    let gltf = dir.path().join("morphs.gltf");
    let zeros = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    std::fs::write(
        &gltf,
        format!(
            r#"{{
              "asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
              "buffers":[{{"uri":"data:application/octet-stream;base64,{zeros}","byteLength":36}}],
              "bufferViews":[{{"buffer":0,"byteLength":36}}],
              "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,1]}}],
              "meshes":[{{"name":"Body","extras":{{"targetNames":["body_fullness","muscularity"]}},"primitives":[{{"attributes":{{"POSITION":0}},"targets":[{{"POSITION":0}},{{"POSITION":0}}]}}]}}],
              "nodes":[{{"name":"Body","mesh":0}}]
            }}"#
        ),
    )
    .unwrap();

    let by_path = svc.inspect_asset(InspectAssetReq { target_height_m: None, asset_id: None, path: Some(gltf.display().to_string()) }).unwrap();
    assert_eq!(by_path["morphTargets"], json!(["body_fullness", "muscularity"]));

    svc.import_asset(serde_json::from_value(json!({ "path": gltf, "id": "BODY" })).unwrap()).unwrap();
    let by_id = svc.inspect_asset(InspectAssetReq { target_height_m: None, asset_id: Some("BODY".into()), path: None }).unwrap();
    assert_eq!(by_id["morphTargets"], json!(["body_fullness", "muscularity"]));

    with_moving_cut(&svc, 5);
    svc.add_placement(serde_json::from_value(json!({ "id": "actor", "asset_id": "BODY", "morph_weights": { "body_fullness": 0.25 } })).unwrap()).unwrap();
    assert_eq!(svc.get_scene().unwrap()["scene"]["placements"]["actor"]["morphWeights"], json!({ "body_fullness": 0.25 }));

    // Replace base morph weights and verify undo restores the prior value.
    svc.update_placement("actor".into(), serde_json::from_value(json!({ "morph_weights": { "muscularity": 0.75 } })).unwrap()).unwrap();
    assert_eq!(svc.get_scene().unwrap()["scene"]["placements"]["actor"]["morphWeights"], json!({ "muscularity": 0.75 }));

    // Reject empty target name without mutating state.
    let err = svc.update_placement("actor".into(), serde_json::from_value(json!({ "morph_weights": { "": 0.5 } })).unwrap()).unwrap_err();
    assert_eq!(err.status, 422);
    assert_eq!(svc.get_scene().unwrap()["scene"]["placements"]["actor"]["morphWeights"], json!({ "muscularity": 0.75 }));

    // Cut override sets and unsets morph_weights.
    let set = svc
        .set_cut_override(
            "CUT-A".into(),
            "actor".into(),
            serde_json::from_value(json!({ "anchor": "end", "morph_weights": { "body_fullness": 0.5 } })).unwrap(),
        )
        .unwrap();
    assert_eq!(set["override"]["morphWeights"], json!({ "body_fullness": 0.5 }));
    let unset =
        svc.set_cut_override("CUT-A".into(), "actor".into(), serde_json::from_value(json!({ "anchor": "end", "unset": ["morph_weights"] })).unwrap()).unwrap();
    assert_eq!(unset["override"], json!(null));

    svc.undo().unwrap();
    svc.undo().unwrap();
    svc.undo().unwrap();
    assert_eq!(svc.get_scene().unwrap()["scene"]["placements"]["actor"]["morphWeights"], json!({ "body_fullness": 0.25 }));
}
