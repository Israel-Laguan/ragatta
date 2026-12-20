//! T-045: the editing panels driven headless with egui_kittest (no window, no GPU): click through the real widgets,
//! then check the `AppState` the bus ended up with.

use bevy_egui::egui;
use egui_kittest::{Harness, kittest::Queryable};
use ragatta_app::{cuts::CutsPanel, photo::PhotoPanel, scene::ScenePanel, viewport::LiveScene};
use ragatta_core::{AppState, Diff, load_library_file, load_scene_file, reconcile};
use std::path::Path;

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// The library plus the example classroom scene, loaded and ready for edits.
fn live() -> LiveScene {
    let mut s = AppState::default();
    for a in load_library_file(&root().join("assets/library.json")).unwrap() {
        s = reconcile(&s, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let scene = load_scene_file(&root().join("docs/schemas/scene-manifest.example.json")).unwrap();
    s = reconcile(&s, Diff::LoadScene { scene }).unwrap().0;
    let mut live = LiveScene::new(s);
    live.finish_loading();
    live
}

type World = (ScenePanel, LiveScene);

fn outliner() -> Harness<'static, World> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(420.0, 700.0))
        .build_ui_state(|ui, (panel, live): &mut World| panel.outliner_ui(ui, live), (ScenePanel::default(), live()));
    h.run();
    h
}

fn placements(h: &Harness<'_, World>) -> usize {
    h.state().1.state.active_scene().unwrap().placements.len()
}

#[test]
fn outliner_lists_every_placement_and_light() {
    let h = outliner();
    assert!(h.query_by_label_contains("Placements (15)").is_some());
    let s = h.state().1.state.active_scene().unwrap();
    for id in s.placements.keys().chain(s.lights.keys()) {
        assert!(h.query_all_by_label_contains(id).next().is_some(), "{id} has a row");
    }
}

#[test]
fn selecting_a_placement_and_removing_it_is_one_undoable_edit() {
    let mut h = outliner();
    h.get_by_label_contains("pl_observer_bench").click();
    h.run();
    h.get_by_label("Delete").click();
    h.run();
    assert_eq!(placements(&h), 14);
    assert!(h.query_by_label_contains("pl_observer_bench").is_none());
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    h.run();
    assert_eq!(placements(&h), 15);
}

#[test]
fn clone_adds_a_placement_and_selects_it() {
    let mut h = outliner();
    h.get_by_label_contains("pl_subject_desk_top").click();
    h.run();
    h.get_by_label("Clone").click();
    h.run();
    assert_eq!(placements(&h), 16);
    assert!(h.state().0.has_selection());
}

/// An outliner whose frame also runs the Ctrl+D shortcut, as `dock_ui` does.
fn outliner_with_shortcuts() -> Harness<'static, World> {
    let mut h = Harness::builder().with_size(egui::vec2(420.0, 700.0)).build_ui_state(
        |ui, (panel, live): &mut World| {
            panel.outliner_ui(ui, live);
            panel.shortcuts(ui.ctx(), live);
        },
        (ScenePanel::default(), live()),
    );
    h.run();
    h
}

#[test]
fn emergency_blocks_clone_and_its_shortcut_but_allows_deleting() {
    use egui_kittest::kittest::NodeT;
    let mut h = outliner_with_shortcuts();
    h.get_by_label_contains("pl_subject_desk_top").click();
    h.state_mut().1.resources.pressure_level = ragatta_core::PressureLevel::Emergency;
    h.run();
    let clone = h.get_by_label("Clone");
    assert!(clone.accesskit_node().is_disabled());
    clone.hover();
    h.run_steps(45);
    h.get_by_label_contains("Emergency pressure");
    h.key_combination_modifiers(egui::Modifiers::COMMAND, &[egui::Key::D]);
    h.run();
    assert_eq!(placements(&h), 15);
    h.get_by_label("Delete").click();
    h.run();
    assert_eq!(placements(&h), 14);
}

#[test]
fn ctrl_d_clones_the_selection_as_one_undo_step() {
    let mut h = outliner_with_shortcuts();
    h.get_by_label_contains("pl_subject_desk_top").click();
    h.run();
    h.key_combination_modifiers(egui::Modifiers::COMMAND, &[egui::Key::D]);
    h.run();
    assert_eq!(placements(&h), 16);
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    assert_eq!(placements(&h), 15, "one undo reverts the clone");
}

