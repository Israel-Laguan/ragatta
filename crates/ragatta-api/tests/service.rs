//! `Service` against a fake `Capturer`: no Bevy, no GPU, no glTF assets.

use ragatta_api::service::{CapturePhotoReq, LoadSceneReq, Service};
use ragatta_capture::{CaptureRequest, CaptureResult, Capturer, RuntimeError};
use ragatta_core::AppState;
use serde_json::json;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Fake {
    seen: Arc<Mutex<Vec<CaptureRequest>>>,
    fail_with_unsupported: bool,
}

impl Capturer for Fake {
    fn capture(&self, _state: AppState, req: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        if self.fail_with_unsupported {
            return Err(RuntimeError::UnsupportedPass(req.pass));
        }
        self.seen.lock().unwrap().push(req.clone());
        Ok(CaptureResult { path: req.out_path, width: req.width, height: req.height, pass: req.pass, sha256: "fake".into() })
    }
    fn shutdown(&self) {}
}

fn service(fake: Fake) -> (Service, tempfile::TempDir) {
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(fake, d.path().join("out"), d.path().join("blobs")).unwrap();
    (svc, d)
}

fn with_scene(svc: &Service) {
    let scene = json!({ "schemaVersion": 1, "id": "S", "name": "s", "renderWidth": 640, "renderHeight": 360 });
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
}

fn photo(out_path: &str) -> CapturePhotoReq {
    CapturePhotoReq { out_path: Some(out_path.into()), ..Default::default() }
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
