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
