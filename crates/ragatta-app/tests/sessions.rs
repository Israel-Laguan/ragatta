//! F-021: `File > Sessions` driven headless, then the `AppState` the bus ended up with and the files on disk.

use bevy_egui::egui;
use egui_kittest::{Harness, kittest::Queryable};
use ragatta_app::{sessions::Sessions, shell::Shell, viewport::LiveScene};
use ragatta_bus::BusEvent;
use ragatta_core::{AppState, Diff};
use ragatta_session::SessionStore;
use std::time::{Duration, Instant, SystemTime};

type World = (Shell, LiveScene);

fn harness(dir: &std::path::Path) -> Harness<'static, World> {
    let mut live = LiveScene::new(AppState::default());
    live.finish_loading();
    let shell = Shell { sessions: Sessions::new(SessionStore::new(dir)), ..Default::default() };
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
    h.state_mut().1.finish_loading();
    h.run();
}

fn scene_id(h: &Harness<'_, World>) -> Option<String> {
    h.state().1.state.active_scene().map(|s| s.id.clone())
}

#[test]
fn recovery_menu_remains_available_under_pressure() {
    use egui_kittest::kittest::NodeT;
    let d = tempfile::tempdir().unwrap();
    let mut h = harness(d.path());
    h.state_mut().1.resources.pressure_level = ragatta_core::PressureLevel::Emergency;
    h.run();
    assert!(h.get_by_label("Open").accesskit_node().is_disabled());
    h.get_by_label("Recovery").click();
    h.run();
    assert!(h.get_by_label("Reload session").accesskit_node().is_disabled());
    h.get_by_label("Restore checkpoint");
    h.get_by_label("Soft restart").click();
    h.step();
    assert!(h.state().1.is_loading());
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
    assert_eq!(h.state().0.sessions.current(), Some("class_b"));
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
    assert!(shell.sessions.duplicate(live).is_err(), "the copy target exists");
    assert_eq!(live.state.active_scene().unwrap().id, "b");
}

/// F-022 in the app: autosave and outside-change reload, driven by `Sessions::tick` with explicit times.
mod sync {
    use super::*;

    fn world(dir: &std::path::Path) -> World {
        let mut live = LiveScene::new(AppState::default());
        live.finish_loading();
        (Shell { sessions: Sessions::new(SessionStore::new(dir)), ..Default::default() }, live)
    }

    fn edit_light(live: &mut LiveScene, intensity: f64) {
        let light =
            serde_json::from_value(serde_json::json!({ "id": "L", "kind": "point", "colorHex": "#ffffff", "intensity": intensity, "pos": [0, 1, 0] })).unwrap();
        let scene_id = live.state.active_scene().unwrap().id.clone();
        live.dispatch(Diff::UpsertLight { scene_id, light }).unwrap();
    }

    #[test]
    fn manual_reload_reads_disk_before_autosave_and_undo_detaches() {
        let d = tempfile::tempdir().unwrap();
        let (mut shell, mut live) = world(d.path());
        let sessions = &mut shell.sessions;
        sessions.name = "a".into();
        sessions.create(&mut live).unwrap();
        live.finish_loading();
        edit_light(&mut live, 2.);
        let edited = live.state.clone();
        let mut rx = live.subscribe();
        live.resources.pressure_level = ragatta_core::PressureLevel::Emergency;
        assert!(sessions.reload(&mut live).is_err());
        live.resources = Default::default();
        let path = d.path().join("a.json");
        let original = std::fs::read(&path).unwrap();
        std::fs::write(&path, "{").unwrap();
        assert!(sessions.reload(&mut live).is_err());
        assert_eq!(live.state, edited);
        assert_eq!(sessions.current(), Some("a"));
        std::fs::write(&path, original).unwrap();
        sessions.reload(&mut live).unwrap();
        assert!(live.state.active_scene().unwrap().lights.is_empty());
        assert!(matches!(rx.try_recv(), Ok(BusEvent::Applied { op, .. }) if op == "loadScene"));
        assert!(matches!(rx.try_recv(), Ok(BusEvent::SessionReloaded { .. })));
        assert!(rx.try_recv().is_err());
        live.dispatch(Diff::Undo).unwrap();
        assert_eq!(live.state, edited);
        assert!(sessions.flush(&live).is_none());
        assert!(sessions.current().is_none());
        assert!(sessions.store.load("a").unwrap().lights.is_empty());
    }

    #[test]
    fn invalid_external_json_reports_reload_failure_and_recovers() {
        let d = tempfile::tempdir().unwrap();
        let (mut shell, mut live) = world(d.path());
        shell.sessions.name = "a".into();
        shell.sessions.create(&mut live).unwrap();
        let file = d.path().join("a.json");
        let start = Instant::now();
        for (t, content) in [(1, "{"), (2, r#"{"schemaVersion":1,"id":"a","name":"fixed"}"#)] {
            std::fs::write(&file, content).unwrap();
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() + Duration::from_secs(t * 10)).unwrap();
            let result = shell.sessions.tick(&mut live, start + Duration::from_secs(t)).unwrap();
            assert_eq!(result.is_ok(), t == 2);
            assert_eq!(matches!(live.statuses.get(ragatta_core::OperationKind::SessionReload), ragatta_core::OperationStatus::Failed { .. }), t == 1);
        }
    }

