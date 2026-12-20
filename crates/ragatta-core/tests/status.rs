use ragatta_core::{
    AppState, Diff, OperationKind, OperationStatus, OperationStatusMap, SceneDoc, can_capture, can_edit, can_load_scene, can_reload_session, can_start,
    reconcile,
};

fn state_with_scene() -> AppState {
    let scene: SceneDoc = serde_json::from_value(serde_json::json!({
        "schemaVersion": 1,
        "id": "s1",
        "name": "s1"
    }))
    .unwrap();
    reconcile(&AppState::default(), Diff::LoadScene { scene }).unwrap().0
}

#[test]
fn status_map_defaults_to_idle_and_round_trips_json() {
    let mut map = OperationStatusMap::new();
    assert_eq!(map.get(OperationKind::SceneLoad), OperationStatus::Idle);
    assert!(!map.any_active());

    map.set(OperationKind::SceneLoad, OperationStatus::Pending);
    assert!(map.is_active(OperationKind::SceneLoad));
    assert!(map.any_active());

    map.set(OperationKind::Capture, OperationStatus::InProgress { progress: 0.5 });
    let json = serde_json::to_string(&map).unwrap();
    let back: OperationStatusMap = serde_json::from_str(&json).unwrap();
    assert_eq!(back, map);

    map.set(OperationKind::SceneLoad, OperationStatus::Completed);
    map.set(OperationKind::Capture, OperationStatus::Failed { message: "boom".into() });
    assert!(!map.any_active());
}

#[test]
fn gates_enforce_scene_presence_and_active_operations() {
    let empty = AppState::default();
    let active = state_with_scene();
    let mut statuses = OperationStatusMap::new();

    assert!(can_edit(&empty, &statuses).is_ok());
    assert!(can_load_scene(&empty, &statuses).is_ok());
    assert!(can_reload_session(&empty, &statuses).is_ok());
    assert_eq!(can_capture(&empty, &statuses), Err("no active scene"));
    assert!(can_capture(&active, &statuses).is_ok());

    statuses.set(OperationKind::SceneLoad, OperationStatus::InProgress { progress: 0.25 });
    assert_eq!(can_edit(&active, &statuses), Err("scene load in progress"));
    assert_eq!(can_start(&active, &statuses, OperationKind::Capture), Err("scene load in progress"));

    statuses.set(OperationKind::SceneLoad, OperationStatus::Completed);
    statuses.set(OperationKind::Capture, OperationStatus::Pending);
    assert!(can_edit(&active, &statuses).is_ok());
    assert_eq!(can_capture(&active, &statuses), Err("capture already in progress"));

    statuses.set(OperationKind::Capture, OperationStatus::Completed);
    statuses.set(OperationKind::SessionReload, OperationStatus::Pending);
    assert_eq!(can_reload_session(&active, &statuses), Err("session reload in progress"));
    assert_eq!(can_start(&active, &statuses, OperationKind::AgentEdit), Err("session reload in progress"));
}
