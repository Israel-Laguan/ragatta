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
