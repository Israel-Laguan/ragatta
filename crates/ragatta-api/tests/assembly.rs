//! T-069 through `Service`: a rejected assembly changes nothing, and an export carries the garments, choices and provenance.

use ragatta_api::service::{AddPlacementReq, ExportSceneReq, ImportAssetReq, LoadSceneReq, Service, SetAssemblyChoiceReq, SetLicenseAllowlistReq};
use ragatta_capture::{CaptureRequest, CaptureResult, Capturer, RuntimeError};
use serde_json::json;

struct NoFile;

impl Capturer for NoFile {
    fn capture(&self, _: ragatta_core::AppState, r: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        Ok(CaptureResult { path: r.out_path, width: r.width, height: r.height, pass: r.pass, sha256: "fake".into() })
    }
    fn shutdown(&self) {}
}

const TEST_ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/test");

fn assembly(garment: &str, license: &str) -> serde_json::Value {
    json!({"skeleton":"rig","slots":{"outfit":{"variants":{"suit":{"kind":"skin","sourceUri":garment,
        "provenance":{"author":"Ada","sourceUrl":"https://example.test/suit","version":"2","license":license}}}}}})
}

#[test]
fn export_carries_garments_choices_and_component_provenance() {
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(NoFile, d.path().join("out"), d.path().join("blobs")).unwrap();
    let scene = json!({"schemaVersion":1,"id":"s","name":"s"});
    svc.load_scene(LoadSceneReq { path: None, scene: Some(serde_json::from_value(scene).unwrap()) }).unwrap();
    let req: ImportAssetReq = serde_json::from_value(json!({"path": format!("{TEST_ASSETS}/CesiumMan.glb"), "id":"MAN"})).unwrap();
    svc.import_asset(req).unwrap();
    let placement = |id: &str| -> AddPlacementReq { serde_json::from_value(json!({"id":id,"asset_id":"MAN"})).unwrap() };
    svc.add_placement(placement("a")).unwrap();
    svc.add_placement(placement("b")).unwrap();

    let garment = format!("{TEST_ASSETS}/RiggedFigure.glb");
    let err = svc.upsert_assembly("MAN".into(), assembly(&garment, "PENDING-VERIFICATION")).unwrap_err();
    assert_eq!(err.status, 422);
    assert!(svc.get_scene().unwrap()["scene"]["placements"]["a"]["assemblyChoices"].is_null());
    let missing = svc.upsert_assembly("MAN".into(), assembly(&format!("{TEST_ASSETS}/no-such-file.glb"), "CC0-1.0")).unwrap_err();
    assert_eq!(missing.status, 400, "a garment that is not a readable glTF is refused before an export could copy it");
    svc.set_license_allowlist(SetLicenseAllowlistReq { licenses: vec!["CC0-1.0".into(), "CC-BY-4.0".into(), "CC-BY-SA-4.0".into()] }).unwrap();
    svc.upsert_assembly("MAN".into(), assembly(&garment, "CC-BY-SA-4.0")).unwrap();
    svc.set_assembly_choice("a".into(), SetAssemblyChoiceReq { slot: "outfit".into(), variant: "suit".into() }).unwrap();

    let exported = svc.export_scene(ExportSceneReq { out_dir: Some("bundle".into()) }).unwrap();
    let dir = std::path::PathBuf::from(exported["directory"].as_str().unwrap());
    let library = ragatta_core::load_library_file(&dir.join("library.json")).unwrap();
    let ragatta_core::assembly::Component::Skin { source_uri, .. } = &library[0].assembly.as_ref().unwrap().slots["outfit"].variants["suit"] else {
        panic!("skin")
    };
    assert!(
        std::path::Path::new(source_uri).is_file() && source_uri.starts_with(dir.canonicalize().unwrap().to_str().unwrap()),
        "the garment is copied into the bundle: {source_uri}"
    );
    let scene = ragatta_core::load_scene_file(&dir.join("scene.json")).unwrap();
    assert_eq!(scene.placements["a"].assembly_choices["outfit"], "suit");
    assert!(scene.placements["b"].assembly_choices.is_empty(), "choices are per placement");
    assert_eq!(scene.license_allowlist.as_ref().unwrap().len(), 3);
    assert!(scene.assembly_overrides.is_empty(), "the bundle's library carries the assembly, not the scene file");
    assert!(svc.get_scene().unwrap()["scene"]["assemblyOverrides"]["MAN"]["slots"]["outfit"].is_object(), "the live scene keeps it for saving");
    assert!(std::fs::read_to_string(dir.join("ATTRIBUTION.md")).unwrap().contains("Ada, CC-BY-SA-4.0, https://example.test/suit"));
}

