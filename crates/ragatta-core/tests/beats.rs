//! Timeline beats through `state_at` and the beat diffs.
use ragatta_core::*;
use serde_json::json;
use std::path::Path;

const CUT: &str = "CUT-02";

/// The example scene with a 10-frame static cut, one light `key`, and the placement `pl_subject` standing still at the origin.
fn state_with(beats: serde_json::Value) -> AppState {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let mut s = AppState::default();
    for a in load_library_file(&root.join("assets/library.json")).unwrap() {
        s = reconcile(&s, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&root.join("docs/schemas/scene-manifest.example.json")).unwrap();
    scene.lights.insert(
        "key".into(),
        serde_json::from_value(json!({ "id": "key", "kind": "directional", "colorHex": "#000000", "intensity": 1.0, "pos": [0, 5, 0] })).unwrap(),
    );
    let cut = scene.cuts.iter_mut().find(|c| c.id == CUT).unwrap();
    cut.duration_frames = 10;
    cut.deterministic_seed = 42;
    cut.end = cut.start.clone();
    cut.beats = serde_json::from_value(beats).unwrap();
    scene.placements.get_mut("pl_subject").unwrap().transform.pos = [0.0; 3];
    reconcile(&s, Diff::LoadScene { scene }).unwrap().0
}

fn at(s: &AppState, frame: u32) -> AppState {
    state_at(s, CUT, frame).unwrap()
}

fn light(s: &AppState) -> LightDef {
    s.active_scene().unwrap().lights["key"].clone()
}

fn subject_x(s: &AppState) -> f32 {
    s.active_scene().unwrap().placements["pl_subject"].transform.pos[0]
}

#[test]
fn a_light_beat_ramps_inside_its_range_and_does_nothing_outside() {
    let s = state_with(
        json!([{ "kind": "light", "id": "b", "startFrame": 2, "endFrame": 6, "lightId": "key", "intensity": [0.0, 4.0], "colorHex": ["#000000", "#ff8000"] }]),
    );
    assert_eq!(light(&at(&s, 1)).intensity, 1.0, "before the range: untouched");
    assert_eq!(light(&at(&s, 2)).intensity, 0.0);
    assert_eq!(light(&at(&s, 4)).intensity, 2.0);
    assert_eq!(light(&at(&s, 6)).intensity, 4.0);
    assert_eq!(light(&at(&s, 6)).color_hex, "#ff8000");
    assert_eq!(light(&at(&s, 4)).color_hex, "#804000");
    assert_eq!(light(&at(&s, 7)).intensity, 1.0, "after the range: untouched");
}

#[test]
fn a_shake_moves_the_camera_only_inside_its_range_and_is_seeded() {
    let beats = json!([{ "kind": "camera_shake", "id": "s", "startFrame": 3, "endFrame": 8, "amplitudeM": 0.2, "amplitudeRollDeg": 2.0, "frequencyHz": 6.0 }]);
    let s = state_with(beats.clone());
    let none = state_with(json!([]));
    for f in [0, 2, 9] {
        assert_eq!(at(&s, f).active_camera, at(&none, f).active_camera, "frame {f} is outside the beat");
    }
    let moved: Vec<_> = (3..=8).map(|f| at(&s, f).active_camera).collect();
    assert!(moved.iter().any(|c| *c != at(&none, 3).active_camera));
    assert!(moved.iter().all(|c| (0..3).all(|i| (c.pos[i] - at(&none, 3).active_camera.pos[i]).abs() <= 0.2 + 1e-5)), "within the amplitude");
    assert_eq!(moved, (3..=8).map(|f| at(&state_with(beats.clone()), f).active_camera).collect::<Vec<_>>(), "same input, same frames");
    let mut other = s.clone();
    let id = other.active_scene_id.clone().unwrap();
    other.scenes.get_mut(&id).unwrap().cuts.iter_mut().find(|c| c.id == CUT).unwrap().deterministic_seed = 43;
    assert_ne!(at(&other, 5).active_camera, at(&s, 5).active_camera, "the cut seed drives the noise");
}

#[test]
fn a_path_beat_moves_a_placement_at_its_speed_and_holds_at_the_last_waypoint() {
    let s = state_with(
        json!([{ "kind": "path", "id": "x" }, { "kind": "placement_path", "id": "p", "startFrame": 2, "endFrame": 9, "placementId": "pl_subject", "waypoints": [[0, 0, 0], [2, 0, 0]], "speedMetersPerSec": 24.0 }]),
    );
    assert_eq!(subject_x(&at(&s, 1)), 0.0);
    assert_eq!(subject_x(&at(&s, 2)), 0.0);
    assert_eq!(subject_x(&at(&s, 3)), 1.0, "24 m/s at 24 fps is 1 m per frame");
    assert_eq!(subject_x(&at(&s, 8)), 2.0, "holds at the end of the polyline");
}

#[test]
fn beats_naming_a_missing_light_or_placement_are_ignored() {
    let s = state_with(json!([
        { "kind": "light", "id": "l", "startFrame": 0, "endFrame": 9, "lightId": "gone", "intensity": [0.0, 1.0] },
        { "kind": "placement_path", "id": "p", "startFrame": 0, "endFrame": 9, "placementId": "gone", "waypoints": [[1, 1, 1]], "speedMetersPerSec": 1.0 }
    ]));
    let got = at(&s, 4);
    let base = at(&state_with(json!([])), 4);
    assert_eq!(got.active_camera, base.active_camera);
    assert_eq!(got.active_scene().unwrap().lights, base.active_scene().unwrap().lights);
    assert_eq!(got.active_scene().unwrap().placements, base.active_scene().unwrap().placements);
}

#[test]
fn beat_diffs_upsert_replace_remove_and_undo() {
    let s = state_with(json!([]));
    let beat: CutBeat =
        serde_json::from_value(json!({ "kind": "light", "id": "b", "startFrame": 0, "endFrame": 3, "lightId": "key", "intensity": [0.0, 1.0] })).unwrap();
    let beats = |s: &AppState| s.active_scene().unwrap().cuts.iter().find(|c| c.id == CUT).unwrap().beats.clone();
    let s1 = reconcile(&s, Diff::UpsertBeat { cut_id: CUT.into(), beat: beat.clone() }).unwrap().0;
    assert_eq!(beats(&s1), vec![beat.clone()]);
    let CutBeat::Known(KnownBeat::Light { id, light_id, intensity, color_hex, .. }) = beat else { unreachable!() };
    let replaced = CutBeat::Known(KnownBeat::Light { id, start_frame: 1, end_frame: 5, light_id, intensity, color_hex, extra: Default::default() });
    let s2 = reconcile(&s1, Diff::UpsertBeat { cut_id: CUT.into(), beat: replaced.clone() }).unwrap().0;
    assert_eq!(beats(&s2), vec![replaced], "same id replaces, never duplicates");
    let s3 = reconcile(&s2, Diff::RemoveBeat { cut_id: CUT.into(), beat_id: "b".into() }).unwrap().0;
    assert!(beats(&s3).is_empty());
    assert!(reconcile(&s3, Diff::RemoveBeat { cut_id: CUT.into(), beat_id: "b".into() }).is_err());
    let mut h = History::default();
    let after =
        h.apply(&s, Diff::UpsertBeat { cut_id: CUT.into(), beat: serde_json::from_value(json!({ "kind": "sparkle", "id": "fx" })).unwrap() }).unwrap().0;
    assert_eq!(beats(&after).len(), 1);
    assert!(beats(&h.apply(&after, Diff::Undo).unwrap().0).is_empty());
}

#[test]
fn invalid_beats_are_rejected_before_they_enter_the_state() {
    let s = state_with(json!([]));
    let bad = |v: serde_json::Value| {
        let beat: CutBeat = serde_json::from_value(v).unwrap();
        reconcile(&s, Diff::UpsertBeat { cut_id: CUT.into(), beat }).unwrap_err().to_string()
    };
    assert!(bad(json!({ "kind": "light", "id": "b", "startFrame": 5, "endFrame": 2, "lightId": "key", "intensity": [0, 1] })).contains("after endFrame"));
    assert!(bad(json!({ "kind": "light", "id": "b", "startFrame": 0, "endFrame": 2, "lightId": "key" })).contains("intensity"));
    assert!(bad(json!({ "kind": "light", "id": "b", "startFrame": 0, "endFrame": 2, "lightId": "key", "colorHex": ["#fff", "#000000"] })).contains("colorHex"));
    assert!(bad(json!({ "kind": "camera_shake", "id": "b", "startFrame": 0, "endFrame": 2, "amplitudeM": 0.1, "frequencyHz": 0.0 })).contains("frequencyHz"));
    assert!(bad(json!({ "kind": "camera_shake", "id": "b" })).contains("malformed"));
    assert!(
        bad(json!({ "kind": "placement_path", "id": "b", "startFrame": 0, "endFrame": 2, "placementId": "p", "waypoints": [], "speedMetersPerSec": 1.0 }))
            .contains("waypoints")
    );
    assert!(bad(json!({ "kind": "whatever" })).contains("id"));
    assert!(reconcile(&s, Diff::UpsertBeat { cut_id: "nope".into(), beat: serde_json::from_value(json!({ "kind": "x", "id": "b" })).unwrap() }).is_err());
}

#[test]
fn a_manifest_with_two_beats_sharing_an_id_is_rejected_at_load() {
    let s = state_with(json!([]));
    let mut scene = s.active_scene().unwrap().clone();
    let light = json!({ "kind": "light", "id": "b", "startFrame": 0, "endFrame": 3, "lightId": "key", "intensity": [0.0, 1.0] });
    scene.cuts.iter_mut().find(|c| c.id == CUT).unwrap().beats = serde_json::from_value(json!([light, light])).unwrap();
    assert!(reconcile(&s, Diff::LoadScene { scene }).unwrap_err().to_string().contains("more than once"));
}

fn fx(extra: serde_json::Value) -> serde_json::Value {
    let mut b = json!({ "kind": "particles", "id": "fx", "startFrame": 2, "endFrame": 6, "origin": [0.0, 1.0, 0.0], "ratePerSec": 48.0, "lifetimeSec": 0.5 });
    b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    b
}

#[test]
fn a_particles_beat_emits_only_inside_its_range_and_is_seeded() {
    let s = state_with(json!([fx(json!({}))]));
    for f in [0, 1, 7, 9] {
        assert!(at(&s, f).particles.is_empty(), "frame {f} is outside the beat");
    }
    let (a, b) = (at(&s, 4), at(&s, 4));
    assert!(!a.particles.is_empty() && a.particles == b.particles, "deterministic and non-empty");
    assert!(a.particles.iter().all(|p| p.size_m == 0.05 && p.color == [1.0; 3]));
    let fast = state_with(json!([fx(json!({ "speedMetersPerSec": 4.0 }))]));
    let far = |s: &AppState| at(s, 3).particles.iter().map(|p| (p.pos[0].powi(2) + (p.pos[1] - 1.0).powi(2) + p.pos[2].powi(2)).sqrt()).fold(0.0, f32::max);
    assert!(far(&fast) > 2.0 * far(&s), "speedMetersPerSec must change the speed (it used to fall into `extra`)");
    let cut = fast.active_scene().unwrap().cuts.iter().find(|c| c.id == CUT).unwrap();
    assert_eq!(serde_json::to_value(&cut.beats).unwrap()[0].get("speedMS"), None);
    let stale = at(&s, 4);
    assert!(state_at(&stale, CUT, 9).unwrap().particles.is_empty(), "state_at must not keep particles of its input");
    assert_eq!(at(&s, 2).particles.len(), 1, "only particle 0 exists at the first frame");
    let mut other = state_with(json!([fx(json!({}))]));
    let scene_id = other.active_scene_id.clone().unwrap();
    other.scenes.get_mut(&scene_id).unwrap().cuts.iter_mut().find(|c| c.id == CUT).unwrap().deterministic_seed = 43;
    assert_ne!(at(&other, 4).particles, a.particles, "the cut seed changes the particles");
    assert_eq!(serde_json::to_value(&s).unwrap().get("particles"), None, "particles are never serialised");
}

#[test]
fn invalid_particle_beats_are_rejected() {
    let s = state_with(json!([]));
    for bad in [json!({ "ratePerSec": 0.0 }), json!({ "colorHex": "red" }), json!({ "ratePerSec": 1e6 }), json!({ "sizeM": -1.0 })] {
        let beat: CutBeat = serde_json::from_value(fx(bad)).unwrap();
        assert!(reconcile(&s, Diff::UpsertBeat { cut_id: CUT.into(), beat }).is_err());
    }
}

/// B-016: a contact-sheet anchor is `state_at` of its first/last frame, so it shows the beats active there (SwitchCut does not).
#[test]
fn an_anchor_state_includes_the_beats_active_on_that_frame() {
    let s = state_with(
        json!([{ "kind": "light", "id": "b", "startFrame": 8, "endFrame": 9, "lightId": "key", "intensity": [4.0, 4.0], "colorHex": ["#000000", "#000000"] }]),
    );
    let end = state_at_anchor(&s, CUT, CutAnchorMode::End).unwrap();
    assert_eq!(light(&end).intensity, 4.0);
    assert_eq!(end, at(&s, 9));
    assert_eq!(light(&state_at_anchor(&s, CUT, CutAnchorMode::Start).unwrap()).intensity, 1.0);
    assert!(state_at_anchor(&s, "nope", CutAnchorMode::Start).is_err());
}
