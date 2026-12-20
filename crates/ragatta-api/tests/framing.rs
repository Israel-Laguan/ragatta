//! F-033 frame_cut against a camera-dependent fake renderer: each placement is a 0.5 x 1.8 x 0.3 m box with landmarks, projected
//! through `frame::project` (the renderer-matched camera), so every report changes with the candidate camera.

use ragatta_api::service::{LoadSceneReq, Service};
use ragatta_capture::frame::{HEAD_TOP, PlacementObservation, project};
use ragatta_capture::{CaptureRequest, CaptureResult, Capturer, RuntimeError};
use ragatta_core::AppState;
use serde_json::{Value, json};

#[derive(Clone, Copy)]
struct Fake {
    eyes: bool,
    head: bool,
    /// Report a mesh-measured head top (`headTopSource: mesh`).
    mesh_top: bool,
}

impl Default for Fake {
    fn default() -> Self {
        Self { eyes: true, head: true, mesh_top: false }
    }
}

impl Capturer for Fake {
    fn capture(&self, _state: AppState, _req: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        unreachable!("framing only observes")
    }
    fn observe(&self, state: AppState, w: u32, h: u32) -> Result<Vec<PlacementObservation>, RuntimeError> {
        let scene = state.active_scene().unwrap();
        let cam = &state.active_camera;
        Ok(state
            .effective_placements()
            .into_iter()
            .filter(|p| p.visible)
            .map(|p| {
                let o = scene.world_transform(&p.id).unwrap().pos;
                let at = |x: f32, y: f32, z: f32| [o[0] + x, o[1] + y, o[2] + z];
                let corners: Vec<_> = (0..8).map(|i| at([-0.25, 0.25][i & 1], [0.0, 1.8][i >> 1 & 1], [-0.15, 0.15][i >> 2])).collect();
                let seen: Option<Vec<[f32; 2]>> = corners.iter().map(|&c| project(cam, w, h, c)).collect();
                let bounds = seen.and_then(|s| {
                    let px = |v: f32, size: u32| (v * size as f32).clamp(0.0, size as f32) as u32;
                    let (l, r) = (s.iter().map(|p| p[0]).fold(f32::MAX, f32::min), s.iter().map(|p| p[0]).fold(f32::MIN, f32::max));
                    let (t, b) = (s.iter().map(|p| p[1]).fold(f32::MAX, f32::min), s.iter().map(|p| p[1]).fold(f32::MIN, f32::max));
                    let bx = [px(l, w), px(t, h), px(r, w), px(b, h)];
                    (bx[2] > bx[0] && bx[3] > bx[1]).then_some(bx)
                });
                let area = bounds.map_or(0, |b| (b[2] - b[0]) * (b[3] - b[1]));
                let mut lm = vec![
                    ("upper_arm.L", at(0.2, 1.45, 0.0)),
                    ("upper_arm.R", at(-0.2, 1.45, 0.0)),
                    ("thigh.L", at(0.1, 0.9, 0.0)),
                    ("thigh.R", at(-0.1, 0.9, 0.0)),
                ];
                if self.head {
                    lm.push(("head", at(0.0, 1.6, 0.0)));
                }
                if self.eyes {
                    lm.extend([("eye.L", at(0.03, 1.65, 0.1)), ("eye.R", at(-0.03, 1.65, 0.1))]);
                }
                if self.mesh_top {
                    lm.push((HEAD_TOP, at(0.0, 1.85, 0.0)));
                }
                PlacementObservation {
                    id: p.id,
                    world_position: None,
                    contacts: None,
                    visible_px: area,
                    silhouette_px: area,
                    bounds,
                    landmarks: Some(lm.into_iter().map(|(k, v)| (k.to_string(), Some(v))).collect()),
                }
            })
            .collect())
    }
    fn shutdown(&self) {}
}

fn service(fake: Fake) -> (Service, tempfile::TempDir) {
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(fake, d.path().join("out"), d.path().join("blobs")).unwrap();
    let scene: Value = serde_json::from_str(include_str!("../../../docs/schemas/storyboard.example.json")).unwrap();
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    (svc, d)
}

fn frame(svc: &Service, cut: &str, v: Value) -> Result<Value, Value> {
    svc.frame_cut(cut.into(), serde_json::from_value(v).unwrap()).map_err(|e| e.body)
}

