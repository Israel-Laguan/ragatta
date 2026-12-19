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

// ---- Shared actions (T-061) ----

fn action_path(id: &str, speed: f32) -> Value {
    json!({ "kind": "placement_path", "id": id, "startFrame": 0, "endFrame": 99, "placementId": "pl_subject", "waypoints": [[0, 0, 0], [100, 0, 0]], "speedMetersPerSec": speed })
}

fn action_ref(id: &str, start: u32, source: u32) -> Value {
    json!({ "kind": "action_ref", "id": id, "actionId": "crowd-walk", "startFrame": start, "endFrame": 9, "sourceStartFrame": source })
}

fn upsert_action(s: &AppState, beats: Value) -> Result<AppState, ReconcileError> {
    let diff =
        Diff::UpsertAction { scene_id: s.active_scene_id.clone().unwrap(), action_id: "crowd-walk".into(), beats: serde_json::from_value(beats).unwrap() };
    reconcile(s, diff).map(|r| r.0)
}

fn x_in(s: &AppState, cut: &str, frame: u32) -> f32 {
    state_at(s, cut, frame).unwrap().active_scene().unwrap().placements["pl_subject"].transform.pos[0]
}

/// CUT-02 plays the action from source frame 0; CUT-01 starts it at its frame 2 from source frame 5.
fn two_cuts() -> AppState {
    let s = edit(&state_with(json!([action_ref("a", 0, 0)])), |scene| {
        let other = scene.cuts.iter_mut().find(|c| c.id == "CUT-01").unwrap();
        other.duration_frames = 10;
        other.beats = serde_json::from_value(json!([action_ref("a", 2, 5)])).unwrap();
    });
    upsert_action(&s, json!([action_path("walk", 24.0)])).unwrap()
}

#[test]
fn one_action_plays_in_two_cuts_on_each_cuts_timing_and_an_edit_reaches_both() {
    let s = two_cuts();
    assert_eq!(x_in(&s, CUT, 4), 4.0);
    assert_eq!(x_in(&s, "CUT-01", 4), 7.0, "source frame 5 + (4 - 2)");
    assert_eq!(x_in(&s, "CUT-01", 1), x_in(&state_with(json!([])), "CUT-01", 1), "before the ref: the interpolated position");
    let edited = upsert_action(&s, json!([action_path("walk", 12.0)])).unwrap();
    assert_eq!((x_in(&edited, CUT, 4), x_in(&edited, "CUT-01", 4)), (2.0, 3.5));
    let reopened: SceneDoc = serde_json::from_value(serde_json::to_value(edited.active_scene().unwrap()).unwrap()).unwrap();
    let reloaded = reconcile(&edited, Diff::LoadScene { scene: reopened }).unwrap().0;
    assert_eq!((x_in(&reloaded, CUT, 4), x_in(&reloaded, "CUT-01", 4)), (2.0, 3.5), "persisted through save and load");
    let cam = |s: &AppState, cut: &str| state_at(s, cut, 4).unwrap().active_camera;
    assert_ne!(cam(&reloaded, CUT), cam(&reloaded, "CUT-01"), "cameras stay per cut");
}

#[test]
fn shared_paths_resolve_in_beat_order_and_later_active_paths_win() {
    let inline = json!({ "kind": "placement_path", "id": "stay", "startFrame": 0, "endFrame": 9, "placementId": "pl_subject", "waypoints": [[-1, 0, 0]], "speedMetersPerSec": 0 });
    let ref_last = upsert_action(&state_with(json!([inline, action_ref("a", 0, 0)])), json!([action_path("walk", 24.0)])).unwrap();
    assert_eq!(x_in(&ref_last, CUT, 3), 3.0);
    let inline_last = upsert_action(&state_with(json!([action_ref("a", 0, 0), inline])), json!([action_path("walk", 24.0)])).unwrap();
    assert_eq!(x_in(&inline_last, CUT, 3), -1.0);
}

