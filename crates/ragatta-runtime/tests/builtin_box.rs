//! F-010: a `builtin:box` placement renders a cube sized by its scale, not the magenta unknown-asset capsule.

use ragatta_core::{AppState, AssetDef, Diff, RenderPassMode, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Fixture scene plus one placement `pl_box` of `asset_id` (None: no extra placement) at `scale`.
fn scene_with(asset_id: Option<&str>, scale: [f32; 3]) -> AppState {
    let mut state = AppState::default();
    let boxdef: AssetDef = serde_json::from_value(serde_json::json!({ "id": "BOX", "name": "box", "sourceUri": "builtin:box" })).unwrap();
    for a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap().into_iter().chain([boxdef]) {
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    if let Some(id) = asset_id {
        let mut p = scene.placements["pl_fig"].clone();
        (p.id, p.asset_id, p.pose_or_anim) = ("pl_box".into(), id.into(), None);
        (p.transform.pos, p.transform.scale) = ([0.0, 0.0, 0.5], scale);
        scene.placements.insert("pl_box".into(), p);
    }
    reconcile(&state, Diff::LoadScene { scene }).unwrap().0
}

#[test]
fn builtin_box_renders_a_scaled_cube() {
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let shot =
        |s: AppState, name: &str| engine.capture(s, CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.path().join(name) });
    let first = shot(scene_with(Some("BOX"), [0.6, 0.8, 0.6]), "a.png");
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let hash = |r: Result<ragatta_runtime::CaptureResult, RuntimeError>| r.expect("capture").sha256;
    let boxed = hash(first);
    let again = hash(shot(scene_with(Some("BOX"), [0.6, 0.8, 0.6]), "b.png"));
    let wider = hash(shot(scene_with(Some("BOX"), [1.2, 0.8, 0.6]), "c.png"));
    let unknown = hash(shot(scene_with(Some("NO-SUCH-ASSET"), [0.6, 0.8, 0.6]), "d.png"));
    let empty = hash(shot(scene_with(None, [1.0; 3]), "e.png"));
    engine.shutdown();
    assert_eq!(boxed, again, "box renders must be deterministic");
    assert_ne!(boxed, empty, "the box must be visible");
    assert_ne!(boxed, unknown, "builtin:box must not fall back to the unknown-asset capsule");
    assert_ne!(boxed, wider, "scale must size the box");
}
