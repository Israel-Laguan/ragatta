//! B-018: an active bone tag renders as a marker on its bone; inactive tags, and the mask pass, show nothing.

use ragatta_core::{AppState, BoneTag, Diff, RenderPassMode, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// CesiumMan with one tag `dot` on `bone`, shown as `shape`; the placement lists `active` tag ids.
fn state(bone: &str, shape: &str, active: &[&str]) -> AppState {
    let mut state = AppState::default();
    for mut a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap() {
        if a.id == "TEST-CESIUMMAN" {
            let tag = serde_json::from_value::<BoneTag>(
                serde_json::json!({ "id": "dot", "boneName": bone, "shape": shape, "colorHex": "#FF0000", "offset": [0.0, 0.0, 0.0], "scale": [0.3, 0.3, 0.3] }),
            )
            .unwrap();
            a.bone_tags = vec![tag];
        }
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    scene.placements.remove("pl_fig");
    scene.placements.get_mut("pl_man").unwrap().active_tags = active.iter().map(|s| s.to_string()).collect();
    reconcile(&state, Diff::LoadScene { scene }).unwrap().0
}

#[test]
fn an_active_tag_renders_on_its_bone_and_bad_tags_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let mut n = 0;
    let mut shot = |s: AppState, pass: RenderPassMode| {
        n += 1;
        engine.capture(s, CaptureRequest { width: 200, height: 150, pass, out_path: dir.path().join(format!("{n}.png")) })
    };
    let bone = "Skeleton_neck_joint_1";
    let first = shot(state(bone, "sphere", &[]), RenderPassMode::PbrLit);
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let plain = first.expect("capture").sha256;
    let mut h = |s: AppState, pass| shot(s, pass).expect("capture").sha256;
    let (sphere, sphere_again) = (h(state(bone, "sphere", &["dot"]), RenderPassMode::PbrLit), h(state(bone, "sphere", &["dot"]), RenderPassMode::PbrLit));
    let cube = h(state(bone, "cube", &["dot"]), RenderPassMode::PbrLit);
    let other_id = h(state(bone, "sphere", &["not-this-one"]), RenderPassMode::PbrLit);
    let (mask_plain, mask_tagged) =
        (h(state(bone, "sphere", &[]), RenderPassMode::SemanticMask), h(state(bone, "sphere", &["dot"]), RenderPassMode::SemanticMask));
    let bad_shape = shot(state(bone, "teapot", &["dot"]), RenderPassMode::PbrLit);
    let bad_bone = shot(state("no_such_joint", "sphere", &["dot"]), RenderPassMode::PbrLit);
    engine.shutdown();
    assert_ne!(sphere, plain, "the tag is visible");
    assert_eq!(sphere, sphere_again);
    assert_ne!(sphere, cube, "the shape matters");
    assert_eq!(other_id, plain, "a tag the placement does not list is not drawn");
    assert_eq!(mask_tagged, mask_plain, "the mask pass has no tags");
    assert!(matches!(bad_shape, Err(RuntimeError::Asset(m)) if m.contains("teapot")));
    assert!(matches!(bad_bone, Err(RuntimeError::Asset(m)) if m.contains("no_such_joint")));
}
