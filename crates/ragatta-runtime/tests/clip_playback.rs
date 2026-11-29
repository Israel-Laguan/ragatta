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
