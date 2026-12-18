//! T-057 sockets and T-062 lookAt/aimAt through update_placement and set_cut_override (no renderer needed).

use ragatta_api::service::{LoadSceneReq, Service};
use ragatta_capture::{CaptureRequest, CaptureResult, Capturer, RuntimeError};
use ragatta_core::{AppState, AssetDef, Diff, SceneDoc};
use serde_json::{Value, json};

struct NoRender;

impl Capturer for NoRender {
    fn capture(&self, _state: AppState, _req: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        unreachable!()
    }
    fn shutdown(&self) {}
}

/// The storyboard fixture with calibrated stand-ins for its two rigs and a `gun` box placement.
fn service() -> (Service, tempfile::TempDir) {
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(NoRender, d.path().join("out"), d.path().join("blobs")).unwrap();
    let bones = json!({ "hand.R": "Hand_R", "neck": "Neck", "head": "Head", "upper_arm.R": "Arm_R" });
    for (id, uri) in [("TEST-RIGGEDFIGURE", "rig.glb"), ("TEST-CESIUMMAN", "man.glb"), ("BOX", "builtin:box")] {
        let asset: AssetDef =
            serde_json::from_value(json!({ "id": id, "name": id, "sourceUri": uri, "boneMap": if uri == "builtin:box" { json!({}) } else { bones.clone() } }))
                .unwrap();
        svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    }
    let scene: Value = serde_json::from_str(include_str!("../../../docs/schemas/storyboard.example.json")).unwrap();
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    svc.add_placement(serde_json::from_value(json!({ "id": "gun", "asset_id": "BOX" })).unwrap()).unwrap();
    (svc, d)
}

fn update(svc: &Service, id: &str, v: Value) -> Result<Value, Value> {
    svc.update_placement(id.into(), serde_json::from_value(v).unwrap()).map_err(|e| e.body)
}

fn cut_override(svc: &Service, placement: &str, v: Value) -> Result<Value, Value> {
    svc.set_cut_override("wide".into(), placement.into(), serde_json::from_value(v).unwrap()).map_err(|e| e.body)
}

fn scene(svc: &Service) -> SceneDoc {
    svc.bus.state().active_scene().unwrap().clone()
}

#[test]
fn update_placement_sets_merges_clears_and_undoes_rigging() {
    let (svc, _d) = service();
    let before = scene(&svc);
    let r = update(&svc, "actor", json!({ "sockets": [{ "joint": "hand.R", "placementId": "gun", "offsetM": [0, 0.02, 0] }] })).unwrap();
    assert_eq!(r["placement"]["sockets"][0]["placementId"], "gun");
    let r = update(&svc, "actor", json!({ "look_at": { "target": "partner:head", "weight": 0.5 } })).unwrap();
    assert_eq!(r["placement"]["sockets"].as_array().unwrap().len(), 1, "an omitted field keeps its value");
    assert_eq!(r["placement"]["lookAt"]["joints"], json!(["neck", "head"]));
    let r = update(&svc, "actor", json!({ "aim_at": { "joint": "upper_arm.R", "target": [1, 1.4, -3] }, "look_at": null })).unwrap();
    assert!(r["placement"].get("lookAt").is_none(), "null clears lookAt");
    assert_eq!(r["placement"]["aimAt"]["axis"], "+Y");

    // Each edit is one undo step, back to the untouched scene.
    for _ in 0..3 {
        svc.undo().unwrap();
    }
    assert_eq!(scene(&svc), before);
    svc.redo().unwrap();
    assert_eq!(scene(&svc).placements["actor"].sockets.len(), 1);
}

#[test]
fn invalid_rigging_is_rejected_and_changes_nothing() {
    let (svc, _d) = service();
    update(&svc, "actor", json!({ "sockets": [{ "joint": "hand.R", "placementId": "gun" }] })).unwrap();
    let before = scene(&svc);
    let cases = [
        ("actor", json!({ "sockets": [{ "joint": "hand.R", "placementId": "nope" }] }), "nope"),
        ("actor", json!({ "sockets": [{ "joint": "tail", "placementId": "gun" }] }), "tail"),
        ("partner", json!({ "sockets": [{ "joint": "hand.R", "placementId": "gun" }] }), "both"),
        ("partner", json!({ "look_at": { "target": "actor:tail" } }), "tail"),
        ("partner", json!({ "look_at": { "target": "partner:head" } }), "own bone"),
        ("partner", json!({ "aim_at": { "joint": "upper_arm.R", "target": [0, 1, 0], "axis": "up" } }), "axis"),
        // actor holds the gun and partner aims at actor's hand; actor then looking at partner closes a loop.
        ("actor", json!({ "look_at": { "target": "partner:head" }, "transform": { "pos": [9, 9, 9] } }), "cycle"),
    ];
    update(&svc, "partner", json!({ "aim_at": { "joint": "upper_arm.R", "target": "actor:hand.R" } })).unwrap();
    let before_cycle = scene(&svc);
    for (id, body, why) in cases {
        let e = update(&svc, id, body.clone()).expect_err(&body.to_string());
        assert!(e.to_string().contains(why), "{body}: {e}");
        assert_eq!(scene(&svc), before_cycle, "{body} changed the scene");
    }
    // Removing a placement that a socket or target still references is rejected too.
    let e = svc.remove_placement("gun".into()).map_err(|e| e.body).expect_err("gun is socketed");
    assert!(e.to_string().contains("gun"), "{e}");
    assert_ne!(before, before_cycle);
}

