//! Local renderer checks. WGPU_ADAPTER_NAME=llvmpipe cargo test -p ragatta-api --test retests -- --ignored --nocapture --test-threads=1
#![cfg(feature = "engine")]
use ragatta_api::service::{LoadSceneReq, Service};
use ragatta_capture::blob::sha256_hex;
use ragatta_core::{Diff, load_library_file};
use ragatta_runtime::CaptureEngine;
use serde_json::{Value, from_value, json};
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const MATRIX: &str = "spikes/s011-matrix-stress";

fn studio() -> (Service, tempfile::TempDir) {
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(CaptureEngine::spawn(24), d.path().join("out"), d.path().join("blobs")).unwrap().with_sessions_dir(d.path().join("sessions"));
    (svc, d)
}

fn shot(positions: &[(&str, &str, f32)], scale: f32) -> Value {
    let camera = json!({"pos":[0,1,5],"target":[0,1,0],"focalLengthMm":35});
    let mut scene = json!({"schemaVersion":1,"id":"check","name":"check","renderWidth":320,"renderHeight":180,"placements":{},
        "cuts":[{"id":"a","name":"a","order":1,"durationFrames":8,"deterministicSeed":1,"start":{"camera":camera},"end":{"camera":camera}}]});
    for &(id, asset, z) in positions {
        scene["placements"][id] = json!({"id":id,"assetId":asset,"transform":{"pos":[0,0,z],"rot":[0,0,0],"scale":[scale,scale,scale]}});
    }
    scene
}
fn load(svc: &Service, scene: Value) {
    svc.load_scene(LoadSceneReq { path: None, scene: Some(scene) }).unwrap();
}
fn actor<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["placements"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()
}

#[test]
#[ignore = "renderer; see module command"]
fn alternating_clips_keep_their_silhouettes() {
    let (svc, d) = studio();
    for asset in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap() {
        svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    }
    let mut scene = shot(&[("figure", "TEST-RIGGEDFIGURE", 0.), ("man", "TEST-CESIUMMAN", 0.)], 1.);
    for id in ["figure", "man"] {
        scene["placements"][id]["poseOrAnim"] = json!("clip0");
    }
    let mut other = scene["cuts"][0].clone();
    other["id"] = json!("b");
    other["order"] = json!(2);
    for anchor in ["start", "end"] {
        other[anchor]["placements"] = json!({"figure":{"visible":false}});
        scene["cuts"][0][anchor]["placements"] = json!({"man":{"visible":false}});
    }
    scene["cuts"].as_array_mut().unwrap().push(other);
    load(&svc, scene);
    let report = |id| svc.frame_report(from_value(json!({"cut_id":id,"frame":0})).unwrap()).unwrap();
    let mask = |id| {
        let r = svc.render_sequence(from_value(json!({"cut_id":id,"passes":["mask"],"from":0,"to":0})).unwrap()).unwrap();
        let f = &r["frames"][0];
        let bytes = std::fs::read(f["path"].as_str().unwrap()).unwrap();
        assert_eq!(sha256_hex(&bytes), f["sha256"]);
        let img = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), (320, 180));
        assert!(img.pixels().any(|p| p.0 != [0; 3]));
        img
    };
    let a = report("a");
    let b = report("b");
    assert_eq!(actor(&a, "figure")["visible"], true);
    assert_eq!(actor(&b, "man")["visible"], true);
    let (first, second) = (mask("a"), mask("b"));
    assert_ne!(first, second);
    for (cut, expected, baseline) in [("a", &first, &a), ("b", &second, &b)] {
        assert_eq!(report(cut), *baseline);
        svc.export_contact_sheet(from_value(json!({"pass":"mask"})).unwrap()).unwrap();
        let path = d.path().join(format!("out/contact-sheet/{cut}-start-mask.png"));
        assert_eq!(&image::open(path).unwrap().to_rgb8(), expected);
        assert_eq!(&mask(cut), expected);
    }
    svc.shutdown();
}

