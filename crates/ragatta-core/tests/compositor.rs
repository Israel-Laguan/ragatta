//! F-015: the Diffs the desktop Scene Compositor needs (placement upsert, lights, cuts).

use ragatta_core::*;
use std::path::Path;

fn loaded() -> AppState {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let mut s = AppState::default();
    for a in load_library_file(&root.join("assets/library.json")).unwrap() {
        s = reconcile(&s, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let scene = load_scene_file(&root.join("docs/schemas/scene-manifest.example.json")).unwrap();
    reconcile(&s, Diff::LoadScene { scene }).unwrap().0
}

fn apply(s: &AppState, d: Diff) -> Result<AppState, ReconcileError> {
    reconcile(s, d).map(|r| r.0)
}

#[test]
fn upsert_placement_replaces_or_adds_and_validates() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let mut p = s.active_scene().unwrap().placements["pl_subject"].clone();
    p.transform.pos = [1.0, 0.0, 2.0];
    p.pose_or_anim = None;
    let s2 = apply(&s, Diff::UpsertPlacement { scene_id: sid.clone(), placement: p.clone() }).unwrap();
    assert_eq!(s2.active_scene().unwrap().placements["pl_subject"], p);
    p.id = "pl_new".into();
    let s3 = apply(&s2, Diff::UpsertPlacement { scene_id: sid.clone(), placement: p.clone() }).unwrap();
    assert_eq!(s3.active_scene().unwrap().placements.len(), 16);
    p.asset_id = "NO-SUCH".into();
    assert!(matches!(apply(&s3, Diff::UpsertPlacement { scene_id: sid.clone(), placement: p.clone() }), Err(ReconcileError::UnknownAsset(_))));
    p.asset_id = "ENV-BOX".into();
    p.transform.pos[0] = f32::NAN;
    assert!(apply(&s3, Diff::UpsertPlacement { scene_id: sid, placement: p }).is_err());
}

#[test]
fn lights_upsert_validate_and_remove() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let mut l = s.active_scene().unwrap().lights["sun_key"].clone();
    l.id = "fill".into();
    l.kind = "point".into();
    let s2 = apply(&s, Diff::UpsertLight { scene_id: sid.clone(), light: l.clone() }).unwrap();
    assert_eq!(s2.active_scene().unwrap().lights.len(), 2);
    for bad in [
        LightDef { kind: "spot".into(), ..l.clone() },
        LightDef { color_hex: "#XYZ".into(), ..l.clone() },
        LightDef { color_hex: "white".into(), ..l.clone() },
        LightDef { intensity: -1.0, ..l.clone() },
    ] {
        assert!(apply(&s2, Diff::UpsertLight { scene_id: sid.clone(), light: bad }).is_err());
    }
    let s3 = apply(&s2, Diff::RemoveLight { scene_id: sid.clone(), light_id: "fill".into() }).unwrap();
    assert_eq!(s3.active_scene().unwrap().lights.len(), 1);
    assert!(apply(&s3, Diff::RemoveLight { scene_id: sid, light_id: "fill".into() }).is_err());
}

#[test]
fn cuts_upsert_in_order_validate_and_remove_clears_the_active_cut() {
    let s = loaded();
    let mut c = s.active_scene().unwrap().cuts[0].clone();
    (c.id, c.order) = ("CUT-00".into(), 0);
    let s2 = apply(&s, Diff::UpsertCut { cut: c.clone() }).unwrap();
    let ids: Vec<_> = s2.active_scene().unwrap().cuts.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["CUT-00", "CUT-01", "CUT-02"], "kept in `order`");
    c.start.camera.focal_length_mm = 0.0;
    assert!(apply(&s2, Diff::UpsertCut { cut: c }).is_err());

    let s3 = apply(&s2, Diff::SwitchCut { cut_id: "CUT-00".into(), anchor: CutAnchorMode::Start, hard_cut: true }).unwrap();
    let s4 = apply(&s3, Diff::RemoveCut { cut_id: "CUT-00".into() }).unwrap();
    assert_eq!((s4.active_scene().unwrap().cuts.len(), s4.active_cut_id.clone()), (2, None));
    assert!(matches!(apply(&s4, Diff::RemoveCut { cut_id: "CUT-00".into() }), Err(ReconcileError::UnknownCut(_))));
}

#[test]
fn cut_override_transforms_and_asset_slot_colours_are_validated() {
    let s = loaded();
    let mut c = s.active_scene().unwrap().cuts[0].clone();
    let o = PlacementOverride { transform: Some(Transform3D { pos: [f32::INFINITY, 0.0, 0.0], ..Default::default() }), ..Default::default() };
    c.end.placements.insert("pl_subject".into(), o);
    assert!(apply(&s, Diff::UpsertCut { cut: c }).is_err(), "non-finite override transform");

    let mut a = s.library["ENV-BOX"].clone();
    a.material_slots.insert("Paint".into(), "#GG0000".into());
    assert!(apply(&s, Diff::ImportAsset { asset: a.clone() }).is_err(), "invalid # colour");
    a.material_slots.insert("Paint".into(), "textures/paint.png".into());
    assert!(apply(&s, Diff::ImportAsset { asset: a }).is_ok(), "texture paths stay allowed");
}

#[test]
fn editing_a_placement_in_place_is_free_for_the_resource_policy() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let mut p = s.active_scene().unwrap().placements["pl_subject"].clone();
    p.transform.pos[0] += 1.0;
    // A snapshot at the emergency level blocks anything with a memory estimate.
    let snap = ResourceSnapshot { pressure_level: PressureLevel::Emergency, ..Default::default() };
    assert!(ResourcePolicy::can_accept_diff(&s, &Diff::UpsertPlacement { scene_id: sid.clone(), placement: p.clone() }, &snap).is_ok());
    p.id = "pl_new".into();
    assert!(ResourcePolicy::can_accept_diff(&s, &Diff::UpsertPlacement { scene_id: sid, placement: p }, &snap).is_err(), "a new instance is charged");
}

#[test]
fn re_importing_the_same_asset_content_is_not_charged_again() {
    let s = loaded();
    let mut a = s.library["CHAR-STUDENT-A"].clone();
    a.name = "renamed".into();
    // RAM nearly full: any real allocation would cross the headroom.
    let snap = ResourceSnapshot { ram_total_mb: 1000, ram_available_mb: 160, ..Default::default() };
    a.memory_estimate.geometry_bytes = 500 * 1024 * 1024;
    a.content_hash = s.library["CHAR-STUDENT-A"].content_hash.clone();
    assert!(ResourcePolicy::can_accept_diff(&s, &Diff::ImportAsset { asset: a.clone() }, &snap).is_ok(), "same content, same id");
    a.content_hash = "different".into();
    assert!(ResourcePolicy::can_accept_diff(&s, &Diff::ImportAsset { asset: a }, &snap).is_err(), "new content is charged");
}