#[test]
fn ctrl_d_after_a_scene_swap_in_the_same_frame_clones_nothing() {
    let mut h = outliner_with_shortcuts();
    h.get_by_label_contains("pl_subject_desk_top").click();
    h.run();
    let scene = load_scene_file(&root().join("docs/schemas/scene-manifest.example.json")).unwrap();
    let (panel, live) = h.state_mut();
    live.dispatch(Diff::LoadScene { scene }).unwrap();
    live.finish_loading();
    panel.clone_selected(live); // the shortcut runs before the outliner has pruned the old selection
    assert_eq!(live.state.active_scene().unwrap().placements.len(), 15);
}

#[test]
fn ctrl_d_does_nothing_while_loading_or_without_a_selection() {
    let mut h = outliner_with_shortcuts();
    h.key_combination_modifiers(egui::Modifiers::COMMAND, &[egui::Key::D]);
    h.run();
    assert_eq!(placements(&h), 15, "nothing selected");
    h.get_by_label_contains("pl_subject_desk_top").click();
    h.run();
    h.state_mut().1.set_status(ragatta_core::OperationKind::SceneLoad, ragatta_core::OperationStatus::InProgress { progress: 0.0 });
    h.key_combination_modifiers(egui::Modifiers::COMMAND, &[egui::Key::D]);
    h.run();
    assert_eq!(placements(&h), 15, "edits wait for the load");
}

#[test]
fn viewport_toggles_default_on_and_flip_from_the_hud() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(600.0, 300.0))
        .build_ui_state(|ui, hud: &mut ragatta_app::hud::Hud| ragatta_app::hud::draw(ui, ui.max_rect(), hud), ragatta_app::hud::Hud::default());
    h.run();
    assert!(h.state().axes && h.state().grid && h.state().blur);
    for label in ["Axes", "Grid", "Loader blur"] {
        h.get_by_label(label).click();
        h.run();
    }
    assert!(!h.state().axes && !h.state().grid && !h.state().blur);
}

#[test]
fn add_light_puts_a_new_light_in_the_scene() {
    let mut h = outliner();
    let before = h.state().1.state.active_scene().unwrap().lights.len();
    h.get_by_label("Add light").click();
    h.run();
    assert_eq!(h.state().1.state.active_scene().unwrap().lights.len(), before + 1);
}

#[test]
fn a_loading_scene_blocks_edits() {
    let mut h = outliner();
    let before = h.state().1.state.active_scene().unwrap().lights.len();
    h.state_mut().1.set_status(ragatta_core::OperationKind::SceneLoad, ragatta_core::OperationStatus::InProgress { progress: 0.0 });
    h.run();
    h.get_by_label("Add light").click();
    h.run();
    assert_eq!(h.state().1.state.active_scene().unwrap().lights.len(), before);
}

#[test]
fn inspector_apply_sends_the_edited_placement_through_the_bus() {
    let mut h = Harness::builder().with_size(egui::vec2(420.0, 700.0)).build_ui_state(
        |ui, (panel, live): &mut World| {
            panel.outliner_ui(ui, live);
            ui.separator();
            panel.inspector_ui(ui, live);
        },
        (ScenePanel::default(), live()),
    );
    h.run();
    h.get_by_label_contains("pl_subject_desk_top").click();
    h.run();
    // Nothing edited yet: Apply is disabled, so clicking it changes nothing and records no history step.
    let untouched = h.state().1.state.clone();
    h.get_by_label("Apply").click();
    h.run();
    assert_eq!(h.state().1.state, untouched);
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    assert_eq!(h.state().1.state, untouched, "nothing to undo");
    let name = h.get_all_by_role(egui::accesskit::Role::TextInput).next().unwrap();
    name.focus();
    h.run();
    h.get_all_by_role(egui::accesskit::Role::TextInput).next().unwrap().type_text("!");
    h.run();
    h.get_by_label("Apply").click();
    h.run();
    assert!(h.state().1.state.active_scene().unwrap().placements["pl_subject_desk_top"].name.ends_with('!'));
}

#[test]
fn cuts_panel_adds_a_cut() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(700.0, 400.0))
        .build_ui_state(|ui, (panel, live): &mut (CutsPanel, LiveScene)| panel.ui(ui, live), (CutsPanel::default(), live()));
    h.run();
    let before = h.state().1.state.active_scene().unwrap().cuts.len();
    h.get_by_label("Add cut").click();
    h.run();
    assert_eq!(h.state().1.state.active_scene().unwrap().cuts.len(), before + 1);
}

