//! T-056 face_placement and T-058 apply_cut_overrides on the storyboard fixture (no renderer needed).

use ragatta_api::service::{LoadSceneReq, Service};
use ragatta_capture::{CaptureRequest, CaptureResult, Capturer, RuntimeError};
use ragatta_core::{AppState, Diff, GroupDef, Transform3D};
use serde_json::{Value, json};
use std::f32::consts::FRAC_PI_2;

struct NoRender;

impl Capturer for NoRender {
    fn capture(&self, _state: AppState, _req: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        unreachable!()
    }
    fn shutdown(&self) {}
}

fn service() -> (Service, tempfile::TempDir) {
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(NoRender, d.path().join("out"), d.path().join("blobs")).unwrap();
    let scene: Value = serde_json::from_str(include_str!("../../../docs/schemas/storyboard.example.json")).unwrap();
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    (svc, d)
}

fn face(svc: &Service, id: &str, v: Value) -> Result<Value, Value> {
    svc.face_placement(id.into(), serde_json::from_value(v).unwrap()).map_err(|e| e.body)
}

fn bulk(svc: &Service, cut: &str, v: Value) -> Result<Value, Value> {
    svc.apply_cut_overrides(cut.into(), serde_json::from_value(v).unwrap()).map_err(|e| e.body)
}

fn world(svc: &Service, id: &str) -> Transform3D {
    svc.bus.state().active_scene().unwrap().world_transform(id).unwrap()
}

/// Heading (radians from +Z toward +X) of a local axis under a world transform.
fn heading(t: &Transform3D, axis: [f32; 3]) -> f32 {
    // Rotating the point `axis` with a unit-scale, zero-position transform gives the rotated axis.
    let f = Transform3D { scale: [1.0; 3], ..t.clone() }.compose(&Transform3D { pos: axis, ..Default::default() }).pos;
    let f = [f[0] - t.pos[0], f[2] - t.pos[2]];
    f[0].atan2(f[1])
}

fn rotate_stage(svc: &Service, rot: [f32; 3], scale: [f32; 3]) {
    let group =
        GroupDef { id: "stage".into(), name: String::new(), transform: Transform3D { pos: [1.0, 0.0, 0.0], rot, scale }, visible: true, pose_variation: None };
    svc.dispatch(Diff::UpsertGroup { scene_id: svc.bus.state().active_scene_id.unwrap(), group }).unwrap();
}

#[test]
fn faces_points_placements_and_cameras_by_yaw_only() {
    let (svc, _d) = service();
    rotate_stage(&svc, [0.0, 0.4, 0.0], [2.0; 3]);
    let local = svc.bus.state().active_scene().unwrap().placements["partner"].transform.clone();
    let r = face(&svc, "partner", json!({"scope":"base","point":[0.0,5.0,9.0]})).unwrap();
    assert_eq!(r["forwardAxisFallback"], true);
    let w = world(&svc, "partner");
    let want = (0.0 - w.pos[0]).atan2(9.0 - w.pos[2]);
    assert!((heading(&w, [0.0, 0.0, 1.0]) - want).abs() < 1e-4);
    let now = svc.bus.state().active_scene().unwrap().placements["partner"].transform.clone();
    assert_eq!((now.pos, now.scale), (local.pos, local.scale), "group-local position and scale are kept");
    assert!(now.rot[0].abs() < 1e-5 && now.rot[2].abs() < 1e-5);

    // Another placement, at its base position.
    face(&svc, "partner", json!({"scope":"base","target_placement_id":"actor"})).unwrap();
    let (a, p) = (world(&svc, "actor").pos, world(&svc, "partner"));
    assert!((heading(&p, [0.0, 0.0, 1.0]) - (a[0] - p.pos[0]).atan2(a[2] - p.pos[2])).abs() < 1e-4);

    // A cut frame's camera.
    face(&svc, "partner", json!({"scope":"base","camera":{"cut_id":"wide","anchor":"end"}})).unwrap();
    let p = world(&svc, "partner");
    assert!((heading(&p, [0.0, 0.0, 1.0]) - (1.5 - p.pos[0]).atan2(5.0 - p.pos[2])).abs() < 1e-4);
}

#[test]
fn a_known_forward_axis_is_used() {
    let (svc, _d) = service();
    let asset =
        serde_json::from_value(json!({"id":"TEST-CESIUMMAN","name":"Cesium","kind":"Character","sourceUri":"x.glb","forwardAxis":[1.0,0.0,0.0]})).unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    let r = face(&svc, "partner", json!({"scope":"base","point":[2.0,0.0,-5.0]})).unwrap();
    assert_eq!((r["forwardAxisFallback"].clone(), r["forwardAxis"].clone()), (json!(false), json!([1.0, 0.0, 0.0])));
    assert!((heading(&world(&svc, "partner"), [1.0, 0.0, 0.0]) - std::f32::consts::PI).abs() < 1e-4);
}

