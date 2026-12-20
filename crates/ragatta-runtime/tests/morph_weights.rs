//! T-088 / T-089: end-to-end headless render check that a glTF morph target deforms rendered geometry when
//! `Placement.morph_weights` is set, changing the silhouette in the semantic mask pass.

use ragatta_core::{AppState, Diff, reconcile};
use ragatta_runtime::{CaptureEngine, RuntimeError};
use serde_json::json;
use std::path::PathBuf;

/// Write a minimal valid glTF + binary buffer: a front-facing 0.5 m x 1.0 m quad with one morph target `"widen"`
/// that expands it to 1.5 m x 1.0 m at weight 1.0.
fn write_morphed_quad(dir: &std::path::Path) -> PathBuf {
    let mut bin = Vec::<u8>::new();
    let push_f32 = |buf: &mut Vec<u8>, vals: &[f32]| {
        for v in vals {
            buf.extend_from_slice(&v.to_le_bytes());
        }
    };
    // Positions (48 bytes): CCW quad facing +Z, width 0.5 m (-0.25..0.25), height 1.0 m (-0.5..0.5).
    push_f32(&mut bin, &[-0.25, -0.5, 0.0, 0.25, -0.5, 0.0, 0.25, 0.5, 0.0, -0.25, 0.5, 0.0]);
    // Normals (48 bytes): +Z.
    push_f32(&mut bin, &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
    // Morph target "widen" POSITION deltas (48 bytes): widen X by ±0.5 m (total width 0.5 m -> 1.5 m).
    push_f32(&mut bin, &[-0.5, 0.0, 0.0, 0.5, 0.0, 0.0, 0.5, 0.0, 0.0, -0.5, 0.0, 0.0]);
    // Indices (12 bytes): two triangles.
    for idx in [0u16, 1, 2, 0, 2, 3] {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    std::fs::write(dir.join("quad.bin"), &bin).unwrap();
    let gltf = dir.join("quad.gltf");
    std::fs::write(
        &gltf,
        json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "buffers": [{ "uri": "quad.bin", "byteLength": bin.len() }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 48, "target": 34962 },
                { "buffer": 0, "byteOffset": 48, "byteLength": 48, "target": 34962 },
                { "buffer": 0, "byteOffset": 96, "byteLength": 48 },
                { "buffer": 0, "byteOffset": 144, "byteLength": 12, "target": 34963 }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-0.25, -0.5, 0.0], "max": [0.25, 0.5, 0.0] },
                { "bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0.0, 0.0, 1.0], "max": [0.0, 0.0, 1.0] },
                { "bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-0.5, 0.0, 0.0], "max": [0.5, 0.0, 0.0] },
                { "bufferView": 3, "componentType": 5123, "count": 6, "type": "SCALAR", "min": [0], "max": [3] }
            ],
            "meshes": [{
                "name": "Quad",
                "extras": { "targetNames": ["widen"] },
                "weights": [0.0],
                "primitives": [{
                    "attributes": { "POSITION": 0, "NORMAL": 1 },
                    "indices": 3,
                    "targets": [{ "POSITION": 2 }]
                }]
            }],
            "nodes": [{ "name": "QuadNode", "mesh": 0 }]
        })
        .to_string(),
    )
    .unwrap();
    gltf
}

fn state_for(gltf: &std::path::Path, weight: Option<f32>) -> AppState {
    let mut state = AppState::default();
    let asset = serde_json::from_value(json!({
        "id": "MORPH-QUAD",
        "name": "Quad",
        "sourceUri": gltf.display().to_string(),
        "morphTargets": ["widen"]
    }))
    .unwrap();
    state = reconcile(&state, Diff::ImportAsset { asset }).unwrap().0;
    let morph_weights = weight.map_or_else(|| json!({}), |w| json!({ "widen": w }));
    let scene = serde_json::from_value(json!({
        "schemaVersion": 1,
        "id": "morph_test",
        "name": "morph_test",
        "placements": {
            "quad": { "id": "quad", "assetId": "MORPH-QUAD", "morphWeights": morph_weights }
        }
    }))
    .unwrap();
    let mut state = reconcile(&state, Diff::LoadScene { scene }).unwrap().0;
    (state.active_camera.pos, state.active_camera.target) = ([0.0, 0.0, 3.5], [0.0, 0.0, 0.0]);
    state
}

#[test]
fn morph_target_weights_deform_rendered_gltf_geometry() {
    let dir = tempfile::tempdir().unwrap();
    let gltf = write_morphed_quad(dir.path());
    let engine = CaptureEngine::spawn(24);
    let base = engine.observe(state_for(&gltf, None), 320, 240);
    if let Err(RuntimeError::EngineUnavailable(m)) = &base {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let base = base.expect("observe base");
    let wide = engine.observe(state_for(&gltf, Some(1.0)), 320, 240).expect("observe widened");
    let reset = engine.observe(state_for(&gltf, Some(0.0)), 320, 240).expect("observe reset");
    engine.shutdown();

    for (frame, expected) in [(&wide, 1.5), (&reset, 0.5)] {
        let landmarks = frame[0].landmarks.as_ref().unwrap();
        let width = landmarks["mesh.max"].unwrap()[0] - landmarks["mesh.min"].unwrap()[0];
        assert!((width - expected).abs() < 1e-4, "evaluated width {width}");
    }
    assert!(base[0].silhouette_px > 0, "base quad is visible");
    assert!(
        wide[0].silhouette_px > base[0].silhouette_px * 2,
        "widen=1.0 should roughly triple the quad area: base={} wide={}",
        base[0].silhouette_px,
        wide[0].silhouette_px
    );
    assert_eq!(reset[0].silhouette_px, base[0].silhouette_px, "widen=0.0 matches default rest mesh");
}
