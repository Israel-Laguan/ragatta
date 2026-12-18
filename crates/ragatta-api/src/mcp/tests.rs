use super::*;
use ragatta_capture::{CaptureRequest, CaptureResult, Capturer, RuntimeError};
use serde_json::json;

struct NoFile;

impl Capturer for NoFile {
    fn capture(&self, _: ragatta_core::AppState, r: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        Ok(CaptureResult { path: r.out_path, width: r.width, height: r.height, pass: r.pass, sha256: "fake".into() })
    }
    fn shutdown(&self) {}
}

#[tokio::test]
async fn missing_preview_preserves_metadata_and_path_only_skips_readback() {
    let d = tempfile::tempdir().unwrap();
    let service = Service::new(NoFile, d.path().join("out"), d.path().join("blobs")).unwrap();
    let scene = serde_json::from_str(include_str!("../../../../docs/schemas/storyboard.example.json")).unwrap();
    service.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    let mcp = RagattaMcp::new(Arc::new(service));
    let before = mcp.svc.bus.state();
    for path_only in [true, false] {
        let photo = serde_json::from_value(json!({"path_only":path_only})).unwrap();
        let still = serde_json::from_value(json!({"cut_id":"wide","path_only":path_only})).unwrap();
        let photo = mcp.capture_photo(Parameters(photo)).await.unwrap();
        assert_eq!(photo.is_error, Some(false));
        assert_eq!(photo.content.len(), 1);
        let data: serde_json::Value = serde_json::from_str(&photo.content[0].as_text().unwrap().text).unwrap();
        assert_eq!(data["sha256"], "fake");
        assert!(data["path"].as_str().unwrap().ends_with(".png"));
        let warnings = data["warnings"].as_array().map_or(&[][..], Vec::as_slice);
        assert_eq!(warnings.iter().any(|w| w["reason"] == "previewUnavailable"), !path_only);
        assert_eq!(data["cutId"], serde_json::Value::Null);
        assert_eq!(mcp.svc.bus.state(), before);

        let still = mcp.capture_still(Parameters(still)).await.unwrap();
        assert_eq!(still.is_error, Some(false));
        assert_eq!(still.content.len(), 1);
        let data: serde_json::Value = serde_json::from_str(&still.content[0].as_text().unwrap().text).unwrap();
        assert_eq!(data["sha256"], "fake");
        assert!(data["path"].as_str().unwrap().ends_with(".png"));
        let warnings = data["warnings"].as_array().map_or(&[][..], Vec::as_slice);
        assert_eq!(warnings.iter().any(|w| w["reason"] == "previewUnavailable"), !path_only);
        assert_eq!(data["cutId"], "wide");
        assert_eq!(data["frame"], 0);
        assert_eq!(warnings[0]["reason"], "missingAsset");
        assert_eq!(mcp.svc.bus.state(), before);
    }
}

