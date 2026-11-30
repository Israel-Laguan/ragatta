//! T-011: the engine reports GPU memory from the Vulkan memory budget, or `None` where the adapter has none.

use ragatta_core::{AppState, Diff, RenderPassMode, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, Capturer, RuntimeError};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

#[test]
fn gpu_memory_is_consistent_after_a_capture() {
    let mut state = AppState::default();
    for a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap() {
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    let state = reconcile(&state, Diff::LoadScene { scene }).unwrap().0;
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let req = CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.path().join("a.png") };
    if let Err(RuntimeError::EngineUnavailable(m)) = engine.capture(state, req) {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let mem = Capturer::gpu_memory_mb(&engine);
    engine.shutdown();
    eprintln!("gpu_memory_mb after capture: {mem:?}");
    if let Some((used, total)) = mem {
        assert!(total > 0 && used <= total, "used {used} MB must not exceed the budget {total} MB");
    }
}