#[test]
fn cuts_panel_duplicates_the_selected_cut() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(700.0, 400.0))
        .build_ui_state(|ui, (panel, live): &mut (CutsPanel, LiveScene)| panel.ui(ui, live), (CutsPanel::default(), live()));
    h.run();
    assert!(h.query_by_label("Duplicate cut").is_none(), "nothing selected yet");
    h.get_by_label("Add cut").click(); // adds and selects the new cut
    h.run();
    let added = h.state().1.state.active_scene().unwrap().cuts.iter().max_by_key(|c| c.order).unwrap().clone();
    h.get_by_label("Duplicate cut").click();
    h.run();
    let cuts = &h.state().1.state.active_scene().unwrap().cuts;
    let copy = cuts.iter().find(|c| c.id == format!("{}_1", added.id)).expect("the copy gets the first free id");
    assert_eq!((copy.order, &copy.start, &copy.beats), (added.order + 1, &added.start, &added.beats));
}

#[test]
fn photo_panel_draws_its_capture_controls() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(700.0, 400.0))
        .build_ui_state(|ui, (panel, live): &mut (PhotoPanel, LiveScene)| panel.ui(ui, live), (PhotoPanel::default(), live()));
    h.run();
    assert!(h.query_by_label("Capture photo").is_some());
}

fn both() -> Harness<'static, World> {
    let mut h = Harness::builder().with_size(egui::vec2(480.0, 900.0)).build_ui_state(
        |ui, (panel, live): &mut World| {
            panel.outliner_ui(ui, live);
            ui.separator();
            panel.inspector_ui(ui, live);
        },
        (ScenePanel::default(), live()),
    );
    h.run();
    h
}

fn row<'a>(h: &'a Harness<'_, World>, id: &str) -> egui_kittest::Node<'a> {
    // Placements and groups read "name  ·  id"; lights read "id  ·  kind". Leaked: the query borrows its text.
    let text: &'static str = Box::leak(format!("·  {id}").into_boxed_str());
    h.query_by_label_contains(text).unwrap_or_else(|| h.get_by_label_contains(Box::leak(format!("{id}  ·").into_boxed_str())))
}

fn scene(h: &Harness<'_, World>) -> ragatta_core::SceneDoc {
    h.state().1.state.active_scene().unwrap().clone()
}

fn pick(h: &mut Harness<'_, World>, ids: &[&str]) {
    for (i, id) in ids.iter().enumerate() {
        let m = if i == 0 { egui::Modifiers::NONE } else { egui::Modifiers::CTRL };
        row(h, id).click_modifiers(m);
        h.run();
    }
}

#[test]
fn ctrl_click_multi_selects_and_delete_is_one_undo_step() {
    let mut h = both();
    pick(&mut h, &["pl_subject_desk_top", "pl_observer_desk_top"]);
    assert!(h.query_by_label("2 items selected").is_some());
    h.get_by_label("Delete").click();
    h.run();
    assert_eq!(placements(&h), 13);
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    h.run();
    assert_eq!(placements(&h), 15, "one undo brings both back");
}

#[test]
fn shift_click_selects_the_range_between_two_rows() {
    let mut h = both();
    row(&h, "pl_observer_bench").click();
    h.run();
    row(&h, "pl_subject_bench").click_modifiers(egui::Modifiers::SHIFT);
    h.run();
    let n = h.state().0.selection_len();
    // Ungrouped rows in id order: observer, observer_bench, observer_desk_side_l, _side_r, _top, room, subject, subject_bench.
    // The range starts at observer_bench and ends at subject_bench: 7 rows.
    assert_eq!(n, 7);
}

#[test]
fn group_ungroup_round_trip_keeps_world_positions() {
    let mut h = both();
    let before = scene(&h).world_transform("pl_subject_desk_top").unwrap();
    pick(&mut h, &["pl_subject_desk_top", "pl_subject_bench"]);
    h.get_by_label("Group").click();
    h.run();
    let s = scene(&h);
    assert!(s.groups.contains_key("grp_1") && s.placements["pl_subject_desk_top"].group.as_deref() == Some("grp_1"));
    let w = s.world_transform("pl_subject_desk_top").unwrap();
    assert!((0..3).all(|i| (w.pos[i] - before.pos[i]).abs() < 1e-4), "grouping keeps the world position");
    // The new group is selected; Ungroup dissolves it.
    h.get_by_label("Ungroup").click();
    h.run();
    let s = scene(&h);
    assert!(!s.groups.contains_key("grp_1") && s.placements["pl_subject_desk_top"].group.is_none());
}

