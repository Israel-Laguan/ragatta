//! T-056: turn a placement's body (world yaw only) to face a point, another placement or a cut frame's camera.
use super::beats::{PathScope, path_warnings};
use super::capture::CaptureStillReq;
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FaceScope {
    /// Edit the base placement's transform.
    Base,
    /// Edit the placement's override at `cut_id`'s `anchor`.
    Cut,
}

/// The camera of an evaluated cut frame.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FaceCameraReq {
    pub cut_id: String,
    /// start (default) | end. Mutually exclusive with frame.
    pub anchor: Option<String>,
    pub frame: Option<u32>,
}

/// Give exactly one of `point`, `target_placement_id` or `camera`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FacePlacementReq {
    pub scope: FaceScope,
    /// Cut to edit when scope is cut.
    pub cut_id: Option<String>,
    /// start (default) | end, when scope is cut.
    pub anchor: Option<String>,
    /// World point to face.
    pub point: Option<[f32; 3]>,
    /// Placement to face, at its position in the same scope.
    pub target_placement_id: Option<String>,
    /// Camera position of an evaluated cut frame to face.
    pub camera: Option<FaceCameraReq>,
}

/// The placement's local transform in scope: the anchor override's (if any) else the base one.
fn local_at(scene: &SceneDoc, at: Option<&CutAnchor>, id: &str) -> Result<Transform3D, ApiError> {
    let p = scene.placements.get(id).ok_or_else(|| rejected(ReconcileError::UnknownPlacement(id.into())))?;
    Ok(at.and_then(|a| a.placements.get(id)).and_then(|o| o.transform.clone()).unwrap_or_else(|| p.transform.clone()))
}

fn world_of(scene: &SceneDoc, id: &str, local: &Transform3D) -> Transform3D {
    match scene.placements[id].group.as_ref().and_then(|g| scene.groups.get(g)) {
        Some(g) => g.transform.compose(local),
        None => local.clone(),
    }
}

impl Service {
    pub fn face_placement(&self, placement_id: String, r: FacePlacementReq) -> ApiResult {
        if [r.point.is_some(), r.target_placement_id.is_some(), r.camera.is_some()].iter().filter(|b| **b).count() != 1 {
            return Err(ApiError::bad("give exactly one of point, target_placement_id or camera"));
        }
        if r.point.is_some_and(|p| !p.iter().all(|v| v.is_finite())) {
            return Err(ApiError::bad("point must be finite"));
        }
        let at = anchor(&r.anchor)?;
        let _transition = self.transition.lock().unwrap();
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| rejected(ReconcileError::NoActiveScene))?;
        let cut = match (r.scope, &r.cut_id) {
            (FaceScope::Base, None) => None,
            (FaceScope::Base, Some(_)) => return Err(ApiError::bad("cut_id is only for scope cut")),
            (FaceScope::Cut, None) => return Err(ApiError::bad("scope cut needs cut_id")),
            (FaceScope::Cut, Some(id)) => Some(scene.cuts.iter().find(|c| &c.id == id).ok_or_else(|| rejected(ReconcileError::UnknownCut(id.clone())))?),
        };
        let anchor_def = cut.map(|c| c.anchor(at));
        // Positions as that anchor renders them: a `placement_path` beat can move a placement away from its authored position.
        let evaluated = cut.map(|c| state_at_anchor(&state, &c.id, at)).transpose().map_err(rejected)?;
        let pos_at = |id: &str, authored: Vec3Arr| evaluated.as_ref().and_then(|s| s.active_scene()?.world_transform(id)).map_or(authored, |t| t.pos);
        let local = local_at(scene, anchor_def, &placement_id)?;
        let mut world = world_of(scene, &placement_id, &local);
        world.pos = pos_at(&placement_id, world.pos);

        let target = match (r.point, &r.target_placement_id, &r.camera) {
            (Some(p), ..) => p,
            (_, Some(id), _) => pos_at(id, world_of(scene, id, &local_at(scene, anchor_def, id)?).pos),
            (.., Some(c)) => {
                let still = CaptureStillReq {
                    cut_id: c.cut_id.clone(),
                    anchor: c.anchor.clone(),
                    frame: c.frame,
                    overlay: false,
                    overlay_placements: None,
                    overlay_kinds: None,
                    photo: Default::default(),
                };
                still.evaluate(&state)?.0.active_camera.pos
            }
            _ => unreachable!("exactly one target checked above"),
        };
        let asset_forward = state.library.get(&scene.placements[&placement_id].asset_id).and_then(|a| a.forward_axis);
        let forward = asset_forward.unwrap_or([0.0, 0.0, 1.0]);
        let turned = world
            .yawed_to(forward, target)
            .ok_or_else(|| ApiError::bad("the target is straight above or below the placement (or its forward axis is vertical): no heading to face"))?;
        let group = scene.placements[&placement_id].group.as_ref().and_then(|g| scene.groups.get(g));
        // Only the rotation changes; position and scale stay exactly as authored in group-local space. The local Euler triple is
        // kept continuous with the authored one, so a cut interpolating towards it turns rather than tumbles.
        let rot = group.map_or(turned.rot, |g| ragatta_core::group::rot_near(g.transform.local_of(&turned).rot, local.rot));
        let transform = Transform3D { rot, ..local };
        let scene_id = scene.id.clone();
        let fallback = asset_forward.is_none();
        let mut out = json!({"placementId":placement_id,"scope":r.scope,"transform":transform,"forwardAxis":forward,"forwardAxisFallback":fallback});
        match cut {
            None => {
                self.dispatch_locked(Diff::UpdateTransform { scene_id, placement_id, transform })?;
            }
            Some(cut) => {
                let warnings = path_warnings(scene, cut, PathScope::Transform(&placement_id, at));
                let old = cut.anchor(at).placements.get(&placement_id).cloned().unwrap_or_default();
                let ovr = PlacementOverride { transform: Some(transform), ..old };
                (out["cutId"], out["anchor"], out["warnings"]) = (json!(cut.id), json!(at), json!(warnings));
                self.dispatch_locked(Diff::SetCutOverride { cut_id: cut.id.clone(), anchor: at, placement_id, ovr: Some(ovr) })?;
            }
        }
        Ok(out)
    }
}
