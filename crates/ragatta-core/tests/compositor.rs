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

    let mut c = s.active_scene().unwrap().cuts[0].clone();
    c.start.placements.entry("pl_subject".into()).or_default().anim_time_sec = Some(f32::INFINITY);
    assert!(apply(&s, Diff::UpsertCut { cut: c }).is_err(), "non-finite anchor animation sample");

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

fn grp(id: &str, t: Transform3D) -> GroupDef {
    GroupDef { id: id.into(), name: id.into(), transform: t, visible: true, pose_variation: None }
}

fn near(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4), "{a:?} != {b:?}");
}

#[test]
fn example_scene_loads_with_its_window_wall_group() {
    let s = loaded();
    let scene = s.active_scene().unwrap();
    assert_eq!(scene.groups["grp_window_wall"].name, "Window wall");
    assert_eq!(scene.placements.values().filter(|p| p.group.as_deref() == Some("grp_window_wall")).count(), 4);
}

#[test]
fn group_transform_composes_into_world_and_effective_placements() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let t = Transform3D { pos: [10.0, 0.0, 0.0], rot: [0.0, 0.0, std::f32::consts::FRAC_PI_2], scale: [1.0; 3] };
    let s = apply(&s, Diff::UpsertGroup { scene_id: sid.clone(), group: grp("g", t) }).unwrap();
    let mut p = s.active_scene().unwrap().placements["pl_subject"].clone();
    p.id = "pl_m".into();
    p.group = Some("g".into());
    p.transform = Transform3D { pos: [1.0, 0.0, 0.0], ..Default::default() };
    let s = apply(&s, Diff::UpsertPlacement { scene_id: sid.clone(), placement: p }).unwrap();
    // Rotating +x by 90 degrees about z gives +y, then the group offset.
    near(s.active_scene().unwrap().world_transform("pl_m").unwrap().pos, [10.0, 1.0, 0.0]);
    let eff = s.effective_placements().into_iter().find(|p| p.id == "pl_m").unwrap();
    near(eff.transform.pos, [10.0, 1.0, 0.0]);
    near(eff.transform.rot, [0.0, 0.0, std::f32::consts::FRAC_PI_2]);
    // Moving the group moves the member; the local transform is untouched.
    let moved = apply(&s, Diff::UpsertGroup { scene_id: sid, group: grp("g", Transform3D { pos: [0.0, 0.0, 5.0], ..Default::default() }) }).unwrap();
    near(moved.effective_placements().into_iter().find(|p| p.id == "pl_m").unwrap().transform.pos, [1.0, 0.0, 5.0]);
    assert_eq!(moved.active_scene().unwrap().placements["pl_m"].transform.pos, [1.0, 0.0, 0.0]);
}

#[test]
fn grouping_and_ungrouping_keep_the_world_transform() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let world = |s: &AppState| s.active_scene().unwrap().world_transform("pl_subject").unwrap();
    let before = world(&s);
    let t = Transform3D { pos: [2.0, 1.0, -3.0], rot: [0.3, -0.5, 0.9], scale: [2.0, 2.0, 2.0] };
    let s = apply(&s, Diff::UpsertGroup { scene_id: sid.clone(), group: grp("g", t) }).unwrap();
    let s = apply(&s, Diff::SetPlacementGroup { scene_id: sid.clone(), placement_id: "pl_subject".into(), group_id: Some("g".into()) }).unwrap();
    let w = world(&s);
    near(w.pos, before.pos);
    near(w.rot, before.rot);
    near(w.scale, before.scale);
    assert_ne!(s.active_scene().unwrap().placements["pl_subject"].transform, before, "the local transform changed");
    let s = apply(&s, Diff::RemoveGroup { scene_id: sid.clone(), group_id: "g".into(), delete_members: false }).unwrap();
    let scene = s.active_scene().unwrap();
    assert!(!scene.groups.contains_key("g") && scene.placements["pl_subject"].group.is_none());
    near(scene.placements["pl_subject"].transform.pos, before.pos);
    assert!(matches!(apply(&s, Diff::RemoveGroup { scene_id: sid, group_id: "g".into(), delete_members: true }), Err(ReconcileError::UnknownGroup(_))));
}

#[test]
fn removing_a_group_with_contents_deletes_the_members() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let (s, fx) = reconcile(&s, Diff::RemoveGroup { scene_id: sid, group_id: "grp_window_wall".into(), delete_members: true }).unwrap();
    assert_eq!(s.active_scene().unwrap().placements.len(), 11);
    assert_eq!(fx.iter().filter(|e| matches!(e, SideEffect::DespawnPlacement { .. })).count(), 4);
    assert!(s.active_scene().unwrap().groups.is_empty());
}