#[test]
fn deleting_a_group_asks_what_to_do_with_its_contents() {
    // Ungroup: the four wall pieces stay.
    let mut h = both();
    row(&h, "grp_window_wall").click();
    h.run();
    h.get_by_label("Delete").click();
    h.run();
    assert_eq!(placements(&h), 15, "nothing is deleted until the question is answered");
    h.get_by_label("Ungroup, keep contents").click();
    h.run();
    assert_eq!((placements(&h), scene(&h).groups.len()), (15, 0));
    // With contents: they go too, as one undo step.
    let mut h = both();
    row(&h, "grp_window_wall").click();
    h.run();
    h.get_by_label("Delete").click();
    h.run();
    h.get_by_label("Delete with contents").click();
    h.run();
    assert_eq!(placements(&h), 11);
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    h.run();
    assert_eq!((placements(&h), scene(&h).groups.len()), (15, 1));
    // Cancel changes nothing.
    let mut h = both();
    row(&h, "grp_window_wall").click();
    h.run();
    h.get_by_label("Delete").click();
    h.run();
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!((placements(&h), scene(&h).groups.len()), (15, 1));
}

#[test]
fn clone_of_several_placements_is_one_batch() {
    let mut h = both();
    pick(&mut h, &["pl_subject_desk_top", "pl_observer_desk_top"]);
    h.get_by_label("Clone").click();
    h.run();
    assert_eq!(placements(&h), 17);
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    h.run();
    assert_eq!(placements(&h), 15);
}

#[test]
fn multi_inspector_shows_mixed_and_sets_a_field_on_every_selected_placement() {
    let mut h = both();
    pick(&mut h, &["pl_subject_desk_top", "pl_observer_desk_top"]);
    assert!(h.query_all_by_value("mixed").count() > 0, "differing positions show as mixed");
    // The desks have the same scale, so Scale shows a value; Visible is shared too. Set x position on both.
    let drag = h.get_all_by_role(egui::accesskit::Role::SpinButton).next().unwrap();
    drag.focus();
    h.run();
    h.get_all_by_role(egui::accesskit::Role::SpinButton).next().unwrap().type_text("2.5");
    h.key_press(egui::Key::Enter);
    h.run();
    h.state_mut().0.set_move_by([0., 1., 0.]);
    h.get_by_label("Apply to all").click();
    h.run();
    h.run();
    assert_eq!(h.state().0.move_by(), [0., 1., 0.]);
    assert!(h.query_by_label("Apply to all").is_some());
    let s = scene(&h);
    assert_eq!((s.placements["pl_subject_desk_top"].transform.pos[0], s.placements["pl_observer_desk_top"].transform.pos[0]), (2.5, 2.5));
    // Untouched fields stay per placement.
    assert_ne!(s.placements["pl_subject_desk_top"].transform.pos[2], s.placements["pl_observer_desk_top"].transform.pos[2]);
}

#[test]
fn move_by_offsets_every_selected_placement() {
    let mut h = both();
    let before = scene(&h);
    pick(&mut h, &["pl_subject_desk_top", "pl_observer_desk_top"]);
    h.state_mut().0.set_move_by([0.0, 1.0, 0.0]);
    h.run();
    h.get_by_label("Move").click();
    h.run();
    let s = scene(&h);
    for id in ["pl_subject_desk_top", "pl_observer_desk_top"] {
        assert!((s.placements[id].transform.pos[1] - before.placements[id].transform.pos[1] - 1.0).abs() < 1e-4);
    }
}

#[test]
fn a_selected_group_edits_its_own_transform() {
    let mut h = both();
    row(&h, "grp_window_wall").click();
    h.run();
    assert!(h.query_by_label("Group grp_window_wall").is_some());
    let first = h.get_all_by_role(egui::accesskit::Role::SpinButton).next().unwrap();
    first.focus();
    h.run();
    h.get_all_by_role(egui::accesskit::Role::SpinButton).next().unwrap().type_text("3");
    h.key_press(egui::Key::Enter);
    h.run();
    h.get_by_label("Apply").click();
    h.run();
    assert_eq!(scene(&h).groups["grp_window_wall"].transform.pos[0], 3.0);
}

fn type_into(h: &mut Harness<'_, World>, index: usize, text: &str) {
    let node = h.get_all_by_role(egui::accesskit::Role::SpinButton).nth(index).unwrap();
    node.focus();
    h.run();
    h.get_all_by_role(egui::accesskit::Role::SpinButton).nth(index).unwrap().type_text(text);
    h.key_press(egui::Key::Enter);
    h.run();
}

