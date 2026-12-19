//! B-015: what a placement looks like must not depend on what the same engine rendered before it.

use ragatta_core::{AppState, CutAnchorMode, CutDef, Diff, RenderPassMode, load_library_file, load_scene_file, reconcile};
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

/// The fixture with two cuts and an identical camera: `early` hides the skinned CesiumMan, `late` shows it (clip at 0.5 s).
fn cut_state(cut: &str) -> AppState {
    let s = state(true);
    let cut_def = |id: &str, order: u32, hidden: bool| -> CutDef {
        let placements = if hidden { serde_json::json!({ "pl_man": { "visible": false } }) } else { serde_json::json!({}) };
        let anchor = serde_json::json!({ "camera": s.active_camera, "placements": placements });
        serde_json::from_value(serde_json::json!({
            "id": id, "order": order, "name": id, "durationFrames": 24, "deterministicSeed": 0, "start": anchor, "end": anchor,
        }))
        .unwrap()
    };
    let s = reconcile(&s, Diff::UpsertCut { cut: cut_def("early", 0, true) }).unwrap().0;
    let s = reconcile(&s, Diff::UpsertCut { cut: cut_def("late", 1, false) }).unwrap().0;
    reconcile(&s, Diff::SwitchCut { cut_id: cut.into(), anchor: CutAnchorMode::Start, hard_cut: true }).unwrap().0
}

/// B-015 isolation: hidden by an earlier cut, revealed by a later one, on the same warm engine.
#[test]
fn a_skinned_placement_revealed_by_a_later_cut_looks_like_a_fresh_render() {
    let dir = tempfile::tempdir().unwrap();
    let fresh = CaptureEngine::spawn(24);
    let want = match shot(&fresh, cut_state("late"), "fresh.png", dir.path()) {
        Err(RuntimeError::EngineUnavailable(m)) => return eprintln!("SKIP: no render engine: {m}"),
        r => r.expect("capture"),
    };
    fresh.shutdown();
    let warm = CaptureEngine::spawn(24);
    let hidden = shot(&warm, cut_state("early"), "early.png", dir.path());
    let revealed = shot(&warm, cut_state("late"), "late.png", dir.path());
    let again = shot(&warm, cut_state("late"), "late-again.png", dir.path());
    warm.shutdown();
    let (hidden, revealed, again) = (hidden.expect("capture"), revealed.expect("capture"), again.expect("capture"));
    assert_ne!(hidden, want, "the early cut must hide the man, or this compares nothing");
    assert_eq!(revealed, want, "early cut, then late cut");
    assert_eq!(again, want, "late cut twice");
}
