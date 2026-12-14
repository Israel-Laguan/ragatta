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
    live.loading = false;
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
    assert!(h.query_all_by_label_contains("pl_subject").count() > 1);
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
    h.state_mut().1.loading = true;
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
    // Nothing edited yet: Apply is disabled, so clicking it adds no history step.
    h.get_by_label("Apply").click();
    h.run();
    assert!(!h.state().1.state.active_scene().unwrap().placements["pl_subject_desk_top"].name.ends_with('!'));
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
fn cuts_panel_adds_and_selects_a_cut() {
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
    // Leaked: the query borrows its text, and a test process is short-lived.
    h.get_by_label_contains(Box::leak(format!("·  {id}").into_boxed_str()))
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
    // Rows are listed in id order: observer, observer_bench, ..., subject: at least the two ends and what lies between.
    assert!(n >= 3, "range selected {n}");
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
    h.get_by_label("Apply to all").click();
    h.run();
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
