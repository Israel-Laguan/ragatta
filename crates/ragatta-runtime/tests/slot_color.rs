//! B-021: a `#RRGGBB` value on a textured material slot replaces the texture; it does not tint it.

use ragatta_core::{AppState, Diff, RenderPassMode, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// CesiumMan alone (its one slot is textured), optionally with `value` on that slot.
fn state(value: Option<&str>) -> AppState {
    let mut state = AppState::default();
    for a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap() {
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    scene.placements.remove("pl_fig");
    if let Some(v) = value {
        scene.placements.get_mut("pl_man").unwrap().material_overrides.insert("Cesium_Man-effect".into(), v.into());
    }
    reconcile(&state, Diff::LoadScene { scene }).unwrap().0
}

/// Largest channel spread (max - min) among the man's pixels in the pbr pass: 0 for a grey surface under white light.
fn chroma(engine: &CaptureEngine, value: Option<&str>, dir: &Path) -> Result<u8, RuntimeError> {
    let shot = |pass, name: &str| {
        let r = engine.capture(state(value), CaptureRequest { width: 200, height: 150, pass, out_path: dir.join(name) })?;
        Ok::<_, RuntimeError>(image::open(r.path).unwrap().to_rgb8())
    };
    let (mask, pbr) = (shot(RenderPassMode::SemanticMask, "mask.png")?, shot(RenderPassMode::PbrLit, "pbr.png")?);
    let body = mask.enumerate_pixels().filter(|(_, _, p)| p.0 != [0, 0, 0]).map(|(x, y, _)| pbr.get_pixel(x, y).0);
    Ok(body.map(|[r, g, b]| r.max(g).max(b) - r.min(g).min(b)).max().expect("the man is in frame"))
}

#[test]
fn a_colour_on_a_textured_slot_replaces_the_texture() {
    let dir = tempfile::tempdir().unwrap();
    let engine = CaptureEngine::spawn(24);
    let textured = chroma(&engine, None, dir.path());
    if let Err(RuntimeError::EngineUnavailable(m)) = &textured {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let grey = chroma(&engine, Some("#808080"), dir.path());
    engine.shutdown();
    let (textured, grey) = (textured.unwrap(), grey.unwrap());
    assert!(textured > 40, "the embedded texture is coloured, so the check can tell tint from replace: spread {textured}");
    // The key light is slightly blue (#EBF3FA), so a grey surface keeps a small spread.
    assert!(grey <= 20, "a grey colour must replace the texture, not multiply it: spread {grey}");
}