#[test]
fn cut_overrides_set_null_clear_unset_and_reject_cycles() {
    let (svc, _d) = service();
    update(&svc, "actor", json!({ "sockets": [{ "joint": "hand.R", "placementId": "gun" }], "look_at": { "target": [0, 1.6, 3] } })).unwrap();
    let r = cut_override(&svc, "actor", json!({ "sockets": [], "look_at": null })).unwrap();
    assert_eq!(r["override"]["sockets"], json!([]));
    assert_eq!(r["override"]["lookAt"], Value::Null);
    assert!(r["override"].as_object().unwrap().contains_key("lookAt"), "an explicit null is kept: it clears the base lookAt here");
    let anchor = |svc: &Service| scene(svc).cuts.iter().find(|c| c.id == "wide").unwrap().start.placements.get("actor").cloned();
    assert_eq!(anchor(&svc).unwrap().look_at, Some(None));

    let r = cut_override(&svc, "actor", json!({ "unset": ["look_at"], "aim_at": { "joint": "upper_arm.R", "target": "partner:neck" } })).unwrap();
    assert!(r["override"].get("lookAt").is_none(), "unset falls back to the base");
    assert_eq!(r["override"]["aimAt"]["target"], "partner:neck");
    assert!(cut_override(&svc, "actor", json!({ "sockets": [], "unset": ["sockets"] })).is_err(), "set and unset at once");

    // partner aims at actor at this anchor only, while actor aims at partner: a cycle that exists only in the cut.
    let before = scene(&svc);
    let e = cut_override(&svc, "partner", json!({ "aim_at": { "joint": "upper_arm.R", "target": "actor:hand.R" } })).unwrap_err();
    assert!(e.to_string().contains("cycle") && e.to_string().contains("cut `wide` start"), "{e}");
    assert_eq!(scene(&svc), before);

    svc.undo().unwrap();
    assert_eq!(anchor(&svc).unwrap().look_at, Some(None), "undo restores the earlier override");
}

#[test]
fn batches_are_judged_by_their_final_state_and_group_deletes_and_clones_respect_sockets() {
    let (svc, _d) = service();
    update(&svc, "actor", json!({ "sockets": [{ "joint": "hand.R", "placementId": "gun" }] })).unwrap();
    let ups = |v: Value| svc.update_placements(serde_json::from_value(v).unwrap()).map_err(|e| e.body);

    // Hand the gun to partner, receiver first: valid once the whole batch has applied.
    ups(json!({ "updates": [
        { "id": "partner", "sockets": [{ "joint": "hand.R", "placementId": "gun" }] },
        { "id": "actor", "sockets": [] }
    ] }))
    .unwrap();
    assert_eq!(scene(&svc).placements["partner"].sockets.len(), 1);
    // A batch whose final state is still invalid is rejected whole.
    let before = scene(&svc);
    let e = ups(json!({ "updates": [{ "id": "actor", "sockets": [{ "joint": "hand.R", "placementId": "gun" }] }, { "id": "partner", "look_at": null }] }))
        .unwrap_err();
    assert!(e.to_string().contains("both"), "{e}");
    assert_eq!(scene(&svc), before);

    // A clone of the holder holds no prop (one socket parent per prop); the original keeps it.
    let r = svc.clone_placement(serde_json::from_value(json!({ "id": "partner", "new_id": "partner2" })).unwrap()).unwrap();
    assert!(scene(&svc).placements["partner2"].sockets.is_empty(), "{r}");
    assert_eq!(scene(&svc).placements["partner"].sockets.len(), 1);

    // Deleting a group with a referenced member is rejected; the holder and its prop removed together in either order is fine.
    svc.upsert_group("props".into(), serde_json::from_value(json!({ "members": ["gun"] })).unwrap()).unwrap();
    let before = scene(&svc);
    let e = svc.remove_group("props".into(), serde_json::from_value(json!({ "delete_members": true })).unwrap()).map_err(|e| e.body).unwrap_err();
    assert!(e.to_string().contains("gun"), "{e}");
    assert_eq!(scene(&svc), before);
    svc.remove_placements(serde_json::from_value(json!({ "ids": ["gun", "partner"] })).unwrap()).unwrap();
    assert!(!scene(&svc).placements.contains_key("gun"));
}