#[test]
fn a_removed_action_leaves_its_refs_dormant_and_undo_restores_it() {
    let s = two_cuts();
    let mut h = History::default();
    let removed = h.apply(&s, Diff::RemoveAction { scene_id: s.active_scene_id.clone().unwrap(), action_id: "crowd-walk".into() }).unwrap().0;
    let cut = |s: &AppState| s.active_scene().unwrap().cuts.iter().find(|c| c.id == CUT).unwrap().beats.len();
    assert_eq!(cut(&removed), 1, "the ref stays");
    assert_eq!(x_in(&removed, CUT, 4), x_in(&state_with(json!([])), CUT, 4));
    assert!(reconcile(&removed, Diff::RemoveAction { scene_id: s.active_scene_id.clone().unwrap(), action_id: "crowd-walk".into() }).is_err());
    assert_eq!(x_in(&h.apply(&removed, Diff::Undo).unwrap().0, CUT, 4), 4.0);
}

#[test]
fn invalid_actions_are_rejected_and_old_scenes_stay_unchanged() {
    let s = state_with(json!([]));
    let err = |beats: Value| upsert_action(&s, beats).unwrap_err().to_string();
    assert!(err(json!([action_ref("nested", 0, 0)])).contains("another action"));
    assert!(
        err(json!([{ "kind": "light", "id": "l", "startFrame": 0, "endFrame": 1, "lightId": "key", "intensity": [0, 1] }])).contains("only placement_path")
    );
    assert!(err(json!([action_path("w", 1.0), action_path("w", 2.0)])).contains("more than once"));
    assert!(err(json!([{ "kind": "placement_path", "id": "w", "startFrame": 5, "endFrame": 1, "placementId": "p", "waypoints": [[0, 0, 0]], "speedMetersPerSec": 1 }])).contains("after endFrame"));
    assert!(err(json!([])).contains("at least one"));
    let blank = Diff::UpsertAction { scene_id: s.active_scene_id.clone().unwrap(), action_id: " ".into(), beats: vec![] };
    assert!(reconcile(&s, blank).is_err());
    let mut scene = s.active_scene().unwrap().clone();
    assert!(serde_json::to_value(&scene).unwrap().get("actions").is_none(), "an empty map is not written");
    scene.actions.insert("bad".into(), serde_json::from_value(json!([action_ref("x", 0, 0)])).unwrap());
    assert!(reconcile(&s, Diff::LoadScene { scene }).is_err());
}

#[test]
fn cut_paths_map_shared_paths_to_cut_local_frames() {
    let s = upsert_action(&state_with(json!([action_ref("a", 2, 5)])), json!([action_path("walk", 1.0), {
        "kind": "placement_path", "id": "late", "startFrame": 10, "endFrame": 12, "placementId": "pl_observer", "waypoints": [[0, 0, 0]], "speedMetersPerSec": 0 },
        { "kind": "placement_path", "id": "early", "startFrame": 0, "endFrame": 4, "placementId": "pl_observer", "waypoints": [[0, 0, 0]], "speedMetersPerSec": 0 }]))
    .unwrap();
    let scene = s.active_scene().unwrap();
    let spans = scene.cut_paths(scene.cuts.iter().find(|c| c.id == CUT).unwrap());
    let got: Vec<_> = spans.iter().map(|p| (p.beat_id, p.start_frame, p.end_frame)).collect();
    // `early` runs at source frames 0..=4, before the ref's first source frame (5): it never plays in this cut.
    assert_eq!(got, vec![("walk", 2, 9), ("late", 7, 9)]);
    assert_eq!(spans[0].via, Some(("a", "crowd-walk")));
}

/// ~500 paths: shared through one action, or inline, give the same frames.
fn crowd(shared: bool) -> AppState {
    let n = 500;
    let paths: Vec<Value> = (0..n)
        .map(|i| {
            json!({ "kind": "placement_path", "id": format!("p{i}"), "startFrame": 0, "endFrame": 99, "placementId": format!("w{i}"),
            "waypoints": [[i as f32, 0.0, 0.0], [i as f32, 0.0, 50.0]], "speedMetersPerSec": 1.0 + (i % 7) as f32 })
        })
        .collect();
    let beats = if shared { json!([action_ref("a", 0, 0)]) } else { Value::Array(paths.clone()) };
    let s = edit(&state_with(beats), |scene| {
        let base = scene.placements["pl_subject"].clone();
        for i in 0..n {
            scene.placements.insert(format!("w{i}"), Placement { id: format!("w{i}"), ..base.clone() });
        }
    });
    if shared { upsert_action(&s, Value::Array(paths)).unwrap() } else { s }
}