fn cut_camera(svc: &Service, cut: &str, anchor: &str) -> Value {
    let state = svc.bus.state();
    let c = state.active_scene().unwrap().cuts.iter().find(|c| c.id == cut).unwrap();
    json!(if anchor == "start" { &c.start.camera } else { &c.end.camera })
}

fn near(v: &Value, want: [f64; 3]) {
    assert!((0..3).all(|i| (v[i].as_f64().unwrap() - want[i]).abs() < 1e-5), "{v} != {want:?}");
}

fn residual(r: &Value, i: usize) -> f64 {
    r["diagnostics"]["residuals"][i]["error"].as_f64().unwrap()
}

#[test]
fn targets_land_in_order_on_only_the_destination_anchor_and_undo_in_one_step() {
    let (svc, _d) = service(Fake::default());
    let before = svc.bus.state();
    let (start, end) = (cut_camera(&svc, "wide", "start"), cut_camera(&svc, "wide", "end"));
    let targets = json!([{"placement_id":"actor","screen_u":0.4,"screen_v":0.55},{"placement_id":"partner","screen_u":0.6,"screen_v":0.55}]);
    let r = frame(&svc, "wide", json!({"anchor":"end","targets":targets,"width":160,"height":90})).unwrap();
    assert!(residual(&r, 0) < 0.02 && residual(&r, 1) < 0.02, "{}", r["diagnostics"]);
    let screen = |i: usize| r["diagnostics"]["residuals"][i]["screen"][0].as_f64().unwrap();
    assert!(screen(0) < screen(1), "actor stays left of partner");
    assert_eq!((r["frame"].clone(), r["anchor"].clone()), (json!(23), json!("end")));
    assert_eq!(r["diagnostics"]["eyeSource"], Value::Null);
    assert_eq!(r["diagnostics"]["headClearance"]["actor"], "unverified", "bone-estimated head tops are not a clearance guard");
    assert_eq!(r["diagnostics"]["marginViolations"], json!([]));

    let saved = cut_camera(&svc, "wide", "end");
    assert_eq!(saved, r["camera"]);
    assert_ne!(saved, end);
    assert_eq!((saved["focalLengthMm"].clone(), saved["rollDeg"].clone()), (end["focalLengthMm"].clone(), end["rollDeg"].clone()));
    // The view direction is kept: only the position moved.
    let dir = |c: &Value| [0, 1, 2].map(|i| c["target"][i].as_f64().unwrap() - c["pos"][i].as_f64().unwrap());
    assert!(dir(&saved).iter().zip(dir(&end)).all(|(a, b)| (a - b).abs() < 1e-4));
    assert_eq!(cut_camera(&svc, "wide", "start"), start);
    let after = svc.bus.state();
    assert_eq!(
        (after.active_camera.clone(), &after.active_scene().unwrap().placements),
        (before.active_camera.clone(), &before.active_scene().unwrap().placements)
    );
    assert_eq!(after.active_scene().unwrap().cuts[1], before.active_scene().unwrap().cuts[1], "other cuts are untouched");

    svc.undo().unwrap();
    assert_eq!(svc.bus.state(), before);
    svc.redo().unwrap();
    assert_eq!(cut_camera(&svc, "wide", "end"), saved);
}

#[test]
fn torso_fraction_and_landmark_targets() {
    let (svc, _d) = service(Fake::default());
    let r = frame(
        &svc,
        "wide",
        json!({"targets":[{"placement_id":"actor","landmark":"head","screen_u":0.5,"screen_v":0.3,"torso_height_frac":0.3}],"width":160,"height":90}),
    )
    .unwrap();
    let rec = &r["diagnostics"]["residuals"][0];
    assert!(residual(&r, 0) < 0.02, "{rec}");
    assert!((rec["torsoHeightFraction"].as_f64().unwrap() - 0.3).abs() < 0.02, "{rec}");
    // The report lists eyes too.
    let actor = r["report"]["placements"].as_array().unwrap().iter().find(|p| p["id"] == "actor").unwrap();
    assert!(actor["landmarks"]["eye.L"]["screen"].is_array(), "{actor}");
}