#[test]
fn character_shadow_is_local_and_undo_restores_compiled_body() {
    use ragatta_core::Diff;
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(NoFile, d.path().join("out"), d.path().join("blobs")).unwrap();
    let doc = ragatta_capture::character::libraries(&[format!("{TEST_ASSETS}/test-library.json").into()]).unwrap();
    let asset = doc.assets.into_iter().find(|a| a.id == "TEST-CESIUMMAN").unwrap();
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    let mut character: ragatta_core::CharacterDef = serde_json::from_value(json!({"id":"guest","assetId":"TEST-CESIUMMAN"})).unwrap();
    svc.dispatch(Diff::ImportCharacter { character: character.clone() }).unwrap();
    let load = |id: &str| {
        let scene = json!({"schemaVersion":2,"id":id,"name":id,"placements":{"p":{"id":"p","assetId":"TEST-CESIUMMAN","characterId":"guest"}}});
        svc.load_scene(LoadSceneReq { path: None, scene: Some(serde_json::from_value(scene).unwrap()) }).unwrap();
    };
    load("first");
    let state = svc.bus.state();
    let mut next = state.clone();
    let mut other = next.scenes["first"].placements["p"].clone();
    other.id = "q".into();
    next.scenes.get_mut("first").unwrap().placements.insert("q".into(), other);
    let mut derived = state.compiled["p"].clone();
    derived.memory_estimate.geometry_bytes = 10 * 1024 * 1024;
    next.compiled.insert("q".into(), derived);
    let snap = ragatta_core::ResourceSnapshot { ram_total_mb: 100, ram_available_mb: 20, ..Default::default() };
    assert!(ragatta_core::ResourcePolicy::check_compiled(&state, &next, &snap).is_ok());
    next.scenes.get_mut("first").unwrap().placements.get_mut("q").unwrap().character_id = Some("second".into());
    assert!(ragatta_core::ResourcePolicy::check_compiled(&state, &next, &snap).is_err());
    let outfit = next.compiled.get_mut("q").unwrap();
    outfit.id = "other-outfit".into();
    outfit.memory_estimate.geometry_bytes = 0;
    outfit.memory_estimate.texture_bytes = 10 * 1024 * 1024;
    assert!(ragatta_core::ResourcePolicy::check_compiled(&state, &next, &snap).is_err());
    let original = svc.bus.state().compiled["p"].source_uri.clone();
    character.proportions.height = 1.1;
    svc.upsert_character(character.clone()).unwrap();
    assert_ne!(svc.bus.state().compiled["p"].source_uri, original);
    svc.undo().unwrap();
    assert_eq!(svc.bus.state().compiled["p"].source_uri, original);
    svc.upsert_character(character).unwrap();
    let bundle = svc.export_scene(ExportSceneReq { out_dir: Some("shadow".into()) }).unwrap();
    let path = std::path::Path::new(bundle["directory"].as_str().unwrap());
    assert!(ragatta_core::load_library_document(&path.join("library.json")).unwrap().characters.is_empty());
    assert_eq!(ragatta_core::load_scene_file(&path.join("scene.json")).unwrap().character_overrides["guest"].proportions.height, 1.1);
    load("second");
    assert_eq!(svc.bus.state().compiled["p"].source_uri, original);
    assert_eq!(svc.list_characters().unwrap()["characters"]["guest"]["proportions"]["height"], 1.0);
}

#[test]
fn strict_open_detects_lost_garment_before_replacing_scene() {
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(NoFile, d.path().join("out"), d.path().join("blobs")).unwrap().with_sessions_dir(d.path().join("sessions"));
    let scene = json!({"schemaVersion":1,"id":"s","name":"s"});
    svc.load_scene(LoadSceneReq { path: None, scene: Some(serde_json::from_value(scene).unwrap()) }).unwrap();
    svc.import_asset(serde_json::from_value(json!({"path":format!("{TEST_ASSETS}/CesiumMan.glb"),"id":"MAN"})).unwrap()).unwrap();
    svc.add_placement(serde_json::from_value(json!({"id":"a","asset_id":"MAN"})).unwrap()).unwrap();
    let garment = d.path().join("suit.glb");
    std::fs::copy(format!("{TEST_ASSETS}/RiggedFigure.glb"), &garment).unwrap();
    svc.upsert_assembly("MAN".into(), assembly(garment.to_str().unwrap(), "CC0-1.0")).unwrap();
    svc.save_session("wardrobe".into()).unwrap();
    std::fs::remove_file(garment).unwrap();
    let before = svc.get_scene().unwrap();
    assert_eq!(svc.open_session_with_options("wardrobe".into(), true).unwrap_err().status, 409);
    assert_eq!(before, svc.get_scene().unwrap());
}

#[test]
fn profiled_pose_patch_preserves_angle_branch_and_resolves_alias_removal() {
    use ragatta_core::{BoneTarget, CanonicalBone, Diff};
    let d = tempfile::tempdir().unwrap();
    let svc = Service::new(NoFile, d.path().join("out"), d.path().join("blobs")).unwrap();
    let mut asset = ragatta_core::load_library_file(&std::path::Path::new(TEST_ASSETS).join("test-library.json")).unwrap().remove(0);
    let id = asset.id.clone();
    let head = asset.rig_profile.as_ref().unwrap().bones[&CanonicalBone::Head].node_name.clone();
    asset.legacy_map.insert("Alias".into(), BoneTarget::Node(head));
    svc.dispatch(Diff::ImportAsset { asset }).unwrap();
    svc.load_scene(LoadSceneReq { path: None, scene: Some(serde_json::from_value(json!({"schemaVersion":2,"id":"s","name":"s"})).unwrap()) }).unwrap();
    let patch = |args| svc.upsert_pose(id.clone(), "turn".into(), serde_json::from_value(args).unwrap()).unwrap();
    patch(json!({"bone_overrides":{"Alias":[25,90,30]}}));
    let saved = patch(json!({"label":"renamed"}));
    assert_eq!(saved["pose"]["boneOverrides"]["Alias"], json!([25.0, 90.0, 30.0]));
    let removed = patch(json!({"bone_overrides":{"Alias":null}}));
    assert_eq!(removed["pose"]["boneOverrides"], json!({}));
    assert!(removed["pose"]["rotations"].is_null());
}