#[test]
fn groups_validate_membership_and_transform() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let flat = Transform3D { scale: [1.0, 0.0, 1.0], ..Default::default() };
    assert!(apply(&s, Diff::UpsertGroup { scene_id: sid.clone(), group: grp("g", flat) }).is_err());
    let nan = Transform3D { pos: [f32::NAN, 0.0, 0.0], ..Default::default() };
    assert!(apply(&s, Diff::UpsertGroup { scene_id: sid.clone(), group: grp("g", nan) }).is_err());
    assert!(matches!(
        apply(&s, Diff::SetPlacementGroup { scene_id: sid.clone(), placement_id: "pl_subject".into(), group_id: Some("nope".into()) }),
        Err(ReconcileError::UnknownGroup(_))
    ));
    let mut p = s.active_scene().unwrap().placements["pl_subject"].clone();
    p.group = Some("nope".into());
    assert!(matches!(apply(&s, Diff::UpsertPlacement { scene_id: sid.clone(), placement: p.clone() }), Err(ReconcileError::UnknownGroup(_))));
    assert!(matches!(apply(&s, Diff::AddPlacement { scene_id: sid, placement: Placement { id: "pl_z".into(), ..p } }), Err(ReconcileError::UnknownGroup(_))));
    let mut scene = s.active_scene().unwrap().clone();
    scene.placements.get_mut("pl_subject").unwrap().group = Some("nope".into());
    assert!(matches!(apply(&s, Diff::LoadScene { scene }), Err(ReconcileError::UnknownGroup(_))));
}

#[test]
fn state_at_renders_group_members_in_world_space() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let s = apply(&s, Diff::UpsertGroup { scene_id: sid, group: grp("grp_window_wall", Transform3D { pos: [0.0, 0.0, 7.0], ..Default::default() }) }).unwrap();
    let cut = s.active_scene().unwrap().cuts[0].id.clone();
    let f = state_at(&s, &cut, 0).unwrap();
    let local = f.active_scene().unwrap().placements["pl_wall_sill"].transform.pos;
    let world = f.effective_placements().into_iter().find(|p| p.id == "pl_wall_sill").unwrap().transform.pos;
    near(world, [local[0], local[1], local[2] + 7.0]);
}

#[test]
fn a_hidden_group_hides_its_members() {
    let base = loaded();
    let mut scene = base.active_scene().unwrap().clone();
    scene.cuts.clear();
    scene.selected_cut_id = None;
    let s = apply(&base, Diff::LoadScene { scene }).unwrap();
    let sid = s.active_scene_id.clone().unwrap();
    let mut g = s.active_scene().unwrap().groups["grp_window_wall"].clone();
    g.visible = false;
    let s = apply(&s, Diff::UpsertGroup { scene_id: sid, group: g }).unwrap();
    let eff = s.effective_placements();
    assert!(eff.iter().filter(|p| p.group.is_some()).all(|p| !p.visible));
    assert!(eff.iter().filter(|p| p.group.is_none()).all(|p| p.visible));
}

/// Where the rotation of `t` sends the three unit axes: two rotations are the same one iff these match
/// (Euler triplets are not unique, e.g. at gimbal lock).
fn axes(t: &Transform3D) -> [[f32; 3]; 3] {
    let probe = |i: usize| {
        let mut pos = [0.0; 3];
        pos[i] = 1.0;
        let unit = Transform3D { rot: t.rot, ..Default::default() };
        unit.compose(&Transform3D { pos, ..Default::default() }).pos
    };
    [probe(0), probe(1), probe(2)]
}

/// Position and scale to 1e-4; orientation to 1e-3 (0.06 degrees): within ~5e-4 rad of gimbal lock `euler()` folds
/// the third angle into the first, which costs a little precision by design.
fn same_transform(a: &Transform3D, b: &Transform3D) {
    near(a.pos, b.pos);
    near(a.scale, b.scale);
    for (x, y) in axes(a).iter().zip(axes(b)) {
        assert!(x.iter().zip(y).all(|(p, q)| (p - q).abs() < 1e-3), "{x:?} != {y:?}");
    }
}