#[test]
fn unmet_margins_are_saved_and_reported() {
    let (svc, _d) = service(Fake::default());
    let start = cut_camera(&svc, "wide", "start");
    let r = frame(&svc, "wide", json!({"targets":[{"placement_id":"actor","screen_u":0.5,"screen_v":0.5,"torso_height_frac":0.9}],"width":160,"height":90}))
        .unwrap();
    let v = &r["diagnostics"]["marginViolations"][0];
    assert_eq!(v["placementId"], "actor");
    assert!(v["edges"].as_array().unwrap().contains(&json!("top")), "{v}");
    assert_ne!(cut_camera(&svc, "wide", "start"), start, "best effort is still saved");
}

#[test]
fn margins_dolly_back_when_distance_is_free() {
    let (svc, _d) = service(Fake::default());
    // Start so close that the actor overflows the frame.
    let close = json!({"pos":[1.0,0.9,1.0],"target":[1.0,0.9,0.0],"focalLengthMm":35});
    svc.dispatch(ragatta_core::Diff::SetCutCamera {
        cut_id: "wide".into(),
        anchor: ragatta_core::CutAnchorMode::Start,
        camera: serde_json::from_value(close).unwrap(),
    })
    .unwrap();
    let r = frame(&svc, "wide", json!({"targets":[{"placement_id":"actor","screen_u":0.5,"screen_v":0.5}],"margin":0.1,"width":160,"height":90})).unwrap();
    assert_eq!(r["diagnostics"]["marginViolations"], json!([]), "{}", r["diagnostics"]);
    assert!(residual(&r, 0) < 0.02);
    // Off centre: a box narrower than the room still needs to dolly when its near side crosses the margin.
    svc.undo().unwrap();
    let r = frame(&svc, "wide", json!({"targets":[{"placement_id":"actor","screen_u":0.15,"screen_v":0.5}],"margin":0.05,"width":160,"height":90})).unwrap();
    assert_eq!(r["diagnostics"]["marginViolations"], json!([]), "{}", r["diagnostics"]);
    assert!(residual(&r, 0) < 0.02, "{}", r["diagnostics"]);
}

#[test]
fn a_clipped_mesh_head_top_is_pulled_inside_and_a_bone_estimate_is_unverified() {
    let ask = json!({"targets":[{"placement_id":"actor","landmark":"eye.L","screen_u":0.5,"screen_v":0.08}],"margin":0.0,"width":160,"height":90});
    let (svc, _d) = service(Fake { mesh_top: true, ..Fake::default() });
    let r = frame(&svc, "wide", ask.clone()).unwrap();
    assert_eq!(r["diagnostics"]["headClearance"]["actor"], "ok", "{}", r["diagnostics"]);
    let actor = r["report"]["placements"].as_array().unwrap().iter().find(|p| p["id"] == "actor").unwrap().clone();
    assert_eq!((actor["headTopSource"].clone(), actor["headClipped"].clone()), (json!("mesh"), json!(false)));

    let (svc, _d) = service(Fake::default());
    let r = frame(&svc, "wide", ask).unwrap();
    assert_eq!(r["diagnostics"]["headClearance"]["actor"], "unverified");
    assert!(residual(&r, 0) < 0.02, "the bone estimate does not move the camera");
}

#[test]
fn pov_uses_eyes_then_head_and_fails_cleanly_without_either() {
    let ask =
        json!({"pov_placement_id":"partner","targets":[{"placement_id":"actor","landmark":"head","screen_u":0.5,"screen_v":0.5}],"width":160,"height":90});
    let (svc, _d) = service(Fake::default());
    let r = frame(&svc, "wide", ask.clone()).unwrap();
    assert_eq!(r["diagnostics"]["eyeSource"], "eyes");
    // Partner is at world x=2 (group `stage` at x=1, local x=1); eyes midpoint 1.65 m up, 0.1 m forward.
    near(&r["camera"]["pos"], [2.0, 1.65, 0.1]);
    assert!(residual(&r, 0) < 0.02, "{}", r["diagnostics"]);

    let (svc, _d) = service(Fake { eyes: false, ..Fake::default() });
    let r = frame(&svc, "wide", ask.clone()).unwrap();
    assert_eq!(r["diagnostics"]["eyeSource"], "head");
    near(&r["camera"]["pos"], [2.0, 1.6, 0.0]);

    let (svc, _d) = service(Fake { eyes: false, head: false, ..Fake::default() });
    let before = svc.bus.state();
    let e = frame(&svc, "wide", ask).unwrap_err();
    assert!(e["detail"].as_str().unwrap().contains("no evaluated eyes or head"), "{e}");
    assert_eq!(svc.bus.state(), before);
}

