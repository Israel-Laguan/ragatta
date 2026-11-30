//! F-009: frames differ where a particles beat is active and match the cut without the beat elsewhere.

use ragatta_core::{AppState, Diff, RenderPassMode, load_library_file, load_scene_file, reconcile, state_at};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn scene_with(beats: serde_json::Value) -> AppState {
    let mut state = AppState::default();
    for a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap() {
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    scene.cuts[0].beats = serde_json::from_value(beats).unwrap();
    reconcile(&state, Diff::LoadScene { scene }).unwrap().0
}

#[test]
fn particle_frames_differ_only_while_the_beat_is_active() {
    let beat = serde_json::json!([{ "kind": "particles", "id": "fx", "startFrame": 8, "endFrame": 16, "origin": [0.0, 1.0, 1.5],
        "ratePerSec": 60.0, "lifetimeSec": 0.5, "speedMetersPerSec": 0.6, "sizeM": 0.12, "colorHex": "#ff2020" }]);
    let (with, without) = (scene_with(beat), scene_with(serde_json::json!([])));
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let shot = |s: &AppState, f: u32| {
        let req = CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.path().join(format!("{f}.png")) };
        engine.capture(state_at(s, "CUT-01", f).unwrap(), req)
    };
    let first = shot(&with, 12);
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let hash = |r: Result<ragatta_runtime::CaptureResult, RuntimeError>| r.expect("capture").sha256;
    let active = hash(first);
    let again = hash(shot(&with, 12));
    let (before, after) = (hash(shot(&with, 4)), hash(shot(&with, 20)));
    let (plain_active, plain_before, plain_after) = (hash(shot(&without, 12)), hash(shot(&without, 4)), hash(shot(&without, 20)));
    engine.shutdown();
    assert_eq!(active, again, "same frame, same bytes");
    assert_ne!(active, plain_active, "the beat changes the frame while active");
    assert_eq!((before, after), (plain_before, plain_after), "outside the beat the frame matches the cut without it");
}