const DESKS: [&str; 2] = ["pl_subject_desk_top", "pl_observer_desk_top"];

/// The two desks in a group at (10, 0, 0) rotated 90 degrees about z, nothing selected.
fn desks_in_rotated_group() -> Harness<'static, World> {
    let mut h = both();
    let sid = scene(&h).id;
    let t = ragatta_core::Transform3D { pos: [10.0, 0.0, 0.0], rot: [0.0, 0.0, std::f32::consts::FRAC_PI_2], scale: [1.0; 3] };
    let live = &mut h.state_mut().1;
    live.dispatch(Diff::UpsertGroup {
        scene_id: sid.clone(),
        group: ragatta_core::GroupDef { id: "g".into(), name: "g".into(), transform: t, visible: true, pose_variation: None },
    })
    .unwrap();
    for id in DESKS {
        live.dispatch(Diff::SetPlacementGroup { scene_id: sid.clone(), placement_id: id.into(), group_id: Some("g".into()) }).unwrap();
    }
    h.run();
    h
}

#[test]
fn move_by_is_a_world_offset_even_for_members_of_a_rotated_group() {
    let mut h = desks_in_rotated_group();
    let before: Vec<_> = DESKS.iter().map(|id| scene(&h).world_transform(id).unwrap()).collect();
    pick(&mut h, &DESKS);
    h.state_mut().0.set_move_by([0.0, 0.0, 1.5]);
    h.run();
    h.get_by_label("Move").click();
    h.run();
    let s = scene(&h);
    for (id, b) in DESKS.iter().zip(&before) {
        let w = s.world_transform(id).unwrap();
        assert!((w.pos[2] - b.pos[2] - 1.5).abs() < 1e-4, "{id}: z {:?} -> {:?}", b.pos, w.pos);
        assert!((w.pos[0] - b.pos[0]).abs() < 1e-4 && (w.pos[1] - b.pos[1]).abs() < 1e-4, "{id}: moved sideways");
        assert!((0..3).all(|i| (w.rot[i] - b.rot[i]).abs() < 1e-4), "{id}: orientation changed");
        assert_eq!(s.placements[*id].group.as_deref(), Some("g"), "still in the group");
    }
    // One undo step for both.
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    assert_eq!(scene(&h).world_transform(DESKS[0]).unwrap(), before[0]);
}

#[test]
fn move_by_is_a_world_offset_along_x_in_a_rotated_group_too() {
    let mut h = desks_in_rotated_group();
    let before = scene(&h).world_transform(DESKS[0]).unwrap();
    pick(&mut h, &DESKS);
    h.state_mut().0.set_move_by([2.0, 0.0, 0.0]);
    h.run();
    h.get_by_label("Move").click();
    h.run();
    let w = scene(&h).world_transform(DESKS[0]).unwrap();
    assert!((w.pos[0] - before.pos[0] - 2.0).abs() < 1e-4 && (w.pos[1] - before.pos[1]).abs() < 1e-4, "{:?} -> {:?}", before.pos, w.pos);
}

#[test]
fn the_delete_key_deletes_the_selection_as_one_undo_step() {
    let mut h = both();
    pick(&mut h, &DESKS);
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(placements(&h), 13);
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    assert_eq!(placements(&h), 15);
    // Nothing selected: the key does nothing.
    let mut h = both();
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(placements(&h), 15);
}

#[test]
fn deleting_a_mixed_selection_with_contents_removes_each_thing_once() {
    let mut h = both();
    let lights = scene(&h).lights.len();
    let light = scene(&h).lights.keys().next().unwrap().clone();
    // A group, one of its own members, an ungrouped placement and a light, all at once.
    pick(&mut h, &["grp_window_wall", "pl_wall_sill", "pl_subject_desk_top", &light]);
    h.get_by_label("Delete").click();
    h.run();
    h.get_by_label("Delete with contents").click();
    h.run();
    let s = scene(&h);
    assert!(h.query_by_label_contains("Error").is_none(), "no double-removal error");
    assert_eq!((s.placements.len(), s.groups.len(), s.lights.len()), (15 - 4 - 1, 0, lights - 1));
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    let s = scene(&h);
    assert_eq!((s.placements.len(), s.groups.len(), s.lights.len()), (15, 1, lights), "one undo restores everything");
}

#[test]
fn ungrouping_a_group_together_with_one_of_its_members_is_clean() {
    let mut h = both();
    pick(&mut h, &["grp_window_wall", "pl_wall_sill"]);
    h.get_by_label("Ungroup").click();
    h.run();
    let s = scene(&h);
    assert!(h.query_by_label_contains("Error").is_none());
    assert!(s.groups.is_empty() && s.placements.values().all(|p| p.group.is_none()));
    assert_eq!(s.placements.len(), 15);
}

