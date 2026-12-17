//! B-015: what a placement looks like must not depend on what the same engine rendered before it.

use ragatta_core::{AppState, Diff, RenderPassMode, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The fixture scene with CesiumMan showing its clip at 0.5 s and the rigged figure (pose `seated`) shown or hidden.
fn state(visible: bool) -> AppState {
    let mut state = AppState::default();
    for a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap() {
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    let man = scene.placements.get_mut("pl_man").unwrap();
    (man.pose_or_anim, man.anim_time_sec) = (Some("clip0".into()), Some(0.5));
    scene.placements.get_mut("pl_fig").unwrap().visible = visible;
    reconcile(&state, Diff::LoadScene { scene }).unwrap().0
}

fn shot(engine: &CaptureEngine, s: AppState, name: &str, dir: &Path) -> Result<String, RuntimeError> {
    engine.capture(s, CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.join(name) }).map(|r| r.sha256)
}

#[test]
fn a_placement_revealed_on_a_warm_engine_looks_like_one_on_a_fresh_engine() {
    let dir = tempfile::tempdir().unwrap();
    let fresh = CaptureEngine::spawn(24);
    let want = match shot(&fresh, state(true), "fresh.png", dir.path()) {
        Err(RuntimeError::EngineUnavailable(m)) => return eprintln!("SKIP: no render engine: {m}"),
        r => r.expect("capture"),
    };
    fresh.shutdown();
    let warm = CaptureEngine::spawn(24);
    // Results are kept until the engine is shut down, so a failed capture cannot skip the shutdown.
    let hidden = shot(&warm, state(false), "hidden.png", dir.path());
    let revealed = shot(&warm, state(true), "revealed.png", dir.path());
    // Visible twice in a row: the second capture reuses everything the first loaded.
    let again = shot(&warm, state(true), "again.png", dir.path());
    warm.shutdown();
    let (_, revealed, again) = (hidden.expect("capture"), revealed.expect("capture"), again.expect("capture"));
    assert_eq!(revealed, want, "hidden, then revealed");
    assert_eq!(again, want, "revealed twice");
}