#[test]
fn cut_scope_edits_only_that_anchor_override() {
    let (svc, _d) = service();
    let before = svc.bus.state();
    let r = face(&svc, "actor", json!({"scope":"cut","cut_id":"close","anchor":"end","point":[5.5,0.0,0.0]})).unwrap();
    assert_eq!((r["cutId"].clone(), r["anchor"].clone()), (json!("close"), json!("end")));
    let after = svc.bus.state();
    let (old, new) = (before.active_scene().unwrap(), after.active_scene().unwrap());
    let ovr = &new.cuts[1].end.placements["actor"];
    // Override pos [0.5,0,0] in group `stage` at x=1: world x=1.5, so +X is a quarter turn.
    let t = ovr.transform.as_ref().unwrap();
    assert_eq!((t.pos, ovr.pose_or_anim.as_deref()), ([0.5, 0.0, 0.0], Some("seated")));
    assert!((t.rot[1] - FRAC_PI_2).abs() < 1e-4, "{t:?}");
    assert_eq!((&new.placements, &new.cuts[1].start, &new.cuts[0]), (&old.placements, &old.cuts[1].start, &old.cuts[0]));
    svc.undo().unwrap();
    assert_eq!(svc.bus.state(), before);
}

#[test]
fn cut_scope_faces_from_where_a_path_puts_the_placement() {
    let (svc, _d) = service();
    // A zero-speed path holds the actor at local [4,0,0] (world [5,0,0] in group `stage`) over the start anchor.
    let beat =
        json!({"kind":"placement_path","id":"hold","placementId":"actor","startFrame":0,"endFrame":12,"waypoints":[[4.0,0.0,0.0]],"speedMetersPerSec":0});
    svc.dispatch(Diff::UpsertBeat { cut_id: "close".into(), beat: serde_json::from_value(beat).unwrap() }).unwrap();
    let r = face(&svc, "actor", json!({"scope":"cut","cut_id":"close","point":[5.0,0.0,5.0]})).unwrap();
    assert!(r["transform"]["rot"][1].as_f64().unwrap().abs() < 1e-4, "straight ahead from the path position: {r}");
    assert_eq!(r["transform"]["pos"], json!([0.5, 0.0, 0.0]), "the authored override position is kept");
    assert_eq!(r["warnings"][0]["reason"], "placementPathOverridesPosition");
}

