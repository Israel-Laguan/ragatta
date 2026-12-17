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
