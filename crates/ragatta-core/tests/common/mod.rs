//! Shared fixtures for the beat tests.
#![allow(dead_code)]
use ragatta_core::*;
use serde_json::json;
use std::path::Path;

pub const CUT: &str = "CUT-02";

/// The example scene with a 10-frame static cut, one light `key`, and the placement `pl_subject` standing still at the origin.
pub fn state_with(beats: serde_json::Value) -> AppState {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let mut s = AppState::default();
    for a in load_library_file(&root.join("assets/library.json")).unwrap() {
        s = reconcile(&s, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&root.join("docs/schemas/scene-manifest.example.json")).unwrap();
    scene.lights.insert(
        "key".into(),
        serde_json::from_value(json!({ "id": "key", "kind": "directional", "colorHex": "#000000", "intensity": 1.0, "pos": [0, 5, 0] })).unwrap(),
    );
    let cut = scene.cuts.iter_mut().find(|c| c.id == CUT).unwrap();
    cut.duration_frames = 10;
    cut.deterministic_seed = 42;
    cut.end = cut.start.clone();
    cut.beats = serde_json::from_value(beats).unwrap();
    scene.placements.get_mut("pl_subject").unwrap().transform.pos = [0.0; 3];
    reconcile(&s, Diff::LoadScene { scene }).unwrap().0
}

pub fn at(s: &AppState, frame: u32) -> AppState {
    state_at(s, CUT, frame).unwrap()
}
