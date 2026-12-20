//! T-060 / T-064: frame report and capture overlay against a fake renderer (no Bevy, no GPU).

use ragatta_api::service::{LoadSceneReq, Service};
use ragatta_capture::blob::sha256_hex;
use ragatta_capture::frame::PlacementObservation;
use ragatta_capture::{CaptureRequest, CaptureResult, Capturer, RuntimeError};
use ragatta_core::{AppState, state_at};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Fake {
    captured: Arc<Mutex<Vec<AppState>>>,
    observed: Arc<Mutex<Vec<AppState>>>,
    fail_observe: bool,
}

impl Capturer for Fake {
    fn capture(&self, state: AppState, req: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        self.captured.lock().unwrap().push(state);
        std::fs::create_dir_all(req.out_path.parent().unwrap())?;
        image::RgbaImage::from_pixel(req.width, req.height, image::Rgba([0, 0, 0, 255])).save(&req.out_path).unwrap();
        let sha256 = sha256_hex(&std::fs::read(&req.out_path)?);
        Ok(CaptureResult { path: req.out_path, width: req.width, height: req.height, pass: req.pass, sha256 })
    }
    /// Half of each placement's silhouette is visible; the head sits 1.7 m above its evaluated position.
    fn observe(&self, state: AppState, _w: u32, _h: u32) -> Result<Vec<PlacementObservation>, RuntimeError> {
        if self.fail_observe {
            return Err(RuntimeError::Asset("model failed to load".into()));
        }
        let seen = state.effective_placements().into_iter().filter(|p| p.visible);
        let out = seen
            .map(|p| {
                let head = [p.transform.pos[0], p.transform.pos[1] + 1.7, p.transform.pos[2]];
                PlacementObservation {
                    id: p.id,
                    world_position: None,
                    contacts: None,
                    visible_px: 50,
                    silhouette_px: 100,
                    bounds: Some([10, 10, 50, 40]),
                    landmarks: Some([("head".to_string(), Some(head)), ("neck".to_string(), None)].into()),
                }
            })
            .collect();
        self.observed.lock().unwrap().push(state);
        Ok(out)
    }
    fn shutdown(&self) {}
}

fn service(fake: Fake) -> (Service, tempfile::TempDir) {
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(fake, d.path().join("out"), d.path().join("blobs")).unwrap();
    let mut scene: Value = serde_json::from_str(include_str!("../../../docs/schemas/storyboard.example.json")).unwrap();
    // The two anchors must differ, or a report for the wrong one could not be told apart.
    scene["cuts"][1]["end"]["camera"]["pos"] = json!([3.0, 1.0, 3.0]);
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    (svc, d)
}

#[test]
fn report_follows_capture_still_selection_and_changes_nothing() {
    let fake = Fake::default();
    let (svc, _d) = service(fake.clone());
    let before = svc.bus.state();
    let report = |v: Value| svc.frame_report(serde_json::from_value(v).unwrap());

    let r = report(json!({"cut_id":"close","frame":12,"width":64,"height":48})).unwrap();
    assert_eq!((r["cutId"].clone(), r["frame"].clone(), r["width"].clone(), r["height"].clone()), (json!("close"), json!(12), json!(64), json!(48)));
    let ids: Vec<_> = r["placements"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids, ["actor", "partner"]);
    let p = &r["placements"][0];
    assert_eq!(p["visibleFraction"], 0.5);
    assert_eq!(p["bounds"], json!({"left":0.1563,"top":0.2083,"right":0.7813,"bottom":0.8333}));
    assert!(p["landmarks"]["neck"].is_null() && p["unavailable"]["landmarks.neck"] == "missingBone");
    assert!(p["torsoHeightFraction"].is_null(), "shoulders and hips are absent");

    // The renderer saw the same evaluated state a capture would.
    assert_eq!(*fake.observed.lock().unwrap().last().unwrap(), state_at(&before, "close", 12).unwrap());
    // Default size is the scene's; anchors resolve like capture_still.
    let scene = before.active_scene().unwrap();
    let d = report(json!({"cut_id":"close","anchor":"end"})).unwrap();
    assert_eq!((d["frame"].clone(), d["width"].clone(), d["height"].clone()), (json!(23), json!(scene.render_width), json!(scene.render_height)));
    assert_eq!(*fake.observed.lock().unwrap().last().unwrap(), state_at(&before, "close", 23).unwrap());
    assert_eq!(report(json!({"cut_id":"close"})).unwrap()["frame"], 0);
    assert_eq!(*fake.observed.lock().unwrap().last().unwrap(), state_at(&before, "close", 0).unwrap());
    assert_ne!(state_at(&before, "close", 0).unwrap(), state_at(&before, "close", 23).unwrap(), "the anchors are distinguishable");

    for bad in [
        json!({"cut_id":"close","frame":24}),
        json!({"cut_id":"close","anchor":"end","frame":1}),
        json!({"cut_id":"close","anchor":"mid"}),
        json!({"cut_id":"nope"}),
    ] {
        assert!((400..500).contains(&report(bad).unwrap_err().status));
    }
    assert!(fake.captured.lock().unwrap().is_empty(), "a report renders nothing to disk");
    assert_eq!(svc.bus.state(), before);
}

