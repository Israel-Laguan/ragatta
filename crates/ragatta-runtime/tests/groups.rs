//! F-018: a grouped placement renders at its world position (group transform applied), same as an ungrouped one put there.

use ragatta_core::{AppState, AssetDef, Diff, GroupDef, RenderPassMode, Transform3D, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Fixture scene plus a box at `local`; with `group_at` it sits in a group placed there.
fn scene(local: [f32; 3], group_at: Option<[f32; 3]>) -> AppState {
    let mut state = AppState::default();
    let boxdef: AssetDef = serde_json::from_value(serde_json::json!({ "id": "BOX", "name": "box", "sourceUri": "builtin:box" })).unwrap();
    for a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap().into_iter().chain([boxdef]) {
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    let mut p = scene.placements["pl_fig"].clone();
    (p.id, p.asset_id, p.pose_or_anim) = ("pl_box".into(), "BOX".into(), None);
    (p.transform.pos, p.transform.scale) = (local, [0.6, 0.8, 0.6]);
    if let Some(pos) = group_at {
        p.group = Some("g".into());
        scene.groups.insert(
            "g".into(),
            GroupDef { id: "g".into(), name: "g".into(), transform: Transform3D { pos, ..Default::default() }, visible: true, pose_variation: None },
        );
    }
    scene.placements.insert("pl_box".into(), p);
    reconcile(&state, Diff::LoadScene { scene }).unwrap().0
}

#[test]
fn grouped_placement_renders_at_its_world_position() {
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let shot =
        |s: AppState, name: &str| engine.capture(s, CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.path().join(name) });
    let first = shot(scene([0.0, 0.0, 0.5], None), "a.png");
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let hash = |r: Result<ragatta_runtime::CaptureResult, RuntimeError>| r.expect("capture").sha256;
    let plain = hash(first);
    // Local (0, 0, 0.25) under a group at (0, 0, 0.25) lands on the same spot as the plain box.
    let grouped = hash(shot(scene([0.0, 0.0, 0.25], Some([0.0, 0.0, 0.25])), "b.png"));
    // The same local position without the group offset renders somewhere else.
    let unshifted = hash(shot(scene([0.0, 0.0, 0.25], Some([0.0, 0.0, 0.0])), "c.png"));
    engine.shutdown();
    assert_eq!(plain, grouped, "group offset + local position must equal the world position");
    assert_ne!(plain, unshifted, "the group transform must move its members");
}
