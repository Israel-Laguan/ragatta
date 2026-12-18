//! B-017 / T-051: a pose with `sourceClip` shows that clip's skeleton with the bone overrides layered on top.
//! Without `sampleTimeSec` it plays (the placement's `animTimeSec`); with it, the clip is frozen at that time.

use ragatta_core::{AppState, Diff, NamedPose, RenderPassMode, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use serde_json::json;
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// CesiumMan (one clip, `clip0`) showing `pose` (or the bare clip for `clip0`) with the placement's clip time at `seconds`.
fn state(pose: &str, seconds: f32) -> AppState {
    let mut state = AppState::default();
    for mut a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap() {
        if a.id == "TEST-CESIUMMAN" {
            let head = json!({ "Skeleton_neck_joint_1": [0.0, 70.0, 0.0] });
            for (id, clip, at, overrides) in
                [("play_head", "clip0", None, head.clone()), ("frozen_head", "clip0", Some(0.5), head), ("frozen", "clip0", Some(0.5), json!({}))]
            {
                let p: NamedPose =
                    serde_json::from_value(json!({ "id": id, "label": id, "sourceClip": clip, "sampleTimeSec": at, "boneOverrides": overrides })).unwrap();
                a.poses.insert(id.into(), p);
            }
        }
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    let man = scene.placements.get_mut("pl_man").unwrap();
    man.pose_or_anim = Some(pose.into());
    man.anim_time_sec = Some(seconds);
    reconcile(&state, Diff::LoadScene { scene }).unwrap().0
}

#[test]
fn a_pose_on_a_clip_layers_its_bones_and_freezes_only_with_a_sample_time() {
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let mut n = 0;
    let mut shot = |pose: &str, seconds: f32| {
        n += 1;
        let req = CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.path().join(format!("{n}.png")) };
        engine.capture(state(pose, seconds), req)
    };
    let first = shot("clip0", 0.5);
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let bare = first.expect("capture").sha256;
    let mut h = |pose: &str, s: f32| shot(pose, s).expect("capture").sha256;
    let (frozen_a, frozen_b) = (h("frozen", 0.5), h("frozen", 1.1));
    let (head_a, head_b) = (h("frozen_head", 0.5), h("frozen_head", 1.1));
    let (play_a, play_b) = (h("play_head", 0.5), h("play_head", 1.1));
    engine.shutdown();
    assert_eq!(frozen_a, bare, "sourceClip + sampleTimeSec with no overrides is the bare clip at that time");
    assert_eq!(frozen_a, frozen_b, "a sampled pose ignores the placement's clip time");
    assert_ne!(head_a, frozen_a, "the bone override is layered on the clip's pose");
    assert_eq!(head_a, head_b, "...and stays frozen");
    assert_ne!(play_a, play_b, "without sampleTimeSec the clip keeps playing under the override");
    assert_eq!(play_a, head_a, "same time and same overrides: playing and frozen agree");
}

/// T-065 / T-063: a scene pose renders like the library pose it copies, and a seeded variation adds to the clip pose
/// repeatably (same seed, same image) without changing the clip time.
#[test]
fn scene_poses_render_and_seeded_variation_layers_on_the_clip() {
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let mut n = 0;
    let mut shot = |state: AppState| {
        n += 1;
        let req = CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.path().join(format!("{n}.png")) };
        engine.capture(state, req)
    };
    let library = state("frozen_head", 0.5);
    let first = shot(library.clone());
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let library_hash = first.expect("capture").sha256;
    // The same pose under another id, from the scene instead of the library.
    let mut scene_pose = library.library["TEST-CESIUMMAN"].poses["frozen_head"].clone();
    scene_pose.id = "scene_head".into();
    let s = reconcile(&library, Diff::UpsertPose { asset_id: "TEST-CESIUMMAN".into(), pose: scene_pose }).unwrap().0;
    let set_pose = Diff::SetPose {
        scene_id: s.active_scene_id.clone().unwrap(),
        placement_id: "pl_man".into(),
        pose_or_anim: "scene_head".into(),
        anim_time_sec: Some(0.5),
    };
    let s = reconcile(&s, set_pose).unwrap().0;
    let mut h = |s: &AppState| shot(s.clone()).expect("capture").sha256;
    let scene_hash = h(&s);
    let varied = |seed: u64, seconds: f32| {
        let v = ragatta_core::PoseVariation { seed, max_deg: 40.0, joints: vec!["Skeleton_neck_joint_1".into()] };
        let mut s = state("play_head", seconds);
        let scene_id = s.active_scene_id.clone().unwrap();
        s = reconcile(&s, Diff::SetPoseVariation { scene_id, placement_id: "pl_man".into(), variation: Some(v) }).unwrap().0;
        s
    };
    let plain = h(&state("play_head", 0.5));
    let (a, a_again, b, a_later) = (h(&varied(1, 0.5)), h(&varied(1, 0.5)), h(&varied(2, 0.5)), h(&varied(1, 1.1)));
    let plain_later = h(&state("play_head", 1.1));
    engine.shutdown();
    assert_eq!(scene_hash, library_hash, "a scene pose renders exactly like the same library pose");
    assert_ne!(a, plain, "the variation turns the neck on top of the clip pose");
    assert_eq!(a, a_again, "same seed, same image");
    assert_ne!(a, b, "another seed, another offset");
    assert_ne!(a_later, a, "the clip still plays under the variation");
    assert_ne!(a_later, plain_later, "...with the offset at the later time too");
}