#[test]
fn overlay_is_opt_in_and_drawn_from_the_report() {
    let fake = Fake::default();
    let (svc, d) = service(fake.clone());
    let still = |extra: Value| {
        let mut a = json!({"cut_id":"close","frame":12,"width":64,"height":48,"out_path":"shot.png"});
        a.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        svc.capture_still(serde_json::from_value(a).unwrap())
    };
    let plain = still(json!({})).unwrap();
    assert!(fake.observed.lock().unwrap().is_empty(), "no overlay, no observation");
    assert_eq!(still(json!({"overlay":false})).unwrap()["sha256"], plain["sha256"], "the default hash is unchanged");

    let drawn = still(json!({"overlay":true})).unwrap();
    assert_ne!(drawn["sha256"], plain["sha256"]);
    let path = d.path().join("out/shot.png");
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(drawn["sha256"], sha256_hex(&bytes));

    let report = svc.frame_report(serde_json::from_value(json!({"cut_id":"close","frame":12,"width":64,"height":48})).unwrap()).unwrap();
    let img = image::load_from_memory(&bytes).unwrap().to_rgba8();
    for p in report["placements"].as_array().unwrap() {
        let b = &p["bounds"];
        let (x0, y0) = ((b["left"].as_f64().unwrap() * 64.0).round() as u32, (b["top"].as_f64().unwrap() * 48.0).round() as u32);
        let (x1, y1) = ((b["right"].as_f64().unwrap() * 64.0).round() as u32, (b["bottom"].as_f64().unwrap() * 48.0).round() as u32);
        let rgb = |x, y| img.get_pixel(x, y).0[..3].to_vec();
        for (x, y) in [(x0, y0 + 15), (x1, y0 + 15), (x0 + 15, y0), (x0 + 15, y1)] {
            assert_eq!(rgb(x, y), [0, 230, 90], "box edge of {} at {x},{y}", p["id"]);
        }
        // The ID's first glyph ("A" and "P" both light their top row's middle pixel) starts 2 px inside the box.
        assert_eq!(rgb(x0 + 3, y0 + 2), [0, 230, 90]);
    }
    assert_eq!(fake.observed.lock().unwrap().len(), 2, "one observation for the overlay, one for the report");

    let depth = still(json!({"overlay":true,"pass":"depth"})).unwrap_err();
    assert_eq!(depth.status, 400);
}

#[test]
fn overlay_failures_keep_the_dependency_warnings() {
    let (svc, _d) = service(Fake { fail_observe: true, ..Default::default() });
    let still =
        |overlay| svc.capture_still(serde_json::from_value(json!({"cut_id":"close","width":64,"height":48,"overlay":overlay,"out_path":"x.png"})).unwrap());
    assert!(still(false).is_ok(), "observation is only needed for the overlay");
    let error = still(true).unwrap_err();
    // The fixture has no asset library, so each placement carries a missingAsset warning.
    assert_eq!(error.body["warnings"][0]["reason"], "missingAsset");
}
