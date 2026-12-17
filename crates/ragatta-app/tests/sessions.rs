//! F-021: `File > Sessions` driven headless, then the `AppState` the bus ended up with and the files on disk.

use bevy_egui::egui;
use egui_kittest::{Harness, kittest::Queryable};
use ragatta_app::{sessions::Sessions, shell::Shell, viewport::LiveScene};
use ragatta_core::{AppState, Diff};
use ragatta_session::SessionStore;

type World = (Shell, LiveScene);

fn harness(dir: &std::path::Path) -> Harness<'static, World> {
    let mut live = LiveScene::new(AppState::default());
    live.loading = false;
    let shell = Shell { sessions: Sessions::new(SessionStore::new(dir), None), ..Default::default() };
    let mut h = Harness::builder().with_size(egui::vec2(700.0, 400.0)).build_ui_state(|ui, (shell, live): &mut World| shell.menu_bar(ui, live), (shell, live));
    h.run();
    h
}

fn open_sessions_menu(h: &mut Harness<'_, World>) {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label_contains("Sessions").click();
    h.run();
}

/// Typing into a popup's text field is flaky under kittest, so the name is set on the state; the clicks are real.
fn type_name(h: &mut Harness<'_, World>, name: &str) {
    h.state_mut().0.sessions.name = name.into();
    h.run();
}

/// A load shows the loader until the projection settles, which never happens headless: step once, then clear it.
fn click_action(h: &mut Harness<'_, World>, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.state_mut().1.loading = false;
    h.run();
}

fn scene_id(h: &Harness<'_, World>) -> Option<String> {
    h.state().1.state.active_scene().map(|s| s.id.clone())
}

#[test]
fn new_save_duplicate_and_open_through_the_menu() {
    let d = tempfile::tempdir().unwrap();
    let mut h = harness(d.path());
    open_sessions_menu(&mut h);
    assert!(h.query_by_label_contains("No saved sessions").is_some());

    type_name(&mut h, "class_a");
    click_action(&mut h, "New");
    assert_eq!(scene_id(&h).as_deref(), Some("class_a"));
    assert!(d.path().join("class_a.json").is_file());
    assert_eq!(h.state().0.status, "Created session class_a");

    // The menu closes after an action; reopen it, duplicate under a new name, then open the copy.
    open_sessions_menu(&mut h);
    type_name(&mut h, "class_b");
    click_action(&mut h, "Duplicate");
    assert!(d.path().join("class_b.json").is_file());
    assert_eq!(scene_id(&h).as_deref(), Some("class_a"), "a duplicate is not opened");

    // Open the copy while another scene is active; opening is one undoable LoadScene through the bus.
    open_sessions_menu(&mut h);
    type_name(&mut h, "class_c");
    click_action(&mut h, "New");
    assert_eq!(scene_id(&h).as_deref(), Some("class_c"));
    open_sessions_menu(&mut h);
    click_action(&mut h, "class_b");
    assert_eq!(scene_id(&h).as_deref(), Some("class_a"), "the copy holds class_a's scene");
    assert_eq!(h.state().0.sessions.current.as_deref(), Some("class_b"));
    h.state_mut().1.dispatch(Diff::Undo).unwrap();
    assert_eq!(scene_id(&h).as_deref(), Some("class_c"));
}

#[test]
fn bad_names_and_overwrites_are_reported_not_applied() {
    let d = tempfile::tempdir().unwrap();
    let mut h = harness(d.path());
    let (shell, live) = h.state_mut();
    shell.sessions.name = "../x".into();
    assert!(shell.sessions.create(live).is_err());
    shell.sessions.name = "a".into();
    shell.sessions.create(live).unwrap();
    shell.sessions.name = "a".into();
    assert!(shell.sessions.create(live).is_err(), "new never replaces");
    shell.sessions.name = "b".into();
    shell.sessions.create(live).unwrap();
    shell.sessions.name = "a".into();
    assert!(shell.sessions.save(live).is_err(), "saving as another existing session is refused");
    assert!(shell.sessions.duplicate().is_err(), "the copy target exists");
    assert_eq!(live.state.active_scene().unwrap().id, "b");
}
