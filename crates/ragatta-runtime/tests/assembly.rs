//! T-069 on the real rigs: a garment glTF is rebound onto the placement's skeleton when the joints match and refused when they do not.
//! RiggedFigure's own file is a compatible garment (same joints, same inverse bind poses); CesiumMan's joints do not exist on it.

use ragatta_core::{AppState, Diff, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, RuntimeError};
use serde_json::json;
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Library files resolve a relative `sourceUri` to an absolute path; a garment's must be written that way too.
fn uri(file: &str) -> String {
    Path::new(ROOT).join("assets/test").join(file).canonicalize().unwrap().to_string_lossy().into_owned()
}

fn state(garment: Option<&str>, choice: Option<&str>) -> AppState {
    let mut state = AppState::default();
    for mut a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap() {
        if a.id == "TEST-RIGGEDFIGURE" {
            let c = |uri: &str| json!({"kind":"skin","sourceUri":uri,"provenance":{"author":"Khronos","sourceUrl":"https://github.com/KhronosGroup/glTF-Sample-Assets","version":"1","license":"CC0-1.0"}});
            let variants: serde_json::Value = garment.map_or(json!({}), |g| json!({"suit": c(&uri(g))}));
            if garment.is_some() {
                a.assembly = Some(serde_json::from_value(json!({"skeleton":"rig","slots":{"outfit":{"variants":variants}}})).unwrap());
            }
        }
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    scene.placements.retain(|id, _| id == "pl_fig");
    let fig = scene.placements.get_mut("pl_fig").unwrap();
    (fig.pose_or_anim, fig.transform.pos) = (None, [0.0; 3]);
    if let Some(c) = choice {
        fig.assembly_choices.insert("outfit".into(), c.into());
    }
    let mut state = reconcile(&state, Diff::LoadScene { scene }).unwrap().0;
    (state.active_camera.pos, state.active_camera.target) = ([0.0, 1.0, 4.0], [0.0, 0.8, 0.0]);
    state
}

#[test]
fn a_compatible_garment_rebinds_and_an_incompatible_one_is_refused() {
    let engine = CaptureEngine::spawn(24);
    let observe = |s: &AppState| engine.observe(s.clone(), 320, 240);
    let plain = observe(&state(None, None));
    if let Err(RuntimeError::EngineUnavailable(m)) = &plain {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let plain = plain.expect("observe");
    let worn = observe(&state(Some("RiggedFigure.glb"), Some("suit")));
    let bad = observe(&state(Some("CesiumMan.glb"), Some("suit")));
    // The same render again: a rejected garment must not leave the engine unusable.
    let again = observe(&state(None, None));
    engine.shutdown();
    let worn = worn.expect("a garment with the base's joints rebinds");
    assert_eq!(worn[0].bounds, plain[0].bounds, "the rebound garment follows the base skeleton: same silhouette");
    assert_eq!(worn[0].landmarks, plain[0].landmarks, "the garment's own skeleton does not replace the base joints");
    let err = bad.expect_err("CesiumMan's joints are not on RiggedFigure").to_string();
    assert!(err.contains("assembly") && err.contains("missing base joint"), "{err}");
    assert_eq!(again.expect("observe"), plain);
}
