//! Shared actions (T-061): scene-level lists of `placement_path` beats that cuts play through `action_ref` beats. Edits are
//! `Diff`s, so they are validated and undoable; a rejected edit changes neither state nor history.

use super::beats::{PathScope, path_warnings, ref_warnings};
use super::{ApiError, ApiResult, Service};
use ragatta_core::{CutBeat, Diff, ReconcileError, SceneDoc};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpsertActionReq {
    /// The action's ordered `placement_path` beats `{kind:'placement_path',id,startFrame,endFrame,placementId,waypoints,speedMetersPerSec}`.
    /// Frames are the action's own source frames. Replaces the whole list.
    pub beats: Vec<Value>,
}

/// Dormant refs, and path conflicts of shared paths, across every cut.
fn action_warnings(scene: &SceneDoc) -> Vec<Value> {
    let mut out = vec![];
    for cut in &scene.cuts {
        out.extend(path_warnings(scene, cut, PathScope::Cut).into_iter().filter(|w| w.get("actionId").is_some()));
        out.extend(ref_warnings(scene, cut, None).into_iter().filter(|w| w["reason"] == "actionMissing"));
    }
    out
}

impl Service {
    pub fn list_actions(&self) -> ApiResult {
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        Ok(json!({ "actions": scene.actions, "warnings": action_warnings(scene) }))
    }

    pub fn upsert_action(&self, id: String, r: UpsertActionReq) -> ApiResult {
        let beats: Vec<CutBeat> = r.beats.into_iter().map(serde_json::from_value).collect::<Result<_, _>>().map_err(|e| ApiError::bad(e.to_string()))?;
        self.dispatch_with(|state| {
            let scene_id = state.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            Ok(Diff::UpsertAction { scene_id, action_id: id.clone(), beats })
        })?;
        self.list_actions()
    }

    pub fn remove_action(&self, id: String) -> ApiResult {
        self.dispatch_with(|state| {
            let scene_id = state.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            Ok(Diff::RemoveAction { scene_id, action_id: id.clone() })
        })?;
        self.list_actions()
    }
}
