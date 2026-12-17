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
async fn path_only_skips_readback_for_both_tools() {
    let d = tempfile::tempdir().unwrap();
    let service = Service::new(NoFile, d.path().join("out"), d.path().join("blobs")).unwrap();
    let scene = serde_json::from_str(include_str!("../../../../docs/schemas/storyboard.example.json")).unwrap();
    service.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    let mcp = RagattaMcp::new(Arc::new(service));
    let before = mcp.svc.bus.state();
    for path_only in [true, false] {
        let photo = serde_json::from_value(json!({"path_only":path_only})).unwrap();
        let still = serde_json::from_value(json!({"cut_id":"wide","path_only":path_only})).unwrap();
        for result in [mcp.capture_photo(Parameters(photo)).await, mcp.capture_still(Parameters(still)).await] {
            let result = result.unwrap();
            assert_eq!(result.is_error, Some(!path_only));
            assert_eq!(result.content.len(), 1);
            let text = &result.content[0].as_text().unwrap().text;
            assert!(text.contains(if path_only { "fake" } else { "preview" }), "{text}");
            assert_eq!(mcp.svc.bus.state(), before);
        }
    }
}
