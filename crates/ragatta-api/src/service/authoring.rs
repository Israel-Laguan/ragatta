//! Whole-object authoring operations. Scene objects use the same JSON as load_scene.
use super::*;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpsertLightReq {
    pub light: LightDef,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpsertCutReq {
    pub cut: CutDef,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct CloneCutReq {
    /// Omit to use the first free `<source>_<number>` id.
    pub new_id: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct PatchCutReq {
    pub name: Option<String>,
    pub order: Option<u32>,
    pub duration_frames: Option<u32>,
    pub deterministic_seed: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpsertBoneTagReq {
    pub asset_id: String,
    pub tag: BoneTag,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClonePlacementReq {
    pub id: String,
    /// Omit for the first free `<id>_<number>`.
    pub new_id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetRenderPassReq {
    /// pbr | cel | depth | mask
    #[schemars(with = "PhotoPass")]
    pub pass: String,
}

impl Service {
    /// Compact ordered cut list for shot selection without returning every anchor and beat.
    pub fn list_cuts(&self) -> ApiResult {
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        // A loaded manifest keeps its array order; only edits re-sort, so sort here.
        let mut sorted: Vec<_> = scene.cuts.iter().collect();
        sorted.sort_by_key(|cut| cut.order);
        let cuts: Vec<_> = sorted
            .into_iter()
            .map(|cut| {
                json!({
                    "id": cut.id,
                    "name": cut.name,
                    "order": cut.order,
                    "durationFrames": cut.duration_frames,
                    "deterministicSeed": cut.deterministic_seed,
                    "startPlacementOverrides": cut.start.placements.len(),
                    "endPlacementOverrides": cut.end.placements.len(),
                    "beats": cut.beats.len(),
                    "selected": state.active_cut_id.as_deref() == Some(cut.id.as_str()),
                })
            })
            .collect();
        Ok(json!({ "cuts": cuts }))
    }

    /// Full authored definition of one cut, with the same path-conflict diagnostics as upsert_cut.
    pub fn inspect_cut(&self, id: &str) -> ApiResult {
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        let cut = scene.cuts.iter().find(|cut| cut.id == id).ok_or_else(|| ApiError::new(404, "unknownCut", format!("no cut `{id}` in the active scene")))?;
        Ok(json!({ "cut": cut, "warnings": beats::cut_warnings(&state, scene, cut) }))
    }

    /// Clone a complete cut without changing its source. The copy is ordered after the current last cut.
    pub fn clone_cut(&self, id: String, r: CloneCutReq) -> ApiResult {
        let _transition = self.transition.lock().unwrap();
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        if !scene.cuts.iter().any(|cut| cut.id == id) {
            return Err(ApiError::new(404, "unknownCut", format!("no cut `{id}` in the active scene")));
        }
        if r.new_id.as_ref().is_some_and(|n| n.trim().is_empty()) {
            return Err(ApiError::bad("empty new_id"));
        }
        if let Some(taken) = r.new_id.as_ref().filter(|n| scene.cuts.iter().any(|cut| &cut.id == *n)) {
            return Err(ApiError::new(409, "conflict", format!("cut `{taken}` already exists")));
        }
        let cut = scene.cut_copy(&id, r.new_id).ok_or_else(|| ApiError::new(409, "conflict", "no cut order remains after the current last cut"))?;
        let (new_id, order) = (cut.id.clone(), cut.order);
        let warnings = beats::cut_warnings(&state, scene, &cut);
        self.dispatch_locked(Diff::UpsertCut { cut })?;
        Ok(json!({ "cutId": new_id, "order": order, "warnings": warnings }))
    }

    /// Sparse metadata patch; anchor camera/placement edits remain on their dedicated operations.
    pub fn patch_cut(&self, id: String, r: PatchCutReq) -> ApiResult {
        if r.name.is_none() && r.order.is_none() && r.duration_frames.is_none() && r.deterministic_seed.is_none() {
            return Err(ApiError::bad("give name, order, duration_frames and/or deterministic_seed to patch"));
        }
        let _transition = self.transition.lock().unwrap();
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        let mut cut = scene
            .cuts
            .iter()
            .find(|cut| cut.id == id)
            .cloned()
            .ok_or_else(|| ApiError::new(404, "unknownCut", format!("no cut `{id}` in the active scene")))?;
        if let Some(name) = r.name {
            cut.name = name;
        }
        if let Some(order) = r.order {
            if let Some(other) = scene.cuts.iter().find(|other| other.order == order && other.id != id) {
                return Err(ApiError::new(409, "conflict", format!("cut `{}` already has order {order}", other.id)));
            }
            cut.order = order;
        }
        if let Some(duration_frames) = r.duration_frames {
            cut.duration_frames = duration_frames;
        }
        if let Some(seed) = r.deterministic_seed {
            cut.deterministic_seed = seed;
        }
        self.dispatch_locked(Diff::UpsertCut { cut })?;
        let updated = self.bus.state();
        let scene = updated.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        let cut = scene.cuts.iter().find(|candidate| candidate.id == id).expect("patched cut remains present");
        Ok(json!({ "cut": cut, "warnings": beats::cut_warnings(&updated, scene, cut) }))
    }

    pub fn upsert_light(&self, r: UpsertLightReq) -> ApiResult {
        let id = r.light.id.clone();
        if id.trim().is_empty() {
            return Err(ApiError::bad("light id is required"));
        }
        self.dispatch_with(|s| Ok(Diff::UpsertLight { scene_id: s.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?, light: r.light }))?;
        Ok(json!({"lightId": id}))
    }

    pub fn remove_light(&self, id: String) -> ApiResult {
        self.dispatch_with(|s| Ok(Diff::RemoveLight { scene_id: s.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?, light_id: id.clone() }))?;
        Ok(json!({"removed": id}))
    }

    pub fn upsert_cut(&self, r: UpsertCutReq) -> ApiResult {
        let id = r.cut.id.clone();
        if id.trim().is_empty() {
            return Err(ApiError::bad("cut id is required"));
        }
        let mut warnings = vec![];
        self.dispatch_with(|state| {
            let scene = state.active_scene().ok_or(ReconcileError::NoActiveScene)?;
            warnings = beats::path_warnings(scene, &r.cut, beats::PathScope::Cut);
            Ok(Diff::UpsertCut { cut: r.cut })
        })?;
        Ok(json!({"cutId": id, "warnings": warnings}))
    }

    pub fn remove_cut(&self, id: String) -> ApiResult {
        self.dispatch(Diff::RemoveCut { cut_id: id.clone() })?;
        Ok(json!({"removed":id}))
    }

    pub fn upsert_bone_tag(&self, r: UpsertBoneTagReq) -> ApiResult {
        if !matches!(r.tag.shape.as_str(), "sphere" | "cube" | "box") {
            return Err(ApiError::bad("tag shape must be sphere, cube or box"));
        }
        let id = r.tag.id.clone();
        self.dispatch(Diff::UpsertBoneTag { asset_id: r.asset_id, tag: r.tag })?;
        Ok(json!({"tagId":id}))
    }

    pub fn clone_placement(&self, r: ClonePlacementReq) -> ApiResult {
        let mut id = String::new();
        self.dispatch_with(|s| {
            let scene = s.active_scene().ok_or(ReconcileError::NoActiveScene)?;
            let source = scene.placements.get(&r.id).ok_or_else(|| ReconcileError::UnknownPlacement(r.id.clone()))?;
            id = r.new_id.unwrap_or_else(|| (1..).map(|n| format!("{}_{n}", r.id)).find(|key| !scene.placements.contains_key(key)).expect("unbounded"));
            if id.trim().is_empty() {
                return Err(ReconcileError::Invalid("empty new_id".into()));
            }
            let placement = scene.placement_copy(source, id.clone());
            Ok(Diff::Batch { diffs: vec![Diff::AddPlacement { scene_id: scene.id.clone(), placement }] })
        })?;
        Ok(json!({"placementId":id}))
    }

    pub fn set_render_pass(&self, r: SetRenderPassReq) -> ApiResult {
        let pass = parse_enum("pass", &r.pass)?;
        self.dispatch(Diff::SetRenderPass { pass })?;
        Ok(json!({"renderPass":pass}))
    }

    pub fn undo(&self) -> ApiResult {
        Ok(json!({"changed":!self.dispatch(Diff::Undo)?.is_empty()}))
    }

    pub fn redo(&self) -> ApiResult {
        Ok(json!({"changed":!self.dispatch(Diff::Redo)?.is_empty()}))
    }
}
