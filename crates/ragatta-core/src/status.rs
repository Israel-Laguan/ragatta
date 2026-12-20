//! Pure, serializable operation status tracking and gate functions (F-025).

use crate::AppState;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Tracked long-running or exclusive operations across app and API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OperationKind {
    SceneLoad,
    Capture,
    SessionReload,
    AgentEdit,
}

/// Lifecycle state for a tracked operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum OperationStatus {
    #[default]
    Idle,
    Pending,
    InProgress {
        progress: f32,
    },
    Completed,
    Failed {
        message: String,
    },
}

impl OperationStatus {
    /// Returns `true` while the operation is queued or running.
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Pending | Self::InProgress { .. })
    }
}

/// Pure, serializable map of operation statuses keyed by [`OperationKind`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OperationStatusMap(BTreeMap<OperationKind, OperationStatus>);

impl OperationStatusMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, kind: OperationKind) -> OperationStatus {
        self.0.get(&kind).cloned().unwrap_or_default()
    }

    pub fn set(&mut self, kind: OperationKind, status: OperationStatus) {
        self.0.insert(kind, status);
    }

    pub fn is_active(&self, kind: OperationKind) -> bool {
        self.0.get(&kind).is_some_and(OperationStatus::is_active)
    }

    pub fn any_active(&self) -> bool {
        self.0.values().any(OperationStatus::is_active)
    }

    pub fn as_map(&self) -> &BTreeMap<OperationKind, OperationStatus> {
        &self.0
    }
}

/// Pure gate: scene edits are allowed when neither scene load nor session reload is active.
pub fn can_edit(_state: &AppState, statuses: &OperationStatusMap) -> Result<(), &'static str> {
    if statuses.is_active(OperationKind::SceneLoad) {
        return Err("scene load in progress");
    }
    if statuses.is_active(OperationKind::SessionReload) {
        return Err("session reload in progress");
    }
    Ok(())
}

/// Pure gate: loading a scene is allowed when no load or reload is already active.
pub fn can_load_scene(state: &AppState, statuses: &OperationStatusMap) -> Result<(), &'static str> {
    can_edit(state, statuses)
}

/// Pure gate: capturing requires an active scene, no active load/reload, and no active capture.
pub fn can_capture(state: &AppState, statuses: &OperationStatusMap) -> Result<(), &'static str> {
    if state.active_scene().is_none() {
        return Err("no active scene");
    }
    can_edit(state, statuses)?;
    if statuses.is_active(OperationKind::Capture) {
        return Err("capture already in progress");
    }
    Ok(())
}

/// Pure gate: reloading a session is allowed when no load or reload is active.
pub fn can_reload_session(state: &AppState, statuses: &OperationStatusMap) -> Result<(), &'static str> {
    can_edit(state, statuses)
}

/// Pure gate: dispatches to the gate for `op`.
pub fn can_start(state: &AppState, statuses: &OperationStatusMap, op: OperationKind) -> Result<(), &'static str> {
    match op {
        OperationKind::SceneLoad => can_load_scene(state, statuses),
        OperationKind::Capture => can_capture(state, statuses),
        OperationKind::SessionReload => can_reload_session(state, statuses),
        OperationKind::AgentEdit => can_edit(state, statuses),
    }
}