#[test]
fn multi_edit_sets_rotation_scale_and_visibility_on_every_selected_placement() {
    let mut h = both();
    pick(&mut h, &DESKS);
    type_into(&mut h, 4, "90"); // rotation y, degrees
    type_into(&mut h, 6, "2"); // scale x
    h.get_all_by_role(egui::accesskit::Role::CheckBox).last().unwrap().click();
    h.run();
    h.get_by_label("Apply to all").click();
    h.run();
    let s = scene(&h);
    for id in DESKS {
        let p = &s.placements[id];
        assert!((p.transform.rot[1] - std::f32::consts::FRAC_PI_2).abs() < 1e-4, "{id} rot {:?}", p.transform.rot);
        assert_eq!(p.transform.scale[0], 2.0, "{id}");
        assert!(!p.visible, "{id}");
    }
    // Revert drops edits that were not applied.
    let mut h = both();
    pick(&mut h, &DESKS);
    type_into(&mut h, 6, "5");
    h.get_by_label("Revert").click();
    h.run();
    let untouched = h.state().1.state.clone();
    h.get_by_label("Apply to all").click(); // nothing left to apply
    h.run();
    assert_eq!(h.state().1.state, untouched);
}

#[test]
fn selection_drops_what_undo_removed() {
    let mut h = both();
    h.get_by_label("Add light").click();
    h.run();
    assert!(h.state().0.has_selection(), "the new light is selected");
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    h.run();
    assert!(!h.state().0.has_selection(), "its undo clears the selection instead of leaving a dangling one");
}

#[test]
fn the_delete_key_is_ignored_while_a_scene_loads() {
    let mut h = both();
    pick(&mut h, &DESKS);
    h.state_mut().1.set_status(ragatta_core::OperationKind::SceneLoad, ragatta_core::OperationStatus::InProgress { progress: 0.0 });
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(placements(&h), 15);
}

#[test]
fn the_delete_question_is_dropped_when_the_selection_changes() {
    let mut h = both();
    row(&h, "grp_window_wall").click();
    h.run();
    h.get_by_label("Delete").click();
    h.run();
    // Pick something else while the question is open: it must not delete that.
    row(&h, "pl_subject_desk_top").click();
    h.run();
    h.run();
    assert!(h.query_by_label("Delete with contents").is_none(), "the question went away");
    assert_eq!((placements(&h), scene(&h).groups.len()), (15, 1));
}

#[test]
fn apply_to_all_keeps_a_pending_move_by_offset() {
    let mut h = both();
    pick(&mut h, &DESKS);
    h.state_mut().0.set_move_by([0.0, 0.0, 2.0]);
    h.run();
    h.get_all_by_role(egui::accesskit::Role::CheckBox).last().unwrap().click(); // an edit to apply
    h.run();
    h.get_by_label("Apply to all").click();
    h.run();
    assert_eq!(h.state().0.move_by(), [0.0, 0.0, 2.0]);
}

#[test]
fn toggling_a_selected_groups_visibility_does_not_leave_a_stale_draft() {
    let mut h = both();
    row(&h, "grp_window_wall").click();
    h.run();
    h.get_all_by_role(egui::accesskit::Role::CheckBox).next().expect("the group's visible checkbox").click();
    h.run();
    assert!(!scene(&h).groups["grp_window_wall"].visible);
    // The draft follows; a stale one would make Apply restore the old value.
    h.get_by_label("Apply").click();
    h.run();
    assert!(!scene(&h).groups["grp_window_wall"].visible);
}

#[test]
fn opening_another_scene_drops_the_selection_and_its_draft() {
    let mut h = both();
    row(&h, "grp_window_wall").click();
    h.run();
    assert_eq!(h.state().0.selection_len(), 1);
    let mut other = scene(&h);
    other.id = "other_scene".into(); // same ids, different scene
    h.state_mut().1.dispatch(Diff::LoadScene { scene: other }).unwrap();
    h.run();
    h.run();
    assert_eq!(h.state().0.selection_len(), 0);
}

#[test]
fn reloading_the_same_scene_id_drops_the_selection() {
    let mut h = both();
    row(&h, "grp_window_wall").click();
    h.run();
    let same = scene(&h);
    h.state_mut().1.dispatch(Diff::LoadScene { scene: same }).unwrap();
    h.run();
    h.run();
    assert_eq!(h.state().0.selection_len(), 0);
}

