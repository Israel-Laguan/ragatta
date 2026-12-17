//! T-049: an asset's `pivot` lands on the placement position, turned and scaled with the placement.

use ragatta_core::{AppState, Diff, RenderPassMode, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// CesiumMan with `pivot`, placed at `pos` and turned `rot_y` radians; the figure is the only placement.
fn state(pivot: [f32; 3], pos: [f32; 3], rot_y: f32) -> AppState {
    let mut state = AppState::default();
    for mut a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap() {
        if a.id == "TEST-CESIUMMAN" {
            a.pivot = pivot;
        }
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    scene.placements.remove("pl_fig");
    let man = scene.placements.get_mut("pl_man").unwrap();
    (man.transform.pos, man.transform.rot) = (pos, [0.0, rot_y, 0.0]);
    reconcile(&state, Diff::LoadScene { scene }).unwrap().0
}

#[test]
fn the_pivot_point_lands_on_the_placement_and_turns_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let mut n = 0;
    let mut shot = |s: AppState| {
        n += 1;
        engine.capture(s, CaptureRequest { width: 200, height: 150, pass: RenderPassMode::PbrLit, out_path: dir.path().join(format!("{n}.png")) })
    };
    let first = shot(state([0.0; 3], [0.0; 3], 0.0));
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let plain = first.expect("capture").sha256;
    let mut h = |s: AppState| shot(s).expect("capture").sha256;
    // Pivot (0.4, 0, 0): the model shifts by -0.4 in x, so the same picture needs the placement at x = -0.4 and no pivot.
    let shifted = h(state([0.0; 3], [-0.4, 0.0, 0.0], 0.0));
    let pivoted = h(state([0.4, 0.0, 0.0], [0.0; 3], 0.0));
    // Turned half a revolution, the pivot offset flips: +0.4 in x.
    let turned_plain = h(state([0.0; 3], [0.4, 0.0, 0.0], std::f32::consts::PI));
    let turned_pivot = h(state([0.4, 0.0, 0.0], [0.0; 3], std::f32::consts::PI));
    engine.shutdown();
    assert_ne!(plain, shifted, "the shift is visible");
    assert_eq!(pivoted, shifted, "pivot (0.4, 0, 0) is the placement moved by -0.4");
    assert_eq!(turned_pivot, turned_plain, "the pivot turns with the placement");
}
