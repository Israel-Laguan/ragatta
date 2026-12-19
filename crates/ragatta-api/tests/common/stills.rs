use super::*;
use ragatta_api::service::{ApiResult, CutAnchorReq};
use serde_json::Value;

fn still(svc: &Service, args: Value) -> ApiResult {
    svc.capture_still(serde_json::from_value(args).unwrap())
}

#[test]
fn preflight_and_one_frame_stills_preserve_history_and_session() {
    let fake = Fake::default();
    let (svc, d) = service(fake.clone());
    let svc = svc.with_sessions_dir(d.path().join("sessions"));
    let capture = |args| still(&svc, args);
    assert_eq!(capture(json!({"cut_id":"CUT-A"})).unwrap_err().status, 409);
    with_moving_cut(&svc, 1);
    svc.save_session("shot".into()).unwrap();
    let original = svc.bus.state();
    svc.switch_cut("CUT-A".into(), CutAnchorReq { anchor: Some("end".into()) }).unwrap();
    let before = svc.bus.state();
    for args in [
        json!({"cut_id":"CUT-A","anchor":"middle"}),
        json!({"cut_id":"CUT-A","anchor":"start","frame":0}),
        json!({"cut_id":"CUT-A","frame":1}),
        json!({"cut_id":"CUT-A","out_path":"../escape.png"}),
        json!({"cut_id":"CUT-A","pass":"bad"}),
        json!({"cut_id":"../escape"}),
    ] {
        assert_eq!(capture(args.clone()).unwrap_err().status, 400, "{args}");
    }
    assert_eq!(capture(json!({"cut_id":"unknown"})).unwrap_err().status, 404);
    assert!(fake.seen.lock().unwrap().is_empty());
    for args in [json!({"cut_id":"CUT-A"}), json!({"cut_id":"CUT-A","anchor":"end"}), json!({"cut_id":"CUT-A","frame":0})] {
        let v = capture(args).unwrap();
        assert_eq!(v["frame"], 0);
        assert_eq!(v["width"], 320);
        assert_eq!(v["height"], 180);
        assert_eq!(v["warnings"], json!([]));
    }
    assert_eq!(*fake.camera_x.lock().unwrap(), [0.0, 0.0, 0.0]);
    assert_eq!(svc.bus.state(), before);
    assert_eq!(svc.list_sessions().unwrap()["current"], "shot");
    svc.undo().unwrap();
    assert_eq!(svc.bus.state(), original);
    svc.redo().unwrap();
    assert_eq!(svc.bus.state(), before);
    let mut scene = before.active_scene().unwrap().clone();
    scene.cuts.push(scene.cuts[0].clone());
    svc.dispatch(Diff::LoadScene { scene }).unwrap();
    assert_eq!(capture(json!({"cut_id":"CUT-A"})).unwrap_err().status, 400);
    assert_eq!(fake.seen.lock().unwrap().len(), 3);
}

#[test]
fn reports_only_visible_dependencies_in_the_evaluated_frame() {
    let (svc, d) = service(Fake::default());
    for (id, uri) in [("box", "builtin:box"), ("room", "builtin:room"), ("fx", "builtin:sprite"), ("gone", d.path().join("missing.glb").to_str().unwrap())] {
        let asset = serde_json::from_value(json!({"id":id,"name":id,"sourceUri":uri})).unwrap();
        svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    }
    let mut scene: Value = serde_json::from_str(include_str!("../../../../docs/schemas/storyboard.example.json")).unwrap();
    scene["placements"]["actor"]["assetId"] = json!("gone");
    scene["placements"]["room"] = json!({"id":"room","assetId":"room"});
    scene["placements"]["box"] = json!({"id":"box","assetId":"box"});
    scene["placements"]["fx"] = json!({"id":"fx","assetId":"fx"});
    scene["cuts"][1]["end"]["placements"]["actor"]["visible"] = json!(false);
    scene["cuts"][1]["end"]["placements"]["partner"] = json!({"visible":false});
    svc.load_scene(LoadSceneReq { scene: Some(scene), path: None }).unwrap();
    let snapshot = svc.bus.state();
    let start = still(&svc, json!({"cut_id":"close"})).unwrap();
    let warnings = start["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 3);
    assert_eq!(warnings[0]["reason"], "missingSource");
    assert_eq!(warnings[0]["placementId"], "actor");
    assert_eq!(warnings[1]["reason"], "missingPoseOrClip");
    assert_eq!(warnings[1]["value"], "seated");
    assert_eq!(warnings[2]["reason"], "missingAsset");
    assert_eq!(warnings[2]["assetId"], "TEST-CESIUMMAN");
    assert_eq!(still(&svc, json!({"cut_id":"close","anchor":"end"})).unwrap()["warnings"], json!([]));
    assert_eq!(svc.bus.state(), snapshot);
    svc.upsert_group("stage".into(), serde_json::from_value(json!({"visible":false})).unwrap()).unwrap();
    assert_eq!(still(&svc, json!({"cut_id":"close"})).unwrap()["warnings"], json!([]));
}

#[test]
fn failed_capture_keeps_the_diagnostics_and_live_state() {
    let (svc, _d) = service(Fake { fail_with_unsupported: true, ..Default::default() });
    let scene = serde_json::from_str(include_str!("../../../../docs/schemas/storyboard.example.json")).unwrap();
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    let before = svc.bus.state();
    let error = still(&svc, json!({"cut_id":"close","frame":12})).unwrap_err();
    assert_eq!(error.body["error"], "capture");
    assert_eq!(error.body["warnings"][0]["reason"], "missingAsset");
    assert_eq!(svc.bus.state(), before);
}
