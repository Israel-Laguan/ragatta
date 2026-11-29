//! T-031: a texture handle that failed to load is reloaded on the next capture once the file exists.

use ragatta_core::{AppState, Diff, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

#[test]
fn failed_texture_is_retried_when_the_file_appears() {
    if !Path::new(ROOT).join("input/source/HumanModels.glb").exists() || !Path::new(ROOT).join("input/sketchfab").exists() {
        return eprintln!("SKIP: input models are not present");
    }
    let mut state = AppState::default();
    for a in load_library_file(&Path::new(ROOT).join("assets/library.json")).unwrap() {
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let scene = load_scene_file(&Path::new(ROOT).join("docs/schemas/scene-manifest.example.json")).unwrap();
    state = reconcile(&state, Diff::LoadScene { scene }).unwrap().0;
    let sid = state.active_scene_id.clone().unwrap();

    let dir = tempfile::tempdir().unwrap();
    let tex = dir.path().join("late.png");
    let value = tex.display().to_string();
    for pl in ["pl_observer", "pl_subject"] {
        let d = Diff::SetMaterialOverride { scene_id: sid.clone(), placement_id: pl.into(), slot: "Skin".into(), value: value.clone() };
        state = reconcile(&state, d).unwrap().0;
    }

    let engine = CaptureEngine::spawn(24);
    let req = |name: &str| CaptureRequest { width: 160, height: 90, pass: ragatta_core::RenderPassMode::PbrLit, out_path: dir.path().join(name) };
    let first = engine.capture(state.clone(), req("a.png"));
    if let Err(RuntimeError::EngineDied(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    assert!(matches!(first, Err(RuntimeError::Asset(_))), "a missing texture must fail the capture: {first:?}");

    image::RgbImage::from_pixel(4, 4, image::Rgb([200, 30, 30])).save(&tex).unwrap();
    let second = engine.capture(state, req("b.png"));
    engine.shutdown();
    assert!(second.is_ok(), "the texture now exists, so the failed handle must be reloaded: {second:?}");
}