#[test]
#[ignore = "renderer and S-015 Business-Man asset; see module command"]
fn modular_eye_midpoint_head_fallback_and_missing_bones() {
    let (svc, _dir) = studio();
    let suit = load_library_file(&Path::new(ROOT).join(MATRIX).join("library.json")).unwrap().into_iter().find(|a| a.id == "SUIT").unwrap();
    let credit = suit.attribution.as_ref().unwrap();
    let component = json!({"kind":"node","node":"Object_79","provenance":{"author":credit.author,"sourceUrl":credit.source_url,"license":"CC-BY-4.0","version":"b6f6740f"}});
    for mode in ["eyes", "head", "missing"] {
        let mut asset = suit.clone();
        asset.id = mode.into();
        if mode == "eyes" {
            asset.legacy_map.insert("eye.L".into(), from_value(json!("Eye_L_015")).unwrap());
            asset.legacy_map.insert("eye.R".into(), from_value(json!("Eye_R_016")).unwrap());
        } else if mode == "missing" {
            asset.legacy_map.remove("head");
        }
        svc.dispatch(Diff::ImportAsset { asset }).unwrap();
        load(&svc, shot(&[("viewer", mode, 0.), ("subject", mode, -3.)], 1.));
        svc.upsert_assembly(mode.into(), json!({"skeleton":"SUIT","slots":{"body":{"variants":{"suit":component}}}})).unwrap();
        let before = svc.bus.state();
        let report = svc.frame_report(from_value(json!({"cut_id":"a"})).unwrap()).unwrap();
        let lm = &actor(&report, "viewer")["landmarks"];
        let r = svc.frame_cut(
            "a".into(),
            from_value(json!({"pov_placement_id":"viewer","targets":[{"placement_id":"subject","screen_u":0.5,"screen_v":0.5}]})).unwrap(),
        );
        if mode == "missing" {
            assert_eq!(r.unwrap_err().status, 400);
            assert_eq!(svc.bus.state(), before);
            svc.undo().unwrap();
            assert!(svc.bus.state().active_scene().unwrap().assembly_overrides.is_empty());
            continue;
        }
        let r = r.unwrap();
        assert_eq!(r["diagnostics"]["eyeSource"], mode);
        let pos = |key: &str, i: usize| lm[key]["world"][i].as_f64().unwrap();
        let error = (0..3)
            .map(|i| {
                let want = if mode == "eyes" { (pos("eye.L", i) + pos("eye.R", i)) / 2. } else { pos("head", i) };
                (r["camera"]["pos"][i].as_f64().unwrap() - want).powi(2)
            })
            .sum::<f64>()
            .sqrt();
        assert!(error < 0.01, "{mode}: {error} m");
    }
    svc.shutdown();
}

#[test]
#[ignore = "renderer; see module command"]
fn scaled_head_clearance_uses_mesh_or_reports_uncertainty() {
    let (svc, d) = studio();
    // A rigid triangular head with a known 40 cm crown. A second copy is attached to
    // the parent instead, so the renderer sees exactly the same silhouette but only a bone estimate.
    let vertices = [-0.2f32, 0., 0., 0.2, 0., 0., 0., 0.4, 0.];
    std::fs::write(d.path().join("head.bin"), vertices.into_iter().flat_map(f32::to_le_bytes).collect::<Vec<_>>()).unwrap();
    for mesh in [true, false] {
        let gltf = json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
            "nodes":[{"name":"root","translation":[0,1,0],"children":if mesh{json!([1])}else{json!([1,2])}},
            {"name":"skull","children":if mesh{json!([2])}else{json!([])}},{"name":"crown","mesh":0}],
            "buffers":[{"uri":"head.bin","byteLength":36}],"bufferViews":[{"buffer":0,"byteLength":36}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-0.2,0,0],"max":[0.2,0.4,0]}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]});
        let path = d.path().join(format!("head-{mesh}.gltf"));
        std::fs::write(&path, gltf.to_string()).unwrap();
        let id = if mesh { "mesh" } else { "bone" };
        let asset = from_value(json!({"id":id,"name":id,"sourceUri":path,"kind":"Character","boneMap":{"head":"skull"}})).unwrap();
        svc.dispatch(Diff::ImportAsset { asset }).unwrap();
        for scale in [0.6, 1.4] {
            load(&svc, shot(&[("hero", id, 0.)], scale));
            let r = svc.frame_cut("a".into(), from_value(json!({"targets":[{"placement_id":"hero","screen_u":0.5,"screen_v":0.35}]})).unwrap()).unwrap();
            let p = actor(&r["report"], "hero");
            assert_eq!(p["headTopSource"], id, "{r}");
            if mesh {
                assert_eq!(p["headClipped"], false);
            } else {
                assert_eq!(r["diagnostics"]["headClearance"]["hero"], "unverified");
                let delta = p["headTopMargin"].as_f64().unwrap() - p["bounds"]["top"].as_f64().unwrap();
                println!("scale {scale}: crown underestimate {:.3} m, margin error {delta:.4}", 0.4 * scale - 0.2);
                assert!(delta > 0.);
            }
        }
    }
    svc.shutdown();
}