    #[test]
    fn edits_are_autosaved_after_the_debounce_and_outside_edits_reload_once() {
        let d = tempfile::tempdir().unwrap();
        let (mut shell, mut live) = world(d.path());
        shell.sessions.name = "a".into();
        shell.sessions.create(&mut live).unwrap();
        let file = d.path().join("a.json");
        // Backdated and re-opened so the watcher starts from this mtime (file timestamps are coarse, a few ms).
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() - Duration::from_secs(100)).unwrap();
        shell.sessions.open("a", &mut live).unwrap();
        let mut rx = live.subscribe();
        let t0 = Instant::now();
        let at = |s: f64| t0 + Duration::from_secs_f64(s);

        edit_light(&mut live, 2.0);
        assert!(shell.sessions.tick(&mut live, at(0.1)).is_none());
        assert!(shell.sessions.tick(&mut live, at(0.8)).is_none());
        assert!(!std::fs::read_to_string(&file).unwrap().contains("\"L\""), "inside the debounce nothing is written");
        assert!(shell.sessions.tick(&mut live, at(1.5)).is_some_and(|r| r.is_ok()));
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"L\""));
        let mut events = std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<_>>();
        assert!(events.iter().any(|e| matches!(e, BusEvent::SavedTo { path, conflict: None } if path.ends_with("a.json"))), "{events:?}");

        // Another process rewrites the file: one undoable LoadScene, announced, and not saved back.
        std::fs::write(&file, serde_json::json!({ "schemaVersion": 1, "id": "a", "name": "a", "renderWidth": 777 }).to_string()).unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() + Duration::from_secs(10)).unwrap();
        assert!(shell.sessions.tick(&mut live, at(3.0)).is_some_and(|r| r.is_ok()));
        assert_eq!(live.statuses.get(ragatta_core::OperationKind::SessionReload), ragatta_core::OperationStatus::Completed);
        assert_eq!(live.state.active_scene().unwrap().render_width, 777);
        events = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(matches!(events.as_slice(), [BusEvent::Applied { op, .. }, BusEvent::SessionReloaded { .. }] if op == "loadScene"), "{events:?}");
        for t in [4.0, 5.5, 8.0] {
            assert!(shell.sessions.tick(&mut live, at(t)).is_none(), "no echo save, no second reload (t={t})");
        }
        assert!(std::fs::read_to_string(&file).unwrap().contains("777"));
        live.dispatch(Diff::Undo).unwrap();
        assert_ne!(live.state.active_scene().unwrap().render_width, 777, "the reload was one history step");
        assert!(shell.sessions.flush(&live).is_none());
        assert_eq!(shell.sessions.current(), None);
        assert_eq!(shell.sessions.store.load("a").unwrap().render_width, 777);
    }

    #[test]
    fn opening_a_scene_by_path_stops_autosave_to_the_session() {
        let d = tempfile::tempdir().unwrap();
        let (mut shell, mut live) = world(d.path());
        shell.sessions.name = "a".into();
        shell.sessions.create(&mut live).unwrap();
        live.finish_loading();
        let scene = serde_json::json!({ "schemaVersion": 1, "id": "other", "name": "other" });
        std::fs::write(d.path().join("other.scene"), scene.to_string()).unwrap();
        shell.path = d.path().join("other.scene").display().to_string();
        let before = std::fs::read_to_string(d.path().join("a.json")).unwrap();
        // `Shell::open` is private to the toolbar; the Open button is what the user clicks.
        let mut h =
            Harness::builder().with_size(egui::vec2(700.0, 400.0)).build_ui_state(|ui, (shell, live): &mut World| shell.menu_bar(ui, live), (shell, live));
        h.run();
        h.get_by_label("Open").click();
        h.step();
        let (shell, live) = h.state_mut();
        live.finish_loading();
        assert_eq!(live.state.active_scene().unwrap().id, "other");
        assert_eq!(shell.sessions.current(), None);
        let t0 = Instant::now();
        assert!(shell.sessions.tick(live, t0 + Duration::from_secs(1)).is_none());
        assert!(shell.sessions.tick(live, t0 + Duration::from_secs(5)).is_none());
        assert_eq!(std::fs::read_to_string(d.path().join("a.json")).unwrap(), before);
    }

    #[test]
    fn undoing_the_load_that_opened_a_session_detaches_it() {
        let d = tempfile::tempdir().unwrap();
        let (mut shell, mut live) = world(d.path());
        shell.sessions.name = "a".into();
        shell.sessions.create(&mut live).unwrap();
        shell.sessions.name = "b".into();
        shell.sessions.create(&mut live).unwrap();
        let before = std::fs::read_to_string(d.path().join("b.json")).unwrap();
        live.dispatch(Diff::Undo).unwrap(); // back to scene "a": b.json must not be rewritten with it
        let t0 = Instant::now();
        assert!(shell.sessions.tick(&mut live, t0).is_some_and(|r| r.is_ok()), "reported as detached");
        assert!(shell.sessions.tick(&mut live, t0 + Duration::from_secs(5)).is_none());
        assert_eq!(shell.sessions.current(), None);
        assert_eq!(std::fs::read_to_string(d.path().join("b.json")).unwrap(), before);
    }

    #[test]
    fn switching_session_inside_the_debounce_keeps_the_last_edits() {
        let d = tempfile::tempdir().unwrap();
        let (mut shell, mut live) = world(d.path());
        shell.sessions.name = "a".into();
        shell.sessions.create(&mut live).unwrap();
        shell.sessions.name = "b".into();
        shell.sessions.create(&mut live).unwrap();
        shell.sessions.open("a", &mut live).unwrap();
        edit_light(&mut live, 2.0); // inside the 1 s debounce: not on disk yet
        let a = d.path().join("a.json");
        assert!(!std::fs::read_to_string(&a).unwrap().contains("\"L\""));
        shell.sessions.open("b", &mut live).unwrap();
        assert!(std::fs::read_to_string(&a).unwrap().contains("\"L\""), "leaving a session writes its pending edits");
        // An explicit flush (what the exit system calls) writes the pending edit too.
        edit_light(&mut live, 3.0);
        assert!(shell.sessions.flush(&live).is_some_and(|r| r.is_ok()));
        assert!(std::fs::read_to_string(d.path().join("b.json")).unwrap().contains("\"L\""));
    }

    #[test]
    fn a_pending_undo_of_the_load_is_seen_before_a_flush_writes() {
        let d = tempfile::tempdir().unwrap();
        let (mut shell, mut live) = world(d.path());
        shell.sessions.name = "a".into();
        shell.sessions.create(&mut live).unwrap();
        shell.sessions.name = "b".into();
        shell.sessions.create(&mut live).unwrap();
        let before = std::fs::read_to_string(d.path().join("b.json")).unwrap();
        live.dispatch(Diff::Undo).unwrap(); // scene "a" is active again; no tick has run yet
        assert!(shell.sessions.flush(&live).is_none(), "nothing to write: the session was detached");
        assert_eq!(std::fs::read_to_string(d.path().join("b.json")).unwrap(), before, "b.json must not receive scene a");
        assert_eq!(shell.sessions.current(), None);
    }

    #[test]
    fn saving_under_a_new_name_keeps_undoing_edits_attached_but_undoing_the_load_detaches() {
        let d = tempfile::tempdir().unwrap();
        let (mut shell, mut live) = world(d.path());
        shell.sessions.name = "a".into();
        shell.sessions.create(&mut live).unwrap();
        edit_light(&mut live, 2.0);
        shell.sessions.name = "b".into();
        shell.sessions.save(&live).unwrap(); // save as: no LoadScene is dispatched
        live.dispatch(Diff::Undo).unwrap(); // undoes the edit, not an opening load
        let t0 = Instant::now();
        shell.sessions.tick(&mut live, t0);
        assert_eq!(shell.sessions.current(), Some("b"));
        live.dispatch(Diff::Undo).unwrap(); // undoes the load that opened session a
        shell.sessions.tick(&mut live, t0 + Duration::from_millis(100));
        assert_eq!(shell.sessions.current(), None);
    }

    #[test]
    fn a_failed_flush_stops_the_switch_and_keeps_the_session_dirty() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("sessions");
        let (mut shell, mut live) = world(&dir);
        shell.sessions.name = "a".into();
        shell.sessions.create(&mut live).unwrap();
        shell.sessions.name = "b".into();
        shell.sessions.create(&mut live).unwrap();
        shell.sessions.open("a", &mut live).unwrap();
        edit_light(&mut live, 2.0);
        let moved = d.path().join("moved");
        std::fs::rename(&dir, &moved).unwrap();
        std::fs::write(&dir, "a file where the sessions directory was").unwrap();
        assert!(shell.sessions.open("b", &mut live).is_err(), "the switch is refused");
        std::fs::remove_file(&dir).unwrap();
        std::fs::rename(&moved, &dir).unwrap();
        assert_eq!(shell.sessions.current(), Some("a"));
        assert!(shell.sessions.flush(&live).is_some_and(|r| r.is_ok()), "retried once the directory is back");
        assert!(std::fs::read_to_string(dir.join("a.json")).unwrap().contains("\"L\""));
    }
}