#[test]
fn five_hundred_shared_paths_match_the_same_paths_inline() {
    let (shared, inline) = (crowd(true), crowd(false));
    for f in [0, 4, 9] {
        assert_eq!(at(&shared, f).active_scene().unwrap().placements, at(&inline, f).active_scene().unwrap().placements, "frame {f}");
    }
}

#[test]
#[ignore = "timing only: cargo test -p ragatta-core --release --test motion -- --ignored --nocapture"]
fn five_hundred_shared_paths_cost_about_the_same_as_inline() {
    let time = |s: &AppState| {
        let t = std::time::Instant::now();
        for _ in 0..20 {
            for f in [0, 4, 9] {
                std::hint::black_box(at(s, f));
            }
        }
        t.elapsed() / 60
    };
    let (shared, inline) = (time(&crowd(true)), time(&crowd(false)));
    println!("per frame: shared {shared:?}, inline {inline:?}");
}

#[test]
fn the_shared_action_example_plays_in_both_cuts() {
    let scene: SceneDoc = serde_json::from_str(include_str!("../../../docs/schemas/shared-action.example.json")).unwrap();
    for cut in &scene.cuts {
        let spans = scene.cut_paths(cut);
        assert_eq!(spans.iter().map(|p| (p.beat_id, p.via)).collect::<Vec<_>>(), vec![("walk", Some(("crowd", "crowd-walk")))], "{}", cut.id);
    }
}

#[test]
fn independent_follows_track_a_shared_bend_after_edit_reload_and_random_access() {
    let cameras = [(CUT, OFF, LOOK), ("CUT-01", [-2.0, 3.0, 2.0], [0.0, 0.8, 0.0])];
    let initial = edit(&state_with(json!([])), |scene| {
        for (id, offset, look) in cameras {
            let cut = scene.cuts.iter_mut().find(|c| c.id == id).unwrap();
            cut.duration_frames = 9;
            let camera = follow("track", json!({"startFrame":0,"endFrame":8,"offsetM":offset,"lookOffsetM":look}));
            cut.beats = serde_json::from_value(json!([camera, action_ref("shared", 0, 0)])).unwrap();
        }
    });
    // Four equal-length segments approximate a bend. Reflecting the bend edits both cuts with one action.
    let bend = |sign: f32| {
        let mut path = action_path("walk", 24.0);
        path["waypoints"] = json!([[0, 0, 0], [2, 0, 0], [3.6, 0, sign * 1.2], [4.8, 0, sign * 2.8], [4.8, 0, sign * 4.8]]);
        json!([path])
    };
    let check = |state: &AppState, sign: f32| {
        let snapshot = state.clone();
        for (id, offset, look) in cameras {
            let frames: Vec<_> = (0..9).map(|f| state_at(state, id, f).unwrap()).collect();
            for (f, x, z) in [(0, 0., 0.), (4, 3.6, 1.2), (8, 4.8, 4.8)] {
                let expected = [x, 0., sign * z];
                let s = &frames[f];
                let close = |a: [f32; 3], b: [f32; 3]| assert!(a.iter().zip(b).all(|(v, w)| (v - w).abs() < 1e-5), "{id} frame {f}: {a:?} vs {b:?}");
                close(s.active_scene().unwrap().world_transform("pl_subject").unwrap().pos, expected);
                close(s.active_camera.pos, plus(expected, offset));
                close(s.active_camera.target, plus(expected, look));
            }
            for f in [8, 3, 0, 6, 4, 7, 2, 5, 1, 4] {
                assert_eq!(state_at(state, id, f).unwrap(), frames[f as usize]);
            }
        }
        assert_eq!(*state, snapshot);
    };
    let first = upsert_action(&initial, bend(1.)).unwrap();
    check(&first, 1.);
    let edited = upsert_action(&first, bend(-1.)).unwrap();
    check(&edited, -1.);
    let scene = serde_json::from_slice(&serde_json::to_vec(edited.active_scene().unwrap()).unwrap()).unwrap();
    check(&reconcile(&initial, Diff::LoadScene { scene }).unwrap().0, -1.);
}
