//! Camera follow (T-055) through `state_at`.
use ragatta_core::*;
use serde_json::{Value, json};

mod common;
use common::*;

const OFF: [f32; 3] = [3.2, 1.55, 0.0];
const LOOK: [f32; 3] = [0.0, 1.35, 0.0];

/// 1 m per frame (24 m/s at 24 fps) along an L: +X for two metres, then +Z.
fn walk() -> Value {
    json!({ "kind": "placement_path", "id": "walk", "startFrame": 0, "endFrame": 9, "placementId": "pl_subject",
        "waypoints": [[0, 0, 0], [2, 0, 0], [2, 0, 2]], "speedMetersPerSec": 24.0 })
}

fn follow(id: &str, extra: Value) -> Value {
    let mut b = json!({ "kind": "camera_follow", "id": id, "startFrame": 2, "endFrame": 7, "placementId": "pl_subject", "offsetM": OFF, "lookOffsetM": LOOK });
    b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    b
}

fn plus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

fn edit(s: &AppState, f: impl FnOnce(&mut SceneDoc)) -> AppState {
    let mut scene = s.active_scene().unwrap().clone();
    f(&mut scene);
    reconcile(s, Diff::LoadScene { scene }).unwrap().0
}

#[test]
fn the_camera_follows_a_path_at_start_midpoint_and_end_and_keeps_lens_and_roll() {
    let s = state_with(json!([walk(), follow("f", json!({}))]));
    let base = state_with(json!([walk()]));
    // Frame 2 ends the straight segment, 3 is on the second segment, 7 is the beat's last frame (held at the path end).
    for (f, subject) in [(2, [2.0, 0.0, 0.0]), (3, [2.0, 0.0, 1.0]), (5, [2.0, 0.0, 2.0]), (7, [2.0, 0.0, 2.0])] {
        let cam = at(&s, f).active_camera;
        assert_eq!(cam.pos, plus(subject, OFF), "frame {f}");
        assert_eq!(cam.target, plus(subject, LOOK), "frame {f}");
        let b = at(&base, f).active_camera;
        assert_eq!((cam.focal_length_mm, cam.sensor_height_mm, cam.roll_deg), (b.focal_length_mm, b.sensor_height_mm, b.roll_deg));
    }
    for f in [0, 1, 8, 9] {
        assert_eq!(at(&s, f).active_camera, at(&base, f).active_camera, "frame {f} is outside the follow");
    }
}

#[test]
fn the_follow_uses_world_space_for_grouped_placements_and_a_separate_look_target() {
    let s = edit(&state_with(json!([follow("f", json!({ "lookAtPlacementId": "pl_observer" }))])), |scene| {
        scene.groups.get_mut("grp_window_wall").unwrap().transform.pos = [10.0, 0.0, 5.0];
        scene.placements.get_mut("pl_subject").unwrap().group = Some("grp_window_wall".into());
    });
    let scene = s.active_scene().unwrap();
    let observer = scene.world_transform("pl_observer").unwrap().pos;
    let cam = at(&s, 4).active_camera;
    assert_eq!(cam.pos, plus([10.0, 0.0, 5.0], OFF), "the group offset is applied");
    assert_eq!(cam.target, plus(observer, LOOK));
}

#[test]
fn shake_lands_on_top_of_the_follow_whatever_the_list_order() {
    let shake = json!({ "kind": "camera_shake", "id": "s", "startFrame": 0, "endFrame": 9, "amplitudeM": 0.2, "frequencyHz": 6.0 });
    let plain = at(&state_with(json!([walk(), follow("f", json!({}))])), 4).active_camera;
    let shaken = at(&state_with(json!([shake, walk(), follow("f", json!({}))])), 4).active_camera;
    assert_ne!(shaken.pos, plain.pos);
    for i in 0..3 {
        assert!((shaken.pos[i] - plain.pos[i]).abs() <= 0.2 + 1e-5);
        assert!(((shaken.pos[i] - plain.pos[i]) - (shaken.target[i] - plain.target[i])).abs() < 1e-5, "target moves with the camera");
    }
}

#[test]
fn the_last_active_follow_wins_and_missing_references_are_dormant() {
    let later = follow("g", json!({ "offsetM": [0, 5, 5], "startFrame": 4 }));
    let s = state_with(json!([follow("f", json!({})), later]));
    assert_eq!(at(&s, 3).active_camera.pos, OFF, "only `f` is active");
    assert_eq!(at(&s, 5).active_camera.pos, [0.0, 5.0, 5.0], "`g` is listed later");
    let missing =
        state_with(json!([follow("f", json!({})), follow("g", json!({ "placementId": "gone" })), follow("h", json!({ "lookAtPlacementId": "gone" }))]));
    assert_eq!(at(&missing, 5).active_camera.pos, OFF, "dormant beats do not hide an earlier active one");
    let none = state_with(json!([follow("g", json!({ "placementId": "gone" }))]));
    assert_eq!(at(&none, 5).active_camera, at(&state_with(json!([])), 5).active_camera);
}

#[test]
fn follow_frames_are_deterministic_in_any_order_and_leave_the_input_alone() {
    let s = state_with(json!([walk(), follow("f", json!({}))]));
    let before = s.clone();
    let forward: Vec<_> = (0..10).map(|f| at(&s, f)).collect();
    let backward: Vec<_> = (0..10).rev().map(|f| at(&s, f)).collect();
    assert_eq!(forward, backward.into_iter().rev().collect::<Vec<_>>());
    assert_eq!(at(&s, 6), at(&s, 6));
    assert_eq!(s, before);
}

#[test]
fn malformed_follow_beats_are_rejected() {
    let s = state_with(json!([]));
    let bad = |v: Value| {
        let beat: CutBeat = serde_json::from_value(v).unwrap();
        reconcile(&s, Diff::UpsertBeat { cut_id: CUT.into(), beat }).unwrap_err().to_string()
    };
    assert!(bad(follow("f", json!({ "offsetM": LOOK }))).contains("sit on its target"));
    assert!(bad(follow("f", json!({ "placementId": "" }))).contains("must not be empty"));
    assert!(
        bad(json!({ "kind": "camera_follow", "id": "f", "startFrame": 0, "endFrame": 2, "placementId": "pl_subject", "offsetM": [1, 2] }))
            .contains("malformed")
    );
    // Same offsets on different placements are fine.
    let ok: CutBeat = serde_json::from_value(follow("f", json!({ "offsetM": LOOK, "lookAtPlacementId": "pl_observer" }))).unwrap();
    assert!(reconcile(&s, Diff::UpsertBeat { cut_id: CUT.into(), beat: ok }).is_ok());
    let example: CutBeat = serde_json::from_str(include_str!("../../../docs/schemas/camera-follow.example.json")).unwrap();
    assert!(matches!(example, CutBeat::Known(KnownBeat::CameraFollow { .. })) && example.validate().is_ok());
}