#[test]
fn a_half_turn_in_a_rotated_group_stays_a_yaw() {
    let (svc, _d) = service();
    rotate_stage(&svc, [0.0, 0.4, 0.0], [1.0; 3]);
    let r = face(&svc, "partner", json!({"scope":"cut","cut_id":"wide","anchor":"end","point":[2.0,0.0,-9.0]})).unwrap();
    let rot = &r["transform"]["rot"];
    assert!(rot[0].as_f64().unwrap().abs() < 1e-4 && rot[2].as_f64().unwrap().abs() < 1e-4, "no pitch or roll components: {rot}");
    // And the yaw itself: the world forward points at the target, and the local yaw is that heading less the group's 0.4.
    let state = svc.bus.state();
    let scene = state.active_scene().unwrap();
    let local = scene.cuts[0].end.placements["partner"].transform.clone().unwrap();
    let world = scene.groups["stage"].transform.compose(&local);
    let want = (2.0 - world.pos[0]).atan2(-9.0 - world.pos[2]);
    assert!((heading(&world, [0.0, 0.0, 1.0]) - want).abs() < 1e-4, "faces the target");
    let wrap = |a: f32| (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    assert!(wrap(local.rot[1] - (want - 0.4)).abs() < 1e-4, "local yaw {} vs {}", local.rot[1], want - 0.4);
}

#[test]
fn invalid_facing_requests_change_nothing() {
    let (svc, _d) = service();
    let before = svc.bus.state();
    for (id, bad) in [
        ("actor", json!({"scope":"base","point":[1.0,4.0,0.0]})),
        ("actor", json!({"scope":"base","point":[1.0,0.0,5.0],"target_placement_id":"partner"})),
        ("actor", json!({"scope":"base"})),
        ("actor", json!({"scope":"cut","point":[3.0,0.0,0.0]})),
        ("actor", json!({"scope":"base","cut_id":"close","point":[3.0,0.0,0.0]})),
        ("ghost", json!({"scope":"base","point":[3.0,0.0,0.0]})),
        ("actor", json!({"scope":"base","target_placement_id":"ghost"})),
    ] {
        assert!(face(&svc, id, bad.clone()).is_err(), "{bad}");
    }
    let e = face(&svc, "actor", json!({"scope":"base","point":[1.0,4.0,0.0]})).unwrap_err();
    assert!(e["detail"].as_str().unwrap().contains("straight above"), "{e}");
    assert_eq!(svc.bus.state(), before);
}

#[test]
fn a_group_moves_together_in_one_undo_step() {
    let (svc, _d) = service();
    rotate_stage(&svc, [0.0, FRAC_PI_2, 0.0], [2.0; 3]);
    let before = svc.bus.state();
    let r = bulk(&svc, "wide", json!({"group_id":"stage","translate":[1.0,0.0,0.0],"visible":false})).unwrap();
    assert_eq!(r["placementIds"], json!(["actor", "partner"]));
    let state = svc.bus.state();
    let scene = state.active_scene().unwrap();
    let group = &scene.groups["stage"].transform;
    for id in ["actor", "partner"] {
        let o = &scene.cuts[0].start.placements[id];
        assert_eq!(o.visible, Some(false));
        let moved = group.compose(o.transform.as_ref().unwrap()).pos;
        let base = before.active_scene().unwrap().world_transform(id).unwrap().pos;
        assert!((0..3).all(|i| (moved[i] - base[i] - [1.0, 0.0, 0.0][i]).abs() < 1e-5), "{id}: {moved:?} vs {base:?}");
    }
    let old = before.active_scene().unwrap();
    assert_eq!((&scene.placements, &scene.cuts[0].end, &scene.cuts[1]), (&old.placements, &old.cuts[0].end, &old.cuts[1]));
    svc.undo().unwrap();
    assert_eq!(svc.bus.state(), before);
    svc.redo().unwrap();
    assert_eq!(svc.bus.state().active_scene().unwrap().cuts[0], scene.cuts[0]);
}

#[test]
fn a_selection_merges_into_existing_overrides() {
    let (svc, _d) = service();
    let r = bulk(&svc, "close", json!({"anchor":"end","placement_ids":["actor","partner","actor"],"pose_or_anim":"standing"})).unwrap();
    assert_eq!(r["placementIds"], json!(["actor", "partner"]), "repeats are edited once");
    assert_eq!(r["overrides"]["actor"], json!({"transform":{"pos":[0.5,0.0,0.0],"rot":[0.0,0.0,0.0],"scale":[1.0,1.0,1.0]},"poseOrAnim":"standing"}));
    assert_eq!(r["overrides"]["partner"], json!({"poseOrAnim":"standing"}));
    assert_eq!(svc.bus.state().active_scene().unwrap().cuts[1].start.placements["actor"].pose_or_anim.as_deref(), Some("seated"));
    // The same edit again changes nothing and records no step: one undo restores the fixture.
    let again = svc.bus.state();
    bulk(&svc, "close", json!({"anchor":"end","placement_ids":["actor","partner"],"pose_or_anim":"standing"})).unwrap();
    assert_eq!(svc.bus.state(), again);
}

#[test]
fn a_repeated_id_moves_once() {
    let (svc, _d) = service();
    bulk(&svc, "wide", json!({"placement_ids":["partner","partner"],"translate":[0.0,0.0,2.0]})).unwrap();
    let state = svc.bus.state();
    let t = state.active_scene().unwrap().cuts[0].start.placements["partner"].transform.clone().unwrap();
    assert_eq!(t.pos, [1.0, 0.0, 2.0]);
    svc.undo().unwrap();
    assert!(svc.bus.state().active_scene().unwrap().cuts[0].start.placements.is_empty(), "one undo step");
}

#[test]
fn bulk_edits_are_all_or_nothing() {
    let (svc, _d) = service();
    // A clip sample on partner's override: a non-clip pose for it fails validation (its asset is not in the library).
    let ovr = serde_json::from_value(json!({"animTimeSec":0.5})).unwrap();
    svc.dispatch(Diff::SetCutOverride { cut_id: "wide".into(), anchor: ragatta_core::CutAnchorMode::Start, placement_id: "partner".into(), ovr: Some(ovr) })
        .unwrap();
    let before = svc.bus.state();
    for bad in [
        json!({"placement_ids":["actor","ghost"],"visible":false}),
        json!({"placement_ids":["actor","partner"],"pose_or_anim":"standing"}),
        json!({"group_id":"nope","visible":false}),
        json!({"group_id":"stage","placement_ids":["actor"],"visible":false}),
        json!({"placement_ids":[],"visible":false}),
        json!({"placement_ids":["actor"]}),
    ] {
        assert!(bulk(&svc, "wide", bad.clone()).is_err(), "{bad}");
    }
    assert!(bulk(&svc, "ghost", json!({"placement_ids":["actor"],"visible":false})).is_err());
    assert_eq!(svc.bus.state(), before);
}

#[test]
fn freeze_and_hide_two_crowds_matches_590_individual_overrides_at_every_frame() {
    let (svc, _dir) = service();
    let mut scene = json!({"schemaVersion":1,"id":"street","name":"street","groups":{},"placements":{},
        "cuts":[{"id":"freeze","name":"freeze","order":1,"durationFrames":60,"deterministicSeed":1,
        "start":{"camera":{"pos":[0,2,6],"target":[0,1,0],"focalLengthMm":35}},"end":{"camera":{"pos":[0,2,5],"target":[0,1,0],"focalLengthMm":35}},"beats":[]}]});
    for (group, count) in [("walk", 245), ("wait", 50)] {
        scene["groups"][group] = json!({"id":group});
        for i in 0..count {
            let id = format!("{group}{i}");
            scene["placements"][&id] =
                json!({"id":id,"assetId":"CITIZEN-M","group":group,"poseOrAnim":"walking","transform":{"rot":[0,0,0],"scale":[1,1,1],"pos":[i,0,0]}});
            if group == "walk" {
                scene["cuts"][0]["beats"].as_array_mut().unwrap().push(json!({"kind":"placement_path","id":id,"placementId":id,
                    "startFrame":0,"endFrame":59,"waypoints":[[i,0,1]],"speedMetersPerSec":0}));
            }
        }
    }
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene.clone()) }).unwrap();
    for anchor in ["start", "end"] {
        let mut overrides = json!({});
        for (group, count, fields, ovr) in
            [("walk", 245, json!({"pose_or_anim":"frozen"}), json!({"poseOrAnim":"frozen"})), ("wait", 50, json!({"visible":false}), json!({"visible":false}))]
        {
            let mut args = fields;
            args["group_id"] = json!(group);
            args["anchor"] = json!(anchor);
            let before = svc.bus.state();
            let t = std::time::Instant::now();
            let result = bulk(&svc, "freeze", args).unwrap();
            println!("{anchor} {group}: {:?}", t.elapsed());
            assert_eq!(result["placementIds"].as_array().unwrap().len(), count);
            svc.undo().unwrap();
            assert_eq!(svc.bus.state(), before);
            svc.redo().unwrap();
            for i in 0..count {
                overrides[format!("{group}{i}")] = ovr.clone();
            }
        }
        scene["cuts"][0][anchor]["placements"] = overrides;
    }
    let actual = svc.bus.state();
    let expected = ragatta_core::reconcile(&actual, Diff::LoadScene { scene: serde_json::from_value(scene).unwrap() }).unwrap().0;
    for f in 0..60 {
        let at = |s| ragatta_core::state_at(s, "freeze", f).unwrap().active_scene().unwrap().placements.clone();
        assert_eq!(at(&actual), at(&expected), "frame {f}");
    }
}