#[test]
fn undo_refreshes_a_clean_group_draft() {
    let mut h = both();
    row(&h, "grp_window_wall").click();
    h.run();
    let before = scene(&h).groups["grp_window_wall"].clone();
    let mut g = before.clone();
    g.transform.pos[0] += 3.0;
    let sid = h.state().1.state.active_scene_id.clone().unwrap();
    h.state_mut().1.dispatch(Diff::UpsertGroup { scene_id: sid, group: g }).unwrap();
    h.run();
    h.run();
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    h.run();
    h.run();
    // The draft matches the scene again, so Apply is disabled (a stale draft would enable it).
    let before_state = h.state().1.state.clone();
    h.get_by_label("Apply").click();
    h.run();
    assert_eq!(h.state().1.state, before_state);
    assert_eq!(scene(&h).groups["grp_window_wall"], before);
}

#[test]
fn undo_after_applying_a_group_edit_leaves_a_clean_draft() {
    let mut h = both();
    row(&h, "grp_window_wall").click();
    h.run();
    let before = scene(&h).groups["grp_window_wall"].clone();
    // The Inspector's Visible box (the Outliner's, first in this harness, would commit at once).
    h.get_all_by_role(egui::accesskit::Role::CheckBox).last().unwrap().click();
    h.run();
    assert_eq!(scene(&h).groups["grp_window_wall"].visible, before.visible, "not applied yet");
    h.get_by_label("Apply").click();
    h.run();
    assert_ne!(scene(&h).groups["grp_window_wall"].visible, before.visible, "applied");
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    h.run();
    h.run();
    let state = h.state().1.state.clone();
    h.get_by_label("Apply").click(); // disabled when the draft is clean
    h.run();
    assert_eq!(h.state().1.state, state);
    assert_eq!(scene(&h).groups["grp_window_wall"], before);
}

#[test]
fn undoing_an_open_does_not_carry_a_draft_into_the_restored_scene() {
    let mut h = both();
    let a = scene(&h);
    row(&h, "grp_window_wall").click();
    h.run();
    let mut b = a.clone();
    b.id = "scene_b".into();
    h.state_mut().1.dispatch(Diff::LoadScene { scene: b }).unwrap();
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    h.run();
    h.run();
    assert_eq!(h.state().0.selection_len(), 0);
}

#[test]
fn frame_cut_anchor_update_keeps_viewport_camera_and_undo_redo_works() {
    let mut live_scene = live();
    let mut cut = live_scene.state.active_scene().unwrap().cuts.first().expect("example scene has a cut").clone();
    let original_end_cam = cut.end.camera.clone();
    let viewport_cam = ragatta_core::CameraDef { pos: [12.0, 4.0, -9.0], target: [0.0, 1.0, 0.0], focal_length_mm: 50.0, ..Default::default() };
    live_scene.state.active_camera = viewport_cam.clone();

    let framed_end_cam = ragatta_core::CameraDef { pos: [3.5, 1.6, 4.2], target: [0.0, 1.2, 0.0], focal_length_mm: 35.0, ..Default::default() };
    cut.end.camera = framed_end_cam.clone();
    let cut_id = cut.id.clone();

    let mut h = Harness::builder()
        .with_size(egui::vec2(700.0, 450.0))
        .build_ui_state(|ui, (panel, live): &mut (CutsPanel, LiveScene)| panel.ui(ui, live), (CutsPanel::default(), live_scene));
    h.run();

    h.state_mut().1.dispatch(Diff::UpsertCut { cut }).unwrap();
    h.run();
    // Updating the cut's end anchor camera must not move the live viewport camera.
    assert_eq!(h.state().1.state.active_camera, viewport_cam);

    // Switching to the cut's End anchor shows the newly framed camera.
    h.state_mut().1.dispatch(Diff::SwitchCut { cut_id: cut_id.clone(), anchor: ragatta_core::CutAnchorMode::End, hard_cut: true }).unwrap();
    h.run();
    assert_eq!(h.state().1.state.active_camera, framed_end_cam);

    // Undo SwitchCut, then undo UpsertCut: the cut's end camera reverts to its original value.
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    h.run();
    let reverted = h.state().1.state.active_scene().unwrap().cuts.iter().find(|c| c.id == cut_id).unwrap();
    assert_eq!(reverted.end.camera, original_end_cam);

    // Redo restores the framed end camera.
    h.state_mut().1.dispatch(Diff::Redo).unwrap();
    h.run();
    let redone = h.state().1.state.active_scene().unwrap().cuts.iter().find(|c| c.id == cut_id).unwrap();
    assert_eq!(redone.end.camera, framed_end_cam);
}

