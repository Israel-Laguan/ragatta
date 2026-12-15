//! Scene groups (F-017/F-018): list, upsert (with membership), remove, and removing several placements at once.
//! Multi-step edits go through one `Diff::Batch`, so they are atomic and one undo step.

use super::{ApiError, ApiResult, Service, TransformReq};
use ragatta_core::{Diff, GroupDef, ReconcileError};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct UpsertGroupReq {
    pub name: Option<String>,
    /// Defaults to the group's current transform, or the identity for a new group.
    pub transform: Option<TransformReq>,
    /// A hidden group hides its members. Defaults to the current value, or visible for a new group.
    pub visible: Option<bool>,
    /// The group's full member list. Listed placements keep their world transform when they join; placements
    /// that were members but are not listed leave the group (also keeping it). Omit to leave membership unchanged.
    pub members: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RemoveGroupReq {
    /// true: delete the members with the group. false (default): ungroup them, they keep their world transform.
    #[serde(default)]
    pub delete_members: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RemovePlacementsReq {
    pub ids: Vec<String>,
}

impl Service {
    pub fn list_groups(&self) -> ApiResult {
        let state = self.bus.state();
        Self::groups_json(state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?)
    }

    fn groups_json(scene: &ragatta_core::SceneDoc) -> ApiResult {
        let groups: Vec<_> = scene
            .groups
            .values()
            .map(|g| {
                let members: Vec<&str> = scene.placements.values().filter(|p| p.group.as_ref() == Some(&g.id)).map(|p| p.id.as_str()).collect();
                json!({ "id": g.id, "name": g.name, "transform": g.transform, "visible": g.visible, "members": members })
            })
            .collect();
        Ok(json!({ "groups": groups }))
    }

    pub fn upsert_group(&self, id: String, r: UpsertGroupReq) -> ApiResult {
        let mut edited = String::new();
        self.dispatch_with(|state| {
            let scene_id = state.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            edited = scene_id.clone();
            let scene = state.scenes.get(&scene_id).ok_or_else(|| ReconcileError::UnknownScene(scene_id.clone()))?;
            let old = scene.groups.get(&id);
            let group = GroupDef {
                name: r.name.clone().or_else(|| old.map(|g| g.name.clone())).unwrap_or_else(|| id.clone()),
                transform: r.transform.clone().map(Into::into).or_else(|| old.map(|g| g.transform.clone())).unwrap_or_default(),
                visible: r.visible.or_else(|| old.map(|g| g.visible)).unwrap_or(true),
                id: id.clone(),
            };
            let set = |placement_id: &str, group_id: Option<&str>| Diff::SetPlacementGroup {
                scene_id: scene_id.clone(),
                placement_id: placement_id.to_string(),
                group_id: group_id.map(str::to_string),
            };
            let mut diffs = vec![];
            let wanted = r.members.as_deref();
            // Leavers go first, while the old group transform is still in place; joiners follow the new one.
            for p in scene.placements.values().filter(|p| p.group.as_deref() == Some(id.as_str())) {
                if wanted.is_some_and(|m| !m.contains(&p.id)) {
                    diffs.push(set(&p.id, None));
                }
            }
            diffs.push(Diff::UpsertGroup { scene_id: scene_id.clone(), group });
            let mut seen = std::collections::HashSet::new();
            for m in wanted.unwrap_or_default().iter().filter(|m| seen.insert(*m)) {
                if scene.placements.get(m).is_none_or(|p| p.group.as_deref() != Some(id.as_str())) {
                    diffs.push(set(m, Some(&id)));
                }
            }
            Ok(Diff::Batch { diffs })
        })?;
        // The scene that was edited, even if another request has loaded a different one since.
        let state = self.bus.state();
        Self::groups_json(state.scenes.get(&edited).ok_or_else(|| ApiError::new(409, "noActiveScene", "scene was replaced"))?)
    }

    pub fn remove_group(&self, id: String, r: RemoveGroupReq) -> ApiResult {
        self.dispatch(Diff::RemoveGroup { scene_id: self.scene_id()?, group_id: id.clone(), delete_members: r.delete_members })?;
        Ok(json!({ "removed": id, "deletedMembers": r.delete_members }))
    }

    /// All or nothing, one undo step.
    pub fn remove_placements(&self, r: RemovePlacementsReq) -> ApiResult {
        let scene_id = self.scene_id()?;
        let mut seen = std::collections::HashSet::new();
        let ids: Vec<&String> = r.ids.iter().filter(|id| seen.insert(*id)).collect();
        let diffs = ids.iter().map(|id| Diff::RemovePlacement { scene_id: scene_id.clone(), placement_id: (*id).clone() }).collect();
        self.dispatch(Diff::Batch { diffs })?;
        Ok(json!({ "removed": ids }))
    }
}