#[test]
#[ignore = "local S-011 scenes, glTFs and renderer; see module command"]
fn screen_targets_in_the_four_stress_compositions() {
    let (svc, _dir) = studio();
    let base = Path::new(ROOT).join(MATRIX);
    for asset in load_library_file(&base.join("library.json")).unwrap().into_iter().filter(|a| matches!(a.id.as_str(), "CITIZEN-M" | "CITIZEN-F" | "SUIT")) {
        svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    }
    // Isolate the principals at frame zero with the generated cameras, path beats and pose samples.
    // Background occlusion and prop alignment belong to the full S-012 run.
    for (file, cut, ids, frac) in [
        ("1-walk", "CROSSWALK", ["wait_004", "wait_007", "wait_010"], 0.23),
        ("2-bump", "BUMP-OTS", ["bump_a", "neo", "morpheus"], 0.45),
        ("3-red", "RED-POV", ["red_dark_0", "red", "red_dark_3"], 0.28),
        ("4-agent", "AGENT-3SHOT", ["neo", "morpheus", "agent"], 0.49),
    ] {
        let mut scene: Value = serde_json::from_slice(&std::fs::read(base.join(format!("out/scene-{file}.json"))).unwrap()).unwrap();
        scene["placements"].as_object_mut().unwrap().retain(|id, _| ids.contains(&id.as_str()));
        scene["cuts"].as_array_mut().unwrap().retain(|c| c["id"] == cut);
        let c = &mut scene["cuts"][0];
        c["beats"].as_array_mut().unwrap().retain(|b| b["placementId"].as_str().is_some_and(|id| ids.contains(&id)));
        for anchor in ["start", "end"] {
            if let Some(overrides) = c[anchor]["placements"].as_object_mut() {
                overrides.retain(|id, _| ids.contains(&id.as_str()));
            }
        }
        load(&svc, scene);
        let targets: Vec<_> = ids
            .into_iter()
            .zip(if cut == "CROSSWALK" { [0.24, 0.5, 0.76] } else { [0.3, 0.5, 0.7] })
            .map(|(id, u)| {
                let mut target = json!({"placement_id":id,"screen_u":u,"screen_v":0.36,"landmark":"neck"});
                if id == ids[1] {
                    target["torso_height_frac"] = json!(frac);
                }
                target
            })
            .collect();
        let r = svc.frame_cut(cut.into(), from_value(json!({"targets":targets,"width":480,"height":202})).unwrap()).unwrap();
        let report = svc.frame_report(from_value(json!({"cut_id":cut,"width":480,"height":202})).unwrap()).unwrap();
        let x = ids.map(|id| actor(&report, id)["landmarks"]["neck"]["screen"][0].as_f64().unwrap());
        let th = actor(&report, ids[1])["torsoHeightFraction"].as_f64().unwrap();
        println!("{cut}: {x:?}, torso {th}, rounds {}", r["diagnostics"]["rounds"]);
        assert!(x[0] < x[1] && x[1] < x[2] && (th - frac).abs() < 0.02, "{cut}: {x:?}, {th}");
    }
    svc.shutdown();
}