#[test]
fn bulk_cut_overrides_undo_and_redo_in_one_step_in_app() {
    let mut live_scene = live();
    let cut = live_scene.state.active_scene().unwrap().cuts.first().expect("example scene has a cut").clone();
    let cut_id = cut.id.clone();
    let mut ids = live_scene.state.active_scene().unwrap().placements.keys().filter(|id| !cut.end.placements.contains_key(*id)).cloned();
    let p1 = ids.next().unwrap();
    let p2 = ids.next().unwrap();

    let diffs = vec![
        Diff::SetCutOverride {
            cut_id: cut_id.clone(),
            anchor: ragatta_core::CutAnchorMode::End,
            placement_id: p1.clone(),
            ovr: Some(ragatta_core::PlacementOverride { visible: Some(false), ..Default::default() }),
        },
        Diff::SetCutOverride {
            cut_id: cut_id.clone(),
            anchor: ragatta_core::CutAnchorMode::End,
            placement_id: p2.clone(),
            ovr: Some(ragatta_core::PlacementOverride { visible: Some(false), ..Default::default() }),
        },
    ];
    live_scene.dispatch(Diff::Batch { diffs }).unwrap();
    let end_overrides = &live_scene.state.active_scene().unwrap().cuts.iter().find(|c| c.id == cut_id).unwrap().end.placements;
    assert_eq!(end_overrides.get(&p1).and_then(|o| o.visible), Some(false));
    assert_eq!(end_overrides.get(&p2).and_then(|o| o.visible), Some(false));

    // One undo reverts both overrides.
    live_scene.dispatch(Diff::Undo).unwrap();
    let end_overrides = &live_scene.state.active_scene().unwrap().cuts.iter().find(|c| c.id == cut_id).unwrap().end.placements;
    assert!(!end_overrides.contains_key(&p1));
    assert!(!end_overrides.contains_key(&p2));

    // One redo reapplies both overrides.
    live_scene.dispatch(Diff::Redo).unwrap();
    let end_overrides = &live_scene.state.active_scene().unwrap().cuts.iter().find(|c| c.id == cut_id).unwrap().end.placements;
    assert_eq!(end_overrides.get(&p1).and_then(|o| o.visible), Some(false));
    assert_eq!(end_overrides.get(&p2).and_then(|o| o.visible), Some(false));
}

#[test]
fn rejected_edits_and_outside_changes_keep_the_inspector_draft() {
    use ragatta_core::{OperationKind, OperationStatus};
    let mut h = both();
    row(&h, "grp_window_wall").click();
    h.run();
    let mut outside = scene(&h);
    let visible = outside.groups["grp_window_wall"].visible;
    h.get_all_by_role(egui::accesskit::Role::CheckBox).last().unwrap().click();
    h.run();
    assert!(h.state_mut().1.dispatch(Diff::Batch { diffs: vec![] }).is_err());
    h.run();
    outside.groups.get_mut("grp_window_wall").unwrap().transform.pos[0] += 2.;
    let live = &mut h.state_mut().1;
    live.set_status(OperationKind::SessionReload, OperationStatus::Pending);
    live.dispatch(Diff::LoadScene { scene: outside }).unwrap();
    live.announce_reloaded("outside.json".into());
    live.set_status(OperationKind::SessionReload, OperationStatus::Completed);
    live.finish_loading();
    h.run();
    assert_eq!(scene(&h).groups["grp_window_wall"].visible, visible);
    h.get_by_label("Reapply").click();
    h.run();
    assert_ne!(scene(&h).groups["grp_window_wall"].visible, visible);
}

#[test]
fn moving_with_pending_absolute_edits_and_reverting_after_an_outside_change() {
    let mut h = both();
    pick(&mut h, &["pl_subject_desk_top", "pl_observer_desk_top"]);
    h.get_all_by_role(egui::accesskit::Role::CheckBox).last().unwrap().click();
    h.run();
    h.state_mut().0.set_move_by([0., 1., 0.]);
    h.run();
    h.get_by_label("Move").click();
    h.run();
    h.run();
    assert!(h.query_by_label("Apply to all").is_some());
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    h.run();
    assert!(h.query_by_label("Reapply to all").is_some());
    h.get_by_label("Revert").click();
    h.run();
    assert!(h.query_by_label("Apply to all").is_some());
}