#[test]
fn facing_uses_s011_anchor_geometry_for_the_camera_and_agent() {
    let (svc, _dir) = service();
    let camera = json!({"pos":[14.85,1.38,0.15],"target":[13.25,1.44,1.55],"focalLengthMm":42});
    let scene = json!({"schemaVersion":1,"id":"street","name":"street","placements":{
        "morpheus":{"id":"morpheus","assetId":"man","transform":{"rot":[0,0,0],"scale":[1,1,1],"pos":[13.42,0,1.55]}},
        "neo":{"id":"neo","assetId":"man","transform":{"rot":[0,0,0],"scale":[1,1,1],"pos":[14,0,1.2]}},
        "agent":{"id":"agent","assetId":"suit","transform":{"rot":[0,0,0],"scale":[1,1,1],"pos":[13,0,1.2]}}},
        "cuts":[{"id":"three","order":1,"name":"three","durationFrames":48,"deterministicSeed":1,
        "start":{"camera":camera},"end":{"camera":camera}}]});
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
    let yaw = |id, args| face(&svc, id, args).unwrap()["transform"]["rot"][1].as_f64().unwrap().to_degrees();
    let mor = yaw("morpheus", json!({"scope":"cut","cut_id":"three","camera":{"cut_id":"three"}}));
    let neo = yaw("neo", json!({"scope":"cut","cut_id":"three","target_placement_id":"agent"}));
    // The S-011 generator sets Morpheus to 180 degrees by hand. Its actual camera is diagonally behind him.
    assert!((mor - 134.393).abs() < 0.5, "{mor}");
    assert!((neo + 90.).abs() < 0.5, "{neo}");
}