#[test]
fn compose_and_local_of_are_inverse_over_many_rotations_and_scales() {
    use std::f32::consts::{FRAC_PI_2, PI};
    // Includes gimbal lock (y = +-90 degrees) and the +-180 degree wrap.
    let angles = [0.0, 0.4, -0.7, FRAC_PI_2, -FRAC_PI_2, 2.5, PI, -PI + 0.01];
    let scales = [[1.0; 3], [2.0, 2.0, 2.0], [0.5, 1.0, 3.0], [-1.0, 1.0, 1.0]];
    let mut checked = 0;
    for &x in &angles {
        for &y in &angles {
            for &z in &[0.0, 1.1, -2.2] {
                for s in scales {
                    let group = Transform3D { pos: [3.0, -1.0, 2.0], rot: [x, y, z], scale: s };
                    let world = Transform3D { pos: [-4.0, 2.5, 0.5], rot: [z, x, y], scale: [1.5, 1.5, 1.5] };
                    let local = group.local_of(&world);
                    same_transform(&group.compose(&local), &world);
                    // And the other way: world -> local -> world from a local transform.
                    let child = Transform3D { pos: [1.0, 2.0, 3.0], rot: [y, z, x], scale: [1.0; 3] };
                    same_transform(&group.local_of(&group.compose(&child)), &child);
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(checked, 8 * 8 * 3 * 4);
}

#[test]
fn grouping_a_placement_at_gimbal_lock_keeps_its_orientation() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let mut p = s.active_scene().unwrap().placements["pl_subject"].clone();
    p.transform.rot = [0.3, std::f32::consts::FRAC_PI_2, -0.8];
    let s = apply(&s, Diff::UpsertPlacement { scene_id: sid.clone(), placement: p }).unwrap();
    let before = s.active_scene().unwrap().world_transform("pl_subject").unwrap();
    let g = Transform3D { pos: [1.0, 2.0, 3.0], rot: [0.9, -0.2, 0.4], scale: [2.0, 2.0, 2.0] };
    let s = apply(&s, Diff::UpsertGroup { scene_id: sid.clone(), group: grp("g", g) }).unwrap();
    let s = apply(&s, Diff::SetPlacementGroup { scene_id: sid, placement_id: "pl_subject".into(), group_id: Some("g".into()) }).unwrap();
    same_transform(&s.active_scene().unwrap().world_transform("pl_subject").unwrap(), &before);
}

#[test]
fn near_zero_group_scale_is_rejected() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let g = Transform3D { scale: [1e-40, 1.0, 1.0], ..Default::default() };
    assert!(matches!(apply(&s, Diff::UpsertGroup { scene_id: sid, group: grp("tiny", g) }), Err(ReconcileError::Invalid(_))));
}

#[test]
fn grouping_keeps_a_cut_anchor_override_in_the_same_place() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    // The active cut's start anchor overrides pl_subject's transform; the override is group-local like the placement.
    let mut cut = s.active_scene().unwrap().cuts[0].clone();
    let target = Transform3D { pos: [4.0, 0.0, -2.0], ..Default::default() };
    cut.start.placements.entry("pl_subject".into()).or_default().transform = Some(target.clone());
    let s = apply(&s, Diff::UpsertCut { cut: cut.clone() }).unwrap();
    let s = apply(&s, Diff::SwitchCut { cut_id: cut.id.clone(), anchor: CutAnchorMode::Start, hard_cut: true }).unwrap();
    let world = |s: &AppState| s.effective_placements().into_iter().find(|p| p.id == "pl_subject").unwrap().transform;
    let before = world(&s);
    let g = Transform3D { pos: [1.0, 2.0, 3.0], rot: [0.0, 0.7, 0.0], scale: [2.0, 2.0, 2.0] };
    let s = apply(&s, Diff::UpsertGroup { scene_id: sid.clone(), group: grp("g", g) }).unwrap();
    let s = apply(&s, Diff::SetPlacementGroup { scene_id: sid.clone(), placement_id: "pl_subject".into(), group_id: Some("g".into()) }).unwrap();
    same_transform(&world(&s), &before);
    let s = apply(&s, Diff::SetPlacementGroup { scene_id: sid, placement_id: "pl_subject".into(), group_id: None }).unwrap();
    same_transform(&world(&s), &before);
}

#[test]
fn a_non_finite_cut_override_rebase_rejects_the_whole_move() {
    let mut s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let scene = s.scenes.get_mut(&sid).unwrap();
    let cut = scene.cuts.first_mut().expect("the example scene has a cut");
    let huge = Transform3D { pos: [1e35, 0.0, 0.0], ..Default::default() };
    cut.start.placements.insert("pl_subject".into(), ragatta_core::PlacementOverride { transform: Some(huge), ..Default::default() });
    // Dividing by a 1e-6 group scale pushes the override past f32::MAX.
    let tiny = Transform3D { scale: [1e-6; 3], ..Default::default() };
    let s = apply(&s, Diff::UpsertGroup { scene_id: sid.clone(), group: grp("g", tiny) }).unwrap();
    let r = apply(&s, Diff::SetPlacementGroup { scene_id: sid, placement_id: "pl_subject".into(), group_id: Some("g".into()) });
    assert!(matches!(r, Err(ReconcileError::Invalid(_))), "{r:?}");
}

#[test]
fn near_gimbal_rotation_survives_a_round_trip_through_a_group() {
    let t = Transform3D { rot: [0.0, 89.8_f32.to_radians(), 30.0_f32.to_radians()], ..Default::default() };
    let g = Transform3D { pos: [1.0, -2.0, 0.5], rot: [0.2, -0.4, 0.7], scale: [2.0, 2.0, 2.0] };
    same_transform(&g.compose(&g.local_of(&t)), &t);
}

#[test]
fn rotations_at_the_poles_survive_a_round_trip_through_a_group() {
    let g = Transform3D { pos: [1.0, -2.0, 0.5], rot: [0.2, -0.4, 0.7], scale: [2.0, 2.0, 2.0] };
    for deg in [89.9999_f32, -89.9999, 89.99, -89.99, 90.0, -90.0] {
        let t = Transform3D { rot: [0.3, deg.to_radians(), 0.5], ..Default::default() };
        same_transform(&g.compose(&g.local_of(&t)), &t);
    }
}
