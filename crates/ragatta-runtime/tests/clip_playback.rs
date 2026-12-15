//! F-007: a clip is shown at the requested time, deterministically, and time wraps modulo the clip duration.

use ragatta_core::{AppState, Diff, RenderPassMode, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Fixture scene with CesiumMan (clip0, 2.0 s walk cycle) showing its clip at `seconds`.
fn state_at_time(seconds: f32) -> AppState {
    let mut state = AppState::default();
    for a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap() {
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    let man = scene.placements.get_mut("pl_man").unwrap();
    man.pose_or_anim = Some("clip0".into());
    man.anim_time_sec = Some(seconds);
    reconcile(&state, Diff::LoadScene { scene }).unwrap().0
}

#[test]
fn clip_time_selects_the_pose_deterministically_and_wraps() {
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let shot = |seconds: f32, name: &str| {
        let req = CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.path().join(name) };
        engine.capture(state_at_time(seconds), req)
    };
    let first = shot(0.5, "a.png");
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let hash = |r: Result<ragatta_runtime::CaptureResult, RuntimeError>| r.expect("capture").sha256;
    let (a, b, other, wrapped) = (hash(first), hash(shot(0.5, "b.png")), hash(shot(1.1, "c.png")), hash(shot(2.5, "d.png")));
    engine.shutdown();
    assert_eq!(a, b, "the same clip time must give identical bytes (warm engine, repeated)");
    assert_ne!(a, other, "a different clip time must show a different pose");
    assert_eq!(a, wrapped, "2.5 s on a 2.0 s clip is 0.5 s");
}

/// T-039: the library's CHAR-SKETCHFAB-A (Basic Human Male) plays its named clips; clip names map to glTF animation indices.
/// Needs the gitignored model under input/, so it skips without it (CI covers clips through CesiumMan above).
#[test]
fn library_walker_plays_named_clips() {
    if !Path::new(ROOT).join("input/sketchfab/Basic-Human-Male-f1775be7/scene.gltf").exists() {
        eprintln!("SKIP: Basic Human Male not downloaded");
        return;
    }
    let mut state = AppState::default();
    for a in load_library_file(&Path::new(ROOT).join("assets/library.json")).unwrap() {
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    let base = scene.placements["pl_man"].clone();
    let at = |clip: &str, seconds: f32| {
        let mut scene = scene.clone();
        let mut p = base.clone();
        (p.asset_id, p.pose_or_anim, p.anim_time_sec) = ("CHAR-SKETCHFAB-A".into(), Some(clip.into()), Some(seconds));
        scene.placements = [("pl_man".into(), p)].into_iter().collect();
        reconcile(&state, Diff::LoadScene { scene }).unwrap().0
    };
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let shot =
        |s: AppState, name: &str| engine.capture(s, CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.path().join(name) });
    let first = shot(at("male_Walk", 0.3), "a.png");
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let hash = |r: Result<ragatta_runtime::CaptureResult, RuntimeError>| r.expect("capture").sha256;
    let a = hash(first);
    let (b, later, idle) = (hash(shot(at("male_Walk", 0.3), "b.png")), hash(shot(at("male_Walk", 0.8), "c.png")), hash(shot(at("male_Idle", 0.3), "d.png")));
    engine.shutdown();
    assert_eq!(a, b, "same clip and time must give identical bytes");
    assert_ne!(a, later, "a later walk time must show a different pose");
    assert_ne!(a, idle, "male_Walk and male_Idle must resolve to different glTF animations");
}

/// B-014: a clip name the glTF does not have is an error, not the animation at the same position in `clips`.
#[test]
fn a_clip_missing_from_the_gltf_is_an_error_not_another_animation() {
    let mut state = state_at_time(0.5);
    state.library.get_mut("TEST-CESIUMMAN").map_or_else(|| panic!("fixture asset id changed"), |a| a.clips = vec!["walk".into()]);
    state.scenes.values_mut().next().unwrap().placements.get_mut("pl_man").unwrap().pose_or_anim = Some("walk".into());
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let r = engine.capture(state, CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.path().join("x.png") });
    engine.shutdown();
    match r {
        Err(RuntimeError::EngineUnavailable(m)) => eprintln!("SKIP: no render engine: {m}"),
        Err(RuntimeError::Asset(m)) => assert!(m.contains("`walk`") && m.contains("clip0"), "{m}"),
        other => panic!("expected an Asset error naming the clip, got {other:?}"),
    }
}