#[test]
fn framing_tools_publish_their_inputs() {
    let d = tempfile::tempdir().unwrap();
    let mcp = RagattaMcp::new(Arc::new(Service::new(NoFile, d.path().join("out"), d.path().join("blobs")).unwrap()));
    let tools = mcp.tool_router.list_all();
    let schema = |name: &str| serde_json::to_value(&tools.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no {name}")).input_schema).unwrap();
    let required = |s: &serde_json::Value| s["required"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect::<Vec<_>>();

    let frame = schema("frame_cut");
    assert!(["id", "targets"].iter().all(|f| required(&frame).contains(&f.to_string())), "{frame}");
    for field in ["anchor", "frame", "margin", "pov_placement_id", "width", "height"] {
        assert!(frame["properties"][field].is_object(), "frame_cut.{field}: {frame}");
    }
    let text = frame.to_string();
    assert!(["screen_u", "screen_v", "torso_height_frac", "landmark"].iter().all(|f| text.contains(f)), "{frame}");

    let face = schema("face_placement");
    assert!(["id", "scope"].iter().all(|f| required(&face).contains(&f.to_string())), "{face}");
    assert!(face.to_string().contains(r#""base""#) && face.to_string().contains(r#""cut""#), "scope is an enum: {face}");

    let bulk = schema("apply_cut_overrides");
    assert_eq!(required(&bulk), ["id"]);
    for field in ["anchor", "placement_ids", "group_id", "translate", "pose_or_anim", "visible"] {
        assert!(bulk["properties"][field].is_object(), "apply_cut_overrides.{field}: {bulk}");
    }
}

/// Writes a blank PNG for each capture and keeps the state it was asked to render.
struct Blank(Arc<std::sync::Mutex<Vec<ragatta_core::AppState>>>);

impl Capturer for Blank {
    fn capture(&self, state: ragatta_core::AppState, r: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        std::fs::create_dir_all(r.out_path.parent().unwrap()).unwrap();
        image::RgbImage::new(r.width, r.height).save(&r.out_path).unwrap();
        self.0.lock().unwrap().push(state);
        Ok(CaptureResult { path: r.out_path, width: r.width, height: r.height, pass: r.pass, sha256: "blank".into() })
    }
    fn shutdown(&self) {}
}

fn rig_service(dir: &std::path::Path, seen: Arc<std::sync::Mutex<Vec<ragatta_core::AppState>>>) -> RagattaMcp {
    let service = Service::new(Blank(seen), dir.join("out"), dir.join("blobs")).unwrap();
    std::fs::create_dir_all(dir.join("out")).unwrap();
    let asset = serde_json::from_value(json!({
        "id": "RIG", "name": "rig", "sourceUri": "missing.glb",
        "boneMap": { "head": "Head_06", "shin.L": { "node": "Shin_L", "axes": [2, 1, 0] } },
        "nodes": [{ "name": "Head_06", "index": 0 }, { "name": "Shin_L", "index": 1 }]
    }))
    .unwrap();
    service.dispatch(ragatta_core::Diff::ImportAsset { asset }).unwrap();
    let scene = json!({ "schemaVersion": 1, "id": "s", "name": "s", "groups": { "crowd": { "id": "crowd" } },
        "placements": { "a": { "id": "a", "assetId": "RIG", "group": "crowd" } } });
    service.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    RagattaMcp::new(Arc::new(service))
}

fn body(r: CallToolResult) -> serde_json::Value {
    assert_eq!(r.is_error, Some(false), "{:?}", r.content);
    serde_json::from_str(&r.content[0].as_text().unwrap().text).unwrap()
}

#[tokio::test]
async fn pose_variation_is_set_kept_and_cleared_on_placements_and_groups() {
    let d = tempfile::tempdir().unwrap();
    let mcp = rig_service(d.path(), Arc::default());
    let v = json!({ "seed": 4, "maxDeg": 12.0, "joints": ["head"] });
    let update = |args: serde_json::Value| Parameters(serde_json::from_value::<UpdatePlacementTool>(args).unwrap());
    let set = body(mcp.update_placement(update(json!({ "id": "a", "pose_variation": v }))).await.unwrap());
    assert_eq!(set["placement"]["poseVariation"], v);
    let kept = body(mcp.update_placement(update(json!({ "id": "a", "visible": false }))).await.unwrap());
    assert_eq!(kept["placement"]["poseVariation"], v, "omitted leaves it unchanged");
    let bad = mcp.update_placement(update(json!({ "id": "a", "pose_variation": { "seed": 1, "maxDeg": 500.0, "joints": [] } }))).await.unwrap();
    assert_eq!(bad.is_error, Some(true), "maxDeg is range-checked");
    let cleared = body(mcp.update_placement(update(json!({ "id": "a", "pose_variation": null }))).await.unwrap());
    assert!(cleared["placement"].get("poseVariation").is_none(), "null clears it");

    let group = |args: serde_json::Value| Parameters(serde_json::from_value::<UpsertGroupTool>(args).unwrap());
    let g = body(mcp.upsert_group(group(json!({ "id": "crowd", "pose_variation": v }))).await.unwrap());
    assert_eq!(g["groups"][0]["poseVariation"], v);
    let g = body(mcp.upsert_group(group(json!({ "id": "crowd", "name": "Crowd" }))).await.unwrap());
    assert_eq!(g["groups"][0]["poseVariation"], v, "a group edit without the field keeps it");
    let g = body(mcp.upsert_group(group(json!({ "id": "crowd", "pose_variation": null }))).await.unwrap());
    assert!(g["groups"][0]["poseVariation"].is_null());
}

#[tokio::test]
async fn pose_test_sheet_renders_every_probe_without_touching_the_session() {
    let d = tempfile::tempdir().unwrap();
    let seen: Arc<std::sync::Mutex<Vec<ragatta_core::AppState>>> = Arc::default();
    let mcp = rig_service(d.path(), seen.clone());
    let before = mcp.svc.bus.state();
    let req = serde_json::from_value(json!({ "asset_id": "RIG", "angle_deg": 30.0, "width": 64, "height": 80 })).unwrap();
    let r = body(mcp.pose_test_sheet(Parameters(req)).await.unwrap());
    assert_eq!(mcp.svc.bus.state(), before, "scene, library and history are untouched");
    let probes = r["probes"].as_array().unwrap();
    assert_eq!(probes.len(), 6, "two bones x three axes");
    let shin_x = probes.iter().find(|p| p["bone"] == "shin.L" && p["axis"] == "X").unwrap();
    assert_eq!((shin_x["node"].clone(), shin_x["nodeAxes"].clone()), (json!("Shin_L"), json!([0.0, 0.0, 1.0])), "canonical X lands on the node's Z");
    assert!(std::path::Path::new(r["png"].as_str().unwrap()).is_file() && std::path::Path::new(r["html"].as_str().unwrap()).is_file());
    let html = std::fs::read_to_string(r["html"].as_str().unwrap()).unwrap();
    assert!(html.contains("<b>head.Y</b>") && html.contains("Pose test sheet: RIG"), "{html}");

    let states = seen.lock().unwrap().clone();
    assert_eq!(states.len(), 12, "a -angle and a +angle render per probe");
    let probe = |i: usize| {
        let scene = states[i].active_scene().unwrap();
        assert_eq!(scene.placements.len(), 1, "the asset alone");
        assert_eq!(states[i].library, before.library);
        scene.pose(&states[i].library["RIG"], "probe").unwrap().bone_overrides.clone()
    };
    assert_eq!(probe(0), [("head".to_string(), [-30.0, 0.0, 0.0])].into());
    assert_eq!(probe(1), [("head".to_string(), [30.0, 0.0, 0.0])].into());
    assert_eq!(probe(11), [("shin.L".to_string(), [0.0, 0.0, 30.0])].into());

    let raw = serde_json::from_value(json!({ "asset_id": "RIG", "bones": ["Head_06"], "out_dir": "raw" })).unwrap();
    assert_eq!(mcp.pose_test_sheet(Parameters(raw)).await.unwrap().is_error, Some(false), "a raw node name the model has is fine");
    let missing = serde_json::from_value(json!({ "asset_id": "RIG", "bones": ["head", "hand.L"], "out_dir": "missing" })).unwrap();
    let missing = mcp.pose_test_sheet(Parameters(missing)).await.unwrap();
    assert_eq!(missing.is_error, Some(true));
    assert!(missing.content[0].as_text().unwrap().text.contains("hand.L"), "the missing node is named");
    for bad in [json!({ "asset_id": "RIG", "angle_deg": 0.0 }), json!({ "asset_id": "RIG", "bones": ["../x"] }), json!({ "asset_id": "NOPE" })] {
        assert_eq!(mcp.pose_test_sheet(Parameters(serde_json::from_value(bad.clone()).unwrap())).await.unwrap().is_error, Some(true), "{bad}");
    }
    let tools = mcp.tool_router.list_all();
    let schema = |name: &str| serde_json::to_value(&tools.iter().find(|t| t.name == name).unwrap().input_schema).unwrap();
    assert_eq!(schema("pose_test_sheet")["required"], json!(["asset_id"]));
    for tool in ["update_placement", "add_placement", "upsert_group"] {
        assert!(schema(tool)["properties"]["pose_variation"].is_object(), "{tool}");
    }
}
