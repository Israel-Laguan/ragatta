use ragatta_core::assembly::Component;
use ragatta_core::*;
use serde_json::json;

fn comp(license: &str) -> serde_json::Value {
    json!({ "kind": "skin", "sourceUri": "a.glb", "provenance": { "author": "A", "sourceUrl": "https://x", "version": "1", "license": license } })
}

fn asset(license: &str) -> AssetDef {
    serde_json::from_value(json!({
        "id": "HERO", "kind": "Character", "name": "Hero", "sourceUri": "builtin:box",
        "assembly": { "skeleton": "mpfb", "slots": {
            "top": { "variants": { "jacket": comp(license), "shirt": comp("CC0-1.0") } },
            "hair": { "variants": { "short": comp("CC-BY-4.0") } } } }
    }))
    .unwrap()
}

fn scene_state() -> AppState {
    let scene: SceneDoc = serde_json::from_value(json!({ "schemaVersion": 1, "id": "s", "name": "s", "placements": {
        "p1": { "id": "p1", "assetId": "HERO" }, "p2": { "id": "p2", "assetId": "HERO" } } }))
    .unwrap();
    let s = reconcile(&AppState::default(), Diff::ImportAsset { asset: asset("CC0-1.0") }).unwrap().0;
    reconcile(&s, Diff::LoadScene { scene }).unwrap().0
}

#[test]
fn licenses_outside_the_allowlist_and_missing_provenance_are_rejected_without_mutation() {
    let s = scene_state();
    for bad in ["PENDING-VERIFICATION", "GPL-3.0", ""] {
        let before = s.clone();
        assert!(reconcile(&s, Diff::ImportAsset { asset: asset(bad) }).is_err(), "{bad:?}");
        assert_eq!(s, before);
    }
    let mut a = asset("CC0-1.0");
    if let Some(Component::Skin { provenance, .. }) = a.assembly.as_mut().unwrap().slots.get_mut("top").unwrap().variants.get_mut("jacket") {
        provenance.author = " ".into();
    }
    assert!(reconcile(&s, Diff::ImportAsset { asset: a }).unwrap_err().to_string().contains("provenance"));
}

#[test]
fn the_allowlist_is_editable_per_scene() {
    let s = scene_state();
    assert!(reconcile(&s, Diff::ImportAsset { asset: asset("MIT") }).is_err());
    let s = reconcile(&s, Diff::SetLicenseAllowlist { scene_id: "s".into(), licenses: vec!["MIT".into(), "CC0-1.0".into(), "CC-BY-4.0".into()] }).unwrap().0;
    assert!(reconcile(&s, Diff::ImportAsset { asset: asset("MIT") }).is_ok());
    assert!(reconcile(&s, Diff::SetLicenseAllowlist { scene_id: "s".into(), licenses: vec![" ".into()] }).is_err());
}

#[test]
fn placements_choose_variants_independently_and_bad_choices_change_nothing() {
    let s = scene_state();
    let set = |s: &AppState, p: &str, slot: &str, v: &str| {
        reconcile(s, Diff::SetAssemblyChoice { scene_id: "s".into(), placement_id: p.into(), slot: slot.into(), variant: v.into() })
    };
    let s = set(&s, "p1", "top", "shirt").unwrap().0;
    let scene = s.active_scene().unwrap();
    assert_eq!(scene.placements["p1"].assembly_choices["top"], "shirt");
    assert!(scene.placements["p2"].assembly_choices.is_empty());
    assert!(set(&s, "p2", "top", "nope").is_err());
    assert!(set(&s, "p2", "boots", "x").is_err());
    let a = s.library["HERO"].assembly.as_ref().unwrap();
    assert_eq!(a.worn("top", &scene.placements["p2"].assembly_choices).unwrap().0, "jacket");
    assert_eq!(a.worn("top", &scene.placements["p1"].assembly_choices).unwrap().0, "shirt");
    // Round trips through the scene file.
    let again: SceneDoc = serde_json::from_str(&serde_json::to_string(scene).unwrap()).unwrap();
    assert_eq!(&again, scene);
}

fn upsert(s: &AppState, license: &str) -> Result<AppState, ReconcileError> {
    let a: ragatta_core::assembly::CharacterAssemblyDef = serde_json::from_value(json!({ "skeleton": "mpfb", "slots": {
        "top": { "variants": { "cape": comp(license) } } } }))
    .unwrap();
    reconcile(s, Diff::UpsertAssembly { asset_id: "HERO".into(), assembly: a }).map(|r| r.0)
}

#[test]
fn a_scene_assembly_shadows_the_library_one_and_is_checked_by_the_scene_allowlist() {
    let s = scene_state();
    let before = s.clone();
    assert!(upsert(&s, "PENDING-VERIFICATION").is_err());
    assert!(reconcile(&s, Diff::UpsertAssembly { asset_id: "NOPE".into(), assembly: Default::default() }).is_err());
    assert_eq!(s, before, "a rejected upsert changes nothing");

    let s = upsert(&s, "CC-BY-4.0").unwrap();
    let scene = s.active_scene().unwrap();
    assert!(scene.assembly(&s.library["HERO"]).unwrap().slots.contains_key("top"));
    assert!(scene.assembly(&s.library["HERO"]).unwrap().slots["top"].variants.contains_key("cape"), "the scene's assembly wins");
    assert!(s.library["HERO"].assembly.as_ref().unwrap().slots["top"].variants.contains_key("jacket"), "the library entry is untouched");
    // Choices follow the effective assembly.
    let choose = |s: &AppState, v: &str| {
        reconcile(s, Diff::SetAssemblyChoice { scene_id: "s".into(), placement_id: "p1".into(), slot: "top".into(), variant: v.into() })
    };
    assert!(choose(&s, "cape").is_ok());
    assert!(choose(&s, "jacket").is_err(), "the library's variant is shadowed");

    // It is saved with the scene and re-checked on load against that scene's own allowlist.
    let saved = serde_json::to_string(scene).unwrap();
    let reloaded: SceneDoc = serde_json::from_str(&saved).unwrap();
    assert_eq!(&reloaded, scene);
    assert!(reconcile(&s, Diff::LoadScene { scene: reloaded.clone() }).is_ok());
    let mut stricter = reloaded;
    stricter.license_allowlist = Some(vec!["CC0-1.0".into()]);
    assert!(reconcile(&s, Diff::LoadScene { scene: stricter }).is_err(), "CC-BY-4.0 is not in this scene's list");
    let mut bad_choice = scene.clone();
    bad_choice.placements.get_mut("p1").unwrap().assembly_choices.insert("top".into(), "ghost".into());
    assert!(reconcile(&s, Diff::LoadScene { scene: bad_choice }).is_err());
}
