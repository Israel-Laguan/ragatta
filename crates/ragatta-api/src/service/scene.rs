//! Compact scene reads for callers that need selected objects instead of the full manifest.

use super::{ApiError, ApiResult, Service, beats};
use ragatta_core::{ReconcileError, SceneDoc};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct InspectSceneReq {
    #[serde(default)]
    pub placement_ids: Vec<String>,
    #[serde(default)]
    pub group_ids: Vec<String>,
    #[serde(default)]
    pub cut_ids: Vec<String>,
    #[serde(default)]
    pub light_ids: Vec<String>,
}

fn scene_or_error(scene: Option<&SceneDoc>) -> Result<&SceneDoc, ApiError> {
    scene.ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))
}

fn group_json(scene: &SceneDoc, id: &str) -> serde_json::Value {
    let group = &scene.groups[id];
    let members: Vec<&str> = scene.placements.values().filter(|p| p.group.as_deref() == Some(id)).map(|p| p.id.as_str()).collect();
    json!({ "id": group.id, "name": group.name, "transform": group.transform, "visible": group.visible, "members": members })
}

impl Service {
    pub fn get_scene_summary(&self) -> ApiResult {
        let state = self.bus.state();
        let scene = scene_or_error(state.active_scene())?;
        Ok(json!({
            "sceneId": scene.id,
            "name": scene.name,
            "fps": scene.fps,
            "renderWidth": scene.render_width,
            "renderHeight": scene.render_height,
            "renderPass": state.render_pass,
            "activeCutId": state.active_cut_id,
            "activeAnchor": state.active_anchor,
            "activeCamera": state.active_camera,
            "counts": {
                "placements": scene.placements.len(),
                "groups": scene.groups.len(),
                "cuts": scene.cuts.len(),
                "lights": scene.lights.len(),
                "actions": scene.actions.len(),
                "canonicalPoses": scene.canonical_poses.len(),
                "canonicalClips": scene.canonical_clips.len(),
            }
        }))
    }

    /// Return only requested objects. Placement records include both authored and selected-anchor effective values.
    pub fn inspect_scene(&self, r: InspectSceneReq) -> ApiResult {
        if r.placement_ids.is_empty() && r.group_ids.is_empty() && r.cut_ids.is_empty() && r.light_ids.is_empty() {
            return Err(ApiError::bad("request at least one placement_id, group_id, cut_id or light_id"));
        }
        let state = self.bus.state();
        let scene = scene_or_error(state.active_scene())?;
        // Project only what was requested.
        let effective_placements = if r.placement_ids.is_empty() { vec![] } else { state.effective_placements() };
        let effective_lights = if r.light_ids.is_empty() { Default::default() } else { scene.effective_lights(state.active_cut(), state.active_anchor) };

        let mut seen = std::collections::HashSet::new();
        let mut placements = Vec::new();
        for id in r.placement_ids {
            if !seen.insert(("placement".to_string(), id.clone())) {
                continue;
            }
            let base =
                scene.placements.get(&id).ok_or_else(|| ApiError::from(ragatta_bus::DispatchError::Rejected(ReconcileError::UnknownPlacement(id.clone()))))?;
            // The projection carries `Placement.id`, which a loaded manifest may not keep equal to its map key.
            let effective = effective_placements
                .iter()
                .find(|p| p.id == base.id)
                .ok_or_else(|| ApiError::new(422, "inconsistentPlacement", format!("placement `{id}` has id `{}`; fix the manifest so they match", base.id)))?;
            placements.push(json!({ "base": base, "effective": effective }));
        }

        let mut groups = Vec::new();
        for id in r.group_ids {
            if !seen.insert(("group".to_string(), id.clone())) {
                continue;
            }
            if !scene.groups.contains_key(&id) {
                return Err(ApiError::from(ragatta_bus::DispatchError::Rejected(ReconcileError::UnknownGroup(id))));
            }
            groups.push(group_json(scene, &id));
        }

        let mut cuts = Vec::new();
        for id in r.cut_ids {
            if !seen.insert(("cut".to_string(), id.clone())) {
                continue;
            }
            let cut =
                scene.cuts.iter().find(|cut| cut.id == id).ok_or_else(|| ApiError::new(404, "unknownCut", format!("no cut `{id}` in the active scene")))?;
            cuts.push(json!({ "cut": cut, "warnings": beats::cut_warnings(&state, scene, cut) }));
        }

        let mut lights = Vec::new();
        for id in r.light_ids {
            if !seen.insert(("light".to_string(), id.clone())) {
                continue;
            }
            let base = scene.lights.get(&id).ok_or_else(|| ApiError::new(404, "unknownLight", format!("no light `{id}` in the active scene")))?;
            lights.push(json!({ "base": base, "effective": effective_lights.get(&id) }));
        }

        Ok(json!({
            "activeCutId": state.active_cut_id,
            "activeAnchor": state.active_anchor,
            "placements": placements,
            "groups": groups,
            "cuts": cuts,
            "lights": lights,
        }))
    }
}
