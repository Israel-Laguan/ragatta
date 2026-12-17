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