#[test]
fn a_frame_selects_the_evaluated_state_and_needs_an_explicit_anchor() {
    let (svc, _d) = service(Fake::default());
    let targets = json!([{"placement_id":"actor","screen_u":0.5,"screen_v":0.5}]);
    let e = frame(&svc, "close", json!({"frame":12,"targets":targets})).unwrap_err();
    assert!(e["detail"].as_str().unwrap().contains("anchor"), "{e}");
    let r = frame(&svc, "close", json!({"frame":12,"anchor":"start","targets":targets,"width":160,"height":90})).unwrap();
    assert_eq!((r["frame"].clone(), r["anchor"].clone()), (json!(12), json!("start")));
    assert_eq!(cut_camera(&svc, "close", "start"), r["camera"]);

    let before = svc.bus.state();
    for bad in [
        json!({"targets":[]}),
        json!({"targets":[{"placement_id":"actor","screen_u":1.5,"screen_v":0.5}]}),
        json!({"targets":[{"placement_id":"actor","screen_u":0.5,"screen_v":0.5,"landmark":"tail"}]}),
        json!({"targets":[{"placement_id":"ghost","screen_u":0.5,"screen_v":0.5}]}),
        json!({"targets":targets,"margin":0.5}),
    ] {
        assert!(frame(&svc, "close", bad.clone()).is_err(), "{bad}");
    }
    assert_eq!(svc.bus.state(), before);
}

#[test]
fn framed_anchor_and_group_edits_survive_reopen_export_and_stale_save() {
    let (svc, d) = service(Fake::default());
    let svc = svc.with_sessions_dir(d.path().join("sessions"));
    for asset in ragatta_core::load_library_file(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/test/test-library.json"))).unwrap() {
        svc.dispatch(ragatta_core::Diff::ImportAsset { asset }).unwrap();
    }
    let revision = svc.save_session("shots".into()).unwrap()["revision"].as_str().unwrap().to_owned();
    frame(&svc, "wide", json!({"anchor":"end","targets":[{"placement_id":"actor","screen_u":0.33,"screen_v":0.5}]})).unwrap();
    svc.apply_cut_overrides("wide".into(), serde_json::from_value(json!({"anchor":"start","group_id":"stage","visible":false})).unwrap()).unwrap();
    let cuts = svc.bus.state().active_scene().unwrap().cuts.clone();
    svc.save_session("shots".into()).unwrap();
    assert_eq!(svc.save_session_with_revision("shots".into(), Some(revision)).unwrap_err().status, 409);
    svc.open_session_with_options("shots".into(), true).unwrap();
    assert_eq!(svc.bus.state().active_scene().unwrap().cuts, cuts);
    let export = svc.export_scene(Default::default()).unwrap();
    let bundled = ragatta_core::load_scene_file(std::path::Path::new(export["scene"].as_str().unwrap())).unwrap();
    assert_eq!(bundled.cuts, cuts);
}

#[test]
fn t080_diagnostics_report_achievable_margins_and_conflicts() {
    let (svc, _dir) = service(Fake::default());
    let actor = json!({"id":"a","assetId":"box","transform":{"pos":[0,0,0],"rot":[0,0,0],"scale":[1,2,1]}});
    let cam = json!({"pos":[0,1,4],"target":[0,1,0],"focalLengthMm":35});
    let scene = json!({"schemaVersion":1,"id":"s","name":"s","placements":{"a":actor},"cuts":[{"id":"c","name":"c","order":0,"durationFrames":4,"deterministicSeed":1,"start":{"camera":cam},"end":{"camera":cam}}]});
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();

    // Target inside margin (0.02 < 0.1) triggers targetInsideMargin conflict and reports achievableMargins.
    let res = svc
        .frame_cut(
            "c".into(),
            serde_json::from_value(json!({"anchor":"start","margin":0.1,"targets":[{"placement_id":"a","screen_u":0.02,"screen_v":0.5}]})).unwrap(),
        )
        .unwrap();
    let diag = &res["diagnostics"];
    assert!(!diag["achievableMargins"].as_array().unwrap().is_empty());
    assert!(diag["conflicts"].as_array().unwrap().iter().any(|c| c["reason"] == "targetInsideMargin"));
}
