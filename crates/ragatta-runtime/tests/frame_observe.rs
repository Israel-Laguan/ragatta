//! T-060: `observe` reports each placement's mask pixels, un-occluded silhouette and evaluated landmark bones, and writes nothing.

use ragatta_core::RenderPassMode;
use ragatta_core::{AppState, AssetDef, Diff, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Fixture scene with boxes `(id, pos, scale)` and CesiumMan (`man`, its `neck` and `eye.L` mapped to real joints, `head` to none) at `man_x`.
fn state(boxes: &[(&str, [f32; 3], f32)], man_x: Option<f32>) -> AppState {
    let mut state = AppState::default();
    let boxdef: AssetDef = serde_json::from_value(serde_json::json!({ "id": "BOX", "name": "box", "sourceUri": "builtin:box" })).unwrap();
    for mut a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap().into_iter().chain([boxdef]) {
        if a.id == "TEST-CESIUMMAN" {
            a.rig_profile = None;
            a.legacy_map.insert("neck".into(), serde_json::from_value(serde_json::json!("Skeleton_neck_joint_1")).unwrap());
            a.legacy_map.insert("eye.L".into(), serde_json::from_value(serde_json::json!("Skeleton_neck_joint_2")).unwrap());
        }
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    let man = scene.placements.remove("pl_man").unwrap();
    scene.placements.clear();
    for (id, pos, scale) in boxes {
        let mut p = man.clone();
        (p.id, p.asset_id, p.pose_or_anim) = (id.to_string(), "BOX".into(), None);
        (p.transform.pos, p.transform.scale) = (*pos, [*scale; 3]);
        scene.placements.insert(id.to_string(), p);
    }
    if let Some(x) = man_x {
        let mut p = man;
        p.id = "man".into();
        p.transform.pos = [x, 0.0, 0.0];
        scene.placements.insert("man".into(), p);
    }
    let mut state = reconcile(&state, Diff::LoadScene { scene }).unwrap().0;
    state.active_camera.pos = [0.0, 0.8, 7.0];
    state.active_camera.target = [0.0, 0.8, 0.0];
    state
}

#[test]
fn observation_reports_occlusion_silhouettes_and_bones() {
    let engine = CaptureEngine::spawn(24);
    // Front box in the middle; `hidden` is smaller and straight behind it; `partial` is behind and shifted sideways; `clear` stands apart.
    let boxes = [("front", [0.0, 0.0, 0.0], 1.0), ("hidden", [0.0, 0.0, -3.0], 0.4), ("partial", [0.9, 0.0, -2.0], 1.0), ("clear", [-2.5, 0.0, 0.0], 1.0)];
    let first = engine.observe(state(&boxes, Some(2.5)), 320, 240);
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let obs = first.expect("observe");
    // Observing must not disturb what a plain capture renders.
    let dir = tempfile::tempdir().unwrap();
    let shot = |n: &str| {
        let req = CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.path().join(n) };
        engine.capture(state(&boxes, Some(2.5)), req).expect("capture").sha256
    };
    let (before, _) = (shot("a.png"), engine.observe(state(&boxes, Some(2.5)), 200, 150).expect("observe"));
    assert_eq!(before, shot("b.png"), "capture hash is unchanged after an observation");
    let again = engine.observe(state(&boxes, Some(2.5)), 320, 240).expect("observe");
    let bad_size = engine.observe(state(&boxes, None), 8, 8);
    // `clear` skips its solo render; rendering it truly alone must give the same silhouette.
    let solo = engine.observe(state(&boxes[3..], None), 320, 240).expect("observe");
    // Straight down (Bevy's look_to fallback): `project` lands the box's top centre inside its rendered silhouette.
    let mut down = state(&[("off", [0.0, 0.0, -1.5], 1.0)], None);
    (down.active_camera.pos, down.active_camera.target) = ([0.0, 8.0, 0.0], [0.0, 0.0, 0.0]);
    let cam = down.active_camera.clone();
    let below = engine.observe(down, 320, 240).expect("observe");
    engine.shutdown();
    assert_eq!(obs, again, "observation is deterministic");
    assert!(matches!(bad_size, Err(RuntimeError::InvalidSize(8, 8))));

    let get = |id: &str| obs.iter().find(|o| o.id == id).unwrap_or_else(|| panic!("no {id}"));
    let fraction = |id: &str| get(id).visible_px as f32 / get(id).silhouette_px as f32;
    assert_eq!(fraction("front"), 1.0);
    assert_eq!(fraction("clear"), 1.0);
    assert_eq!(get("hidden").visible_px, 0);
    assert!(get("hidden").silhouette_px > 0, "a hidden placement still has an in-frame silhouette");
    let partial = fraction("partial");
    assert!(partial > 0.1 && partial < 0.9, "partial occlusion, got {partial}");
    let [x0, _, x1, _] = get("front").bounds.unwrap();
    assert!(x0 < 160 && 160 < x1, "the front box straddles the image centre");
    assert!(get("front").landmarks.is_none(), "a box has no skeleton");

    let man = get("man").landmarks.as_ref().expect("a glTF placement reports landmarks");
    assert_eq!(man["head"], None, "head names no node");
    let neck = man["neck"].expect("neck is mapped");
    // F-033: eyes resolve through the bone map like every other landmark.
    assert!(man["eye.L"].is_some_and(|e| e[1] > neck[1]), "eye.L maps to the upper neck joint: {:?}", man["eye.L"]);
    assert_eq!(man["eye.R"], None, "eye.R names no node");
    assert_eq!((solo[0].silhouette_px, solo[0].bounds), (get("clear").silhouette_px, get("clear").bounds));
    let [x0, y0, x1, y1] = below[0].bounds.expect("box seen from above").map(|n| n as f32);
    let [u, v] = ragatta_capture::frame::project(&cam, 320, 240, [0.0, 1.0, -1.5]).unwrap().map(|n| n * 320.0);
    assert!(x0 < u && u < x1 && y0 < v * 0.75 && v * 0.75 < y1, "({u}, {}) outside {:?}", v * 0.75, below[0].bounds);
    assert!((neck[0] - 2.5).abs() < 1.0 && neck[1] > 0.8 && neck[1] < 2.2, "neck {neck:?} sits above the placement");
}

/// A clip-playing placement keeps its silhouette after a render that left it out: its clip stays resident, so the next
/// render does not reload the file and capture before the reloaded meshes reach the GPU.
#[test]
fn a_clip_placement_survives_a_render_without_it() {
    let engine = CaptureEngine::spawn(24);
    let mut with = state(&[], Some(0.0));
    for p in with.scenes.values_mut().flat_map(|s| s.placements.values_mut()) {
        (p.pose_or_anim, p.anim_time_sec) = (Some("clip0".into()), Some(0.5));
    }
    let first = engine.observe(with.clone(), 160, 120);
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let first = first.expect("observe");
    engine.observe(state(&[("box", [2.0, 0.0, 0.0], 1.0)], None), 160, 120).expect("observe without the man");
    let again = engine.observe(with, 160, 120).expect("observe");
    engine.shutdown();
    assert!(first[0].silhouette_px > 0, "the man is in frame");
    assert_eq!(first, again);
}
