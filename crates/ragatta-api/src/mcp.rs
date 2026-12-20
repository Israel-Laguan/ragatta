//! MCP server (stdio). Tool names and semantics mirror the REST routes (docs/ai-api.md §2).

use crate::service::*;
use base64::prelude::{BASE64_STANDARD, Engine as _};
use rmcp::{
    ErrorData, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Clone)]
pub struct RagattaMcp {
    svc: Arc<Service>,
    #[allow(dead_code, reason = "read by the tool_handler macro")]
    tool_router: ToolRouter<Self>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct IdReq {
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdatePlacementTool {
    pub id: String,
    #[serde(flatten)]
    pub update: UpdatePlacementReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpsertGroupTool {
    pub id: String,
    #[serde(flatten)]
    pub group: UpsertGroupReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpsertActionTool {
    pub id: String,
    #[serde(flatten)]
    pub action: UpsertActionReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RemoveGroupTool {
    pub id: String,
    #[serde(flatten)]
    pub remove: RemoveGroupReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CutTool {
    pub id: String,
    /// start (default) | end
    pub anchor: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CutCloneTool {
    pub id: String,
    #[serde(flatten)]
    pub clone: CloneCutReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CutPatchTool {
    pub id: String,
    #[serde(flatten)]
    pub patch: PatchCutReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetCutOverrideTool {
    /// The cut's id.
    pub id: String,
    pub placement_id: String,
    #[serde(flatten)]
    pub set: SetCutOverrideReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CutBulkTool {
    /// The cut's id.
    pub id: String,
    #[serde(flatten)]
    pub bulk: BulkCutOverrideReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FrameCutTool {
    /// The cut's id.
    pub id: String,
    #[serde(flatten)]
    pub frame: FrameCutReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FacePlacementTool {
    /// The placement to turn.
    pub id: String,
    #[serde(flatten)]
    pub face: FacePlacementReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RebakeCharacterTool {
    pub id: String,
    #[serde(flatten)]
    pub req: RebakeCharacterReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetCharacterTool {
    pub id: String,
    #[serde(flatten)]
    pub req: SetCharacterReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetPlacementAssetTool {
    pub id: String,
    #[serde(flatten)]
    pub req: SetPlacementAssetReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpsertCanonicalPoseTool {
    pub id: String,
    #[serde(flatten)]
    pub req: UpsertCanonicalPoseReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpsertPoseTool {
    /// The asset's id.
    pub id: String,
    /// The pose's id (a placement shows it through `pose_or_anim`).
    pub pose_id: String,
    #[serde(flatten)]
    pub pose: UpsertPoseReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpsertAssemblyTool {
    /// The library asset (the skeleton's rig) that gets the assembly.
    pub id: String,
    /// `{skeleton, slots:{slot:{variants:{id:{kind:"skin"|"node", sourceUri|node, provenance:{author,sourceUrl,version,license}}}}}, materials?}`.
    pub assembly: serde_json::Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetAssemblyChoiceTool {
    /// The placement.
    pub id: String,
    #[serde(flatten)]
    pub choice: SetAssemblyChoiceReq,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpsertBeatReq {
    pub cut_id: String,
    /// The beat object; see the tool description for the kinds.
    pub beat: serde_json::Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RemoveBeatReq {
    pub cut_id: String,
    pub beat_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CaptureTool<T> {
    #[serde(flatten)]
    pub request: T,
    /// Skip reading the PNG and return only the full-resolution file metadata.
    #[serde(default)]
    pub path_only: bool,
}

fn out(r: ApiResult) -> Result<CallToolResult, ErrorData> {
    Ok(match r {
        Ok(v) => CallToolResult::success(vec![ContentBlock::text(v.to_string())]),
        // Tool-level errors are visible to the agent, including structured ResourceBlockReason JSON.
        Err(e) => CallToolResult::error(vec![ContentBlock::text(e.body.to_string())]),
    })
}

impl RagattaMcp {
    pub fn new(svc: Arc<Service>) -> Self {
        Self { svc, tool_router: Self::tool_router() }
    }

    async fn capture(&self, shot: Shot, path_only: bool) -> Result<CallToolResult, ErrorData> {
        let svc = self.svc.clone();
        let result =
            tokio::task::spawn_blocking(move || svc.capture_one(shot, !path_only)).await.map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        match result {
            Ok((metadata, png)) => {
                let mut content = vec![ContentBlock::text(metadata.to_string())];
                if let Some(png) = png {
                    content.push(ContentBlock::image(BASE64_STANDARD.encode(png), "image/png"));
                }
                Ok(CallToolResult::success(content))
            }
            Err(e) => out(Err(e)),
        }
    }

    async fn blocking(&self, f: impl FnOnce(&Service) -> ApiResult + Send + 'static) -> Result<CallToolResult, ErrorData> {
        let svc = self.svc.clone();
        let r = tokio::task::spawn_blocking(move || f(&svc)).await.map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        out(r)
    }
}

#[tool_router]
impl RagattaMcp {
    #[tool(
        description = "List library glTF assets with id, kind, poses, clips, morphTargets, material_slots, bone_tags, memory footprint and attribution (author, license, source_url) when the asset has one. Built-ins: builtin:box (a unit cube) and builtin:sprite (FX-SPRITE: a camera-facing unit quad for flashes and smoke; its color slot is a PNG path, alpha-blended, or a #RRGGBB colour)."
    )]
    async fn list_assets(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.list_assets())
    }

    #[tool(description = "Import a server-local .glb/.gltf (incl. Three.js GLTFExporter output) into the content-addressed library.")]
    async fn import_asset(&self, Parameters(r): Parameters<ImportAssetReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.import_asset(r)).await
    }

    #[tool(
        description = "Inspect a library asset by asset_id or a server-local glTF by path. Optional positive target_height_m returns recommendedUnitScale (for asset unitScale), recommendedScaleTarget, and recommendedPlacementScale (null for unavailable height) without modifying the asset. Returns selectable nodes, mesh/armature relationships, transformed bounds, boundsPose, optional bindPoseWarning, per-node groundingBounds, height, clip durations, morphTargets, forward-axis availability and attribution."
    )]
    async fn inspect_asset(&self, Parameters(r): Parameters<InspectAssetReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.inspect_asset(r)).await
    }

    #[tool(description = "Return the active SceneDoc, active cut, Photo-Mode camera, render pass and effective placements and lights.")]
    async fn get_scene(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.get_scene())
    }

    #[tool(description = "Return compact active-scene settings and counts without the manifest or effective placement list.")]
    async fn get_scene_summary(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.get_scene_summary())
    }

    #[tool(
        description = "Inspect only requested placements, groups, cuts and/or lights by ID. Placements include authored and effective values for the selected cut anchor; provide at least one ID."
    )]
    async fn inspect_scene(&self, Parameters(r): Parameters<InspectSceneReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.inspect_scene(r))
    }

    #[tool(description = "Load a scene.json manifest (server-local `path` or inline `scene`) into the compositor.")]
    async fn load_scene(&self, Parameters(r): Parameters<LoadSceneReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.load_scene(r)).await
    }

    #[tool(
        description = "Export the active scene, its library entries, available glTF files and attribution to a new directory under the configured output root. Returns unresolved dependencies; does not change or save the active session."
    )]
    async fn export_scene(&self, Parameters(r): Parameters<ExportSceneReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.export_scene(r)).await
    }

    #[tool(
        description = "Instantiate a library asset into the active scene (asset_id, transform, pose_or_anim, material_overrides, morph_weights?, pose_variation?). morph_weights { name: weight } sets named (or target<index>) morph target weights on base and rebound garment meshes. pose_variation { seed, maxDeg, joints } adds seeded per-axis Euler offsets (degrees, canonical bone names) on top of the pose or clip, drawn from the seed and the placement id. A material_overrides #RRGGBB value replaces a textured slot's texture; a file path sets the texture. For a builtin:sprite set material_overrides.color to a PNG and scale [w,h,1] to its size in metres; it always faces the capture camera (its rotation is ignored)."
    )]
    async fn add_placement(&self, Parameters(r): Parameters<AddPlacementReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.add_placement(r))
    }

    #[tool(
        description = "Edit a base placement transform, pose, visibility, materials, morph_weights or pose_variation. morph_weights { name: weight } replaces the placement's morph target weights on base and rebound garment meshes ({} clears them; omitted leaves them unchanged). anim_time_sec alone seeks its current clip in seconds modulo duration. Static or frozen poses cannot be sought. pose_variation { seed, maxDeg (0..=180), joints (canonical bones) } sets seeded per-axis Euler offsets drawn from the seed and the placement id, added to its group's and layered on the pose or clip without changing clip time; null clears it. sockets [{ joint, placementId, offsetM?, rotDeg? }] attach other placements to this one's joints (canonical bone names, offsets in metres along the joint's axes; [] removes them). look_at { target: [x,y,z] | \"placement:bone\", joints? (default [neck, head]), weight? (0..=1) } turns the head chain toward the target; aim_at { joint, target, axis? (+X..-Z, default +Y) } points one bone's axis at it. Both apply after the pose, variation and clip and never move the body; null clears them. Unknown placements or joints, and dependency cycles, are rejected. A socketed builtin:sprite follows the joint but keeps facing the camera."
    )]
    async fn update_placement(&self, Parameters(r): Parameters<UpdatePlacementTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.update_placement(r.id, r.update))
    }

    #[tool(
        description = "Apply typed updates to several placements in one atomic edit. `updates` contains objects with `id` and the same optional fields as update_placement. A failed update changes nothing; a successful call that changes anything is one undo step."
    )]
    async fn update_placements(&self, Parameters(r): Parameters<UpdatePlacementsReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.update_placements(r))
    }

    #[tool(
        description = "Move a placement vertically so the lowest point of its transformed glTF bounds touches y=0. Accounts for source-node bounds, unit scale, pivot, rotation, scale and group transform; one undoable edit."
    )]
    async fn snap_to_ground(&self, Parameters(r): Parameters<SnapToGroundReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.snap_to_ground(r)).await
    }

    #[tool(description = "Remove a placement from the active scene.")]
    async fn remove_placement(&self, Parameters(r): Parameters<IdReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.remove_placement(r.id))
    }

    #[tool(description = "Remove several placements from the active scene at once (ids). All or nothing, one undo step.")]
    async fn remove_placements(&self, Parameters(r): Parameters<RemovePlacementsReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.remove_placements(r))
    }

    #[tool(description = "List the active scene's groups with their transform and member placement ids.")]
    async fn list_groups(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.list_groups())
    }

    #[tool(
        description = "Create or update a group (id, name?, transform?, visible?, members?). A group is one level deep: it holds placements, whose own transform becomes local to it, so moving the group moves them. members is the full member list; joining and leaving keep each placement's world transform. A hidden group (visible=false) hides its members. pose_variation { seed, maxDeg, joints } gives every member seeded joint offsets drawn per member id and added to the member's own (null clears it; a joint a member's rig lacks is skipped). Atomic, one undo step."
    )]
    async fn upsert_group(&self, Parameters(r): Parameters<UpsertGroupTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.upsert_group(r.id, r.group))
    }

    #[tool(description = "Delete a group (id). delete_members=true deletes its placements too; otherwise they are ungrouped and keep their world transform.")]
    async fn remove_group(&self, Parameters(r): Parameters<RemoveGroupTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.remove_group(r.id, r.remove))
    }

    #[tool(
        description = "List the active scene's shared actions (id -> ordered placement_path beats) with warnings: action_ref beats naming a missing action (actionMissing, dormant) and path conflicts of shared paths in each cut's local frames."
    )]
    async fn list_actions(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.list_actions())
    }

    #[tool(
        description = "Create or replace a shared action (id, beats). beats is an ordered list of placement_path beats in the action's own source frames; nested action_ref and other kinds are rejected. Cuts play it with an action_ref beat {kind:'action_ref',id,startFrame,endFrame,actionId,sourceStartFrame?} at source frame sourceStartFrame + frame - startFrame, in place in the cut's beat order (later active paths win); cameras, shake and timing stay per cut. Saved with the scene. Undoable."
    )]
    async fn upsert_action(&self, Parameters(r): Parameters<UpsertActionTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.upsert_action(r.id, r.action))
    }

    #[tool(description = "Remove a shared action (id). action_ref beats naming it stay in their cuts, dormant, and are reported as actionMissing. Undoable.")]
    async fn remove_action(&self, Parameters(r): Parameters<IdReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.remove_action(r.id))
    }

    #[tool(description = "Move the Photo-Mode camera (pos, target, focal_length_mm 24-135 typical, roll_deg, render_pass).")]
    async fn set_camera(&self, Parameters(r): Parameters<SetCameraReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.set_camera(r))
    }

    #[tool(description = "Jump to a Cut's start or end anchor (camera, placement and light overrides).")]
    async fn switch_cut(&self, Parameters(r): Parameters<CutTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.switch_cut(r.id, CutAnchorReq { anchor: r.anchor }))
    }

    #[tool(description = "Persist the current Photo-Mode camera into a Cut's start or end anchor.")]
    async fn save_camera_to_cut(&self, Parameters(r): Parameters<CutTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.save_camera_to_cut(r.id, CutAnchorReq { anchor: r.anchor }))
    }

    #[tool(
        description = "Set or clear how one placement looks at one anchor of a cut (id = cut id, placement_id, anchor = start (default) | end). Give visible, transform {pos,rot,scale}, pose_or_anim and/or morph_weights to set them (fields you omit keep their value; a transform is replaced as a whole, so an omitted rot is [0,0,0] and scale [1,1,1]), or clear=true to delete the placement's override at that anchor. The cut interpolates between its anchors (position, rotation, scale and morph_weights linearly; visibility, pose, sockets, look_at and aim_at switch at the midpoint). sockets, look_at and aim_at take the update_placement shapes; [] or null removes the base value at that anchor, {} clears morph_weights at that anchor, and unset falls back to the base. Check warnings for placement_path beats that replace the local position. visible toggles a builtin:sprite FX per cut. Undoable."
    )]
    async fn set_cut_override(&self, Parameters(r): Parameters<SetCutOverrideTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.set_cut_override(r.id, r.placement_id, r.set))
    }

    #[tool(
        description = "Apply one edit to many placements at one anchor of a cut, in one undoable step (id = cut id, anchor = start (default) | end). Select with placement_ids or group_id (exactly one). Give translate [dx,dy,dz] (world-space, added to each placement's position at that anchor; stored group-local), pose_or_anim and/or visible; other override fields keep their value. All or nothing: one bad placement changes nothing. Base placements and other cuts are untouched. Returns {cutId, anchor, placementIds, overrides, warnings}."
    )]
    async fn apply_cut_overrides(&self, Parameters(r): Parameters<CutBulkTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.apply_cut_overrides(r.id, r.bulk))
    }

    #[tool(
        description = "Turn a placement's body (world yaw only) to face a point [x,y,z], target_placement_id, or camera {cut_id, anchor|frame}. scope: base (edit the placement) | cut (edit its override at cut_id's anchor). Uses the asset's forwardAxis, else local +Z (forwardAxisFallback=true). Pitch, roll, position and scale stay as authored. A target straight above or below fails without changes. Undoable."
    )]
    async fn face_placement(&self, Parameters(r): Parameters<FacePlacementTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.face_placement(r.id, r.face))
    }

    #[tool(
        description = "Solve and save a static camera for one cut anchor (id = cut id, anchor = start (default) | end; frame selects the evaluated state and then needs anchor). targets: [{placement_id, screen_u, screen_v, torso_height_frac?, landmark?}] (normalized, origin top-left; default point is the silhouette centre). margin (default 0.05). pov_placement_id puts the camera at that character's eyes (else head; error if neither) and solves only the aim; otherwise the position is solved and the view direction kept. Lens and roll are kept. Saves the last round's camera even when constraints are unmet; see diagnostics {eyeSource, residuals, marginViolations, achievableMargins, conflicts, headClearance: ok|clipped|unverified (bone-estimated head top)|unavailable, rounds}. Undoable."
    )]
    async fn frame_cut(&self, Parameters(r): Parameters<FrameCutTool>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.frame_cut(r.id, r.frame)).await
    }

    #[tool(description = "List cuts in order with compact metadata, beat and override counts, and the selected-cut flag.")]
    async fn list_cuts(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.list_cuts())
    }

    #[tool(
        description = "Inspect one cut by id. Returns its complete authored definition and warnings: placement-path conflicts and `animSampleIgnored` for anchor clip samples that have no effect."
    )]
    async fn inspect_cut(&self, Parameters(r): Parameters<IdReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.inspect_cut(&r.id))
    }

    #[tool(
        description = "Clone a complete cut, including both anchors, beats and placement samples. Optional `new_id`; otherwise uses the first free `<id>_<number>`. The clone is appended to cut order."
    )]
    async fn clone_cut(&self, Parameters(r): Parameters<CutCloneTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.clone_cut(r.id, r.clone))
    }

    #[tool(
        description = "Patch cut metadata only: `name`, `order`, `duration_frames`, and/or `deterministic_seed`. Unspecified fields, anchors and beats stay unchanged. Use the anchor-specific camera and placement tools for anchor edits."
    )]
    async fn patch_cut(&self, Parameters(r): Parameters<CutPatchTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.patch_cut(r.id, r.patch))
    }

    #[tool(
        description = "Create or edit a named pose of a library asset (id = asset id, pose_id, label?, bone_overrides?, root_offset?, source_clip?, sample_time_sec?, replace?). bone_overrides maps a bone name (through the asset's boneMap) to local Euler XYZ degrees [x,y,z]: listed bones are set, others keep their value, null removes one. source_clip names one of the asset's clips: the pose is that clip with the overrides layered on top; add sample_time_sec to freeze it. Omitted, a new or replaced pose keeps playing, changing source_clip unfreezes an edited pose, and any other edit keeps the current value. replace=true starts from an empty pose (the label is kept). root_offset is in the root node's local space. A placement shows the pose through pose_or_anim. The edit is a scene-local pose in the active scene (poseOverrides): it starts from the scene's pose of that id, else the library's, shadows the library pose, is saved with the session (autosave when attached, else save_session) and is never written to the library file. Validated against the rig and undoable; needs an active scene."
    )]
    async fn upsert_pose(&self, Parameters(r): Parameters<UpsertPoseTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.upsert_pose(r.id, r.pose_id, r.pose))
    }

    #[tool(description = "Auto-generate a canonical RigProfile for a library asset from its glTF rest pose and boneMap (T-091). Undoable.")]
    async fn generate_rig_profile(&self, Parameters(r): Parameters<IdReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.generate_rig_profile(r.id)).await
    }

    #[tool(description = "Run independent FK verification on a profiled asset against a canonical pose or clip (T-091).")]
    async fn check_canonical_fk(&self, Parameters(r): Parameters<CheckCanonicalFkReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.check_canonical_fk(r)).await
    }

    #[tool(
        description = "Create or replace a reusable canonical pose in the active scene, from quaternion rotations or S-013 Euler JSON (T-090/T-092). Undoable."
    )]
    async fn upsert_canonical_pose(&self, Parameters(r): Parameters<UpsertCanonicalPoseTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.upsert_canonical_pose(r.id, r.req))
    }

    #[tool(description = "Import a glTF animation into a reusable canonical clip in the active scene (T-092). Undoable.")]
    async fn import_canonical_clip(&self, Parameters(r): Parameters<ImportCanonicalClipReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.import_canonical_clip(r)).await
    }

    #[tool(description = "Rebake a profiled character and its skinned garments to new height/arms/legs proportions (T-093).")]
    async fn rebake_character(&self, Parameters(r): Parameters<RebakeCharacterTool>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.rebake_character(r.id, r.req)).await
    }

    #[tool(description = "List reusable characters with active scene edits applied.")]
    async fn list_characters(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.list_characters())
    }

    #[tool(description = "Create or replace a scene-local character definition shadowing the library identity. Undoable.")]
    async fn upsert_character(&self, Parameters(r): Parameters<ragatta_core::CharacterDef>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.upsert_character(r)).await
    }

    #[tool(description = "Assign a reusable character to a placement, or detach with null. Undoable.")]
    async fn set_placement_character(&self, Parameters(r): Parameters<SetCharacterTool>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.set_placement_character(r.id, r.req)).await
    }

    #[tool(description = "Switch a placement to another library asset (e.g. a rebaked character) (T-093). Undoable.")]
    async fn set_placement_asset(&self, Parameters(r): Parameters<SetPlacementAssetTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.set_placement_asset(r.id, r.req))
    }

    #[tool(
        description = "Create or replace the character assembly of a library asset in the active scene (id, assembly). Scene-local like upsert_pose: it shadows the library assembly, is saved with the session and is never written to the library file. An assembly is {skeleton, slots:{slot:{variants:{variantId:component}}}, materials?:{slot:{variantId:'#RRGGBB'|texture}}}; a component is {kind:'skin', sourceUri, provenance} (a skinned glTF rebound onto the asset's skeleton) or {kind:'node', node, provenance} (a node of the asset's own glTF shown or hidden). Every component needs provenance {author, sourceUrl, version, license}; the license must be in the active scene's allowlist (default CC0-1.0, CC-BY-4.0; see set_license_allowlist). Nothing is changed when validation fails. Undoable."
    )]
    async fn upsert_assembly(&self, Parameters(r): Parameters<UpsertAssemblyTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.upsert_assembly(r.id, r.assembly))
    }

    #[tool(
        description = "Choose the variant a placement wears in an assembly slot (id = placement id, slot, variant). Slots and variants come from the placement's asset assembly; unchosen slots wear their first variant. Each placement keeps its own choices, saved with the session and exported with the scene. Needs an active scene. Undoable."
    )]
    async fn set_assembly_choice(&self, Parameters(r): Parameters<SetAssemblyChoiceTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.set_assembly_choice(r.id, r.choice))
    }

    #[tool(
        description = "Replace the active scene's licence allowlist for assembly components (licenses: [string]). Default when never set: CC0-1.0 and CC-BY-4.0. Applies to later upsert_assembly calls; existing assemblies are not re-checked. Needs an active scene. Undoable."
    )]
    async fn set_license_allowlist(&self, Parameters(r): Parameters<SetLicenseAllowlistReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.set_license_allowlist(r))
    }

    #[tool(
        description = "List the saved sessions (scene manifests in the sessions directory): {dir, current, sessions:[name], revisions:{name: contentHash}}."
    )]
    async fn list_sessions(&self) -> Result<CallToolResult, ErrorData> {
        self.blocking(|s| s.list_sessions()).await
    }

    #[tool(
        description = "Open a saved session (name) as the active scene. Set strict=true to reject unresolved library IDs, models, worn garments or their side files without changing the active session. One undoable LoadScene."
    )]
    async fn open_session(&self, Parameters(r): Parameters<OpenSessionReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.open_session_with_options(r.name, r.strict)).await
    }

    #[tool(
        description = "Create a blank session (name: 1-64 of A-Z a-z 0-9 _ -; must not exist), write it to the sessions directory and make it the active scene. Undoable."
    )]
    async fn new_session(&self, Parameters(r): Parameters<SessionReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.new_session(r.name)).await
    }

    #[tool(
        description = "Save the active scene as session `name` (atomic write; replaces that session if it exists). Pass the current revision from list/open/save to reject a stale save."
    )]
    async fn save_session(&self, Parameters(r): Parameters<SaveSessionReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.save_session_with_revision(r.name, r.revision)).await
    }

    #[tool(description = "Copy session `name` to a new session `to` (must not exist). Does not open it.")]
    async fn duplicate_session(&self, Parameters(r): Parameters<DuplicateSessionReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.duplicate_session(r.name, r.to)).await
    }

    #[tool(
        description = "List a cut's timeline beats. Beats run over startFrame..=endFrame of the cut, on top of the start/end interpolation (id). Includes path conflict and camera_follow warnings."
    )]
    async fn list_beats(&self, Parameters(r): Parameters<IdReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.list_beats(&r.id))
    }

    #[tool(
        description = "Add or replace (same id) a beat on a cut. beat is one of {kind:'light',id,startFrame,endFrame,lightId,intensity:[from,to]?,colorHex:['#rrggbb','#rrggbb']?}, {kind:'camera_shake',id,startFrame,endFrame,amplitudeM,amplitudeRollDeg?,frequencyHz} (noise is seeded by the cut's deterministicSeed), {kind:'placement_path',id,startFrame,endFrame,placementId,waypoints:[[x,y,z],...],speedMetersPerSec} (replaces local position, holds at the last waypoint, warns on anchor conflicts), {kind:'particles',id,startFrame,endFrame,origin:[x,y,z],ratePerSec?,lifetimeSec?,speedMetersPerSec?,gravityMps2?,sizeM?,colorHex?} (seeded burst of camera-facing quads in the pbr pass, none outside the frame range; ratePerSec*lifetimeSec at most 5000 per beat, and all beats together show at most 5000 particles per frame, cut in list order, so a later overlapping beat can lose its particles), {kind:'action_ref',id,startFrame,endFrame,actionId,sourceStartFrame?} (plays a shared action, see upsert_action; dormant with an actionMissing warning while the action is missing), {kind:'camera_follow',id,startFrame,endFrame,placementId,offsetM:[x,y,z],lookOffsetM?:[x,y,z],lookAtPlacementId?} (camera at the placement's world position + offsetM, aimed at lookAtPlacementId, default the same placement, + lookOffsetM; applied after paths and group transforms, before shake; lens and roll stay interpolated; the last active follow wins; a missing placement leaves it dormant with a warning, and one active on an anchor frame warns that it replaces that anchor's camera). Other kinds are stored but not rendered. Undoable."
    )]
    async fn upsert_beat(&self, Parameters(r): Parameters<UpsertBeatReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.upsert_beat(r.cut_id, r.beat))
    }

    #[tool(description = "Remove a beat from a cut by id (cut_id, beat_id). Undoable.")]
    async fn remove_beat(&self, Parameters(r): Parameters<RemoveBeatReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.remove_beat(r.cut_id, r.beat_id))
    }

    #[tool(description = "Add or replace a complete scene light by id (directional or point).")]
    async fn upsert_light(&self, Parameters(r): Parameters<UpsertLightReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.upsert_light(r))
    }

    #[tool(description = "Remove a scene light by id. References in cuts become inactive.")]
    async fn remove_light(&self, Parameters(r): Parameters<IdReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.remove_light(r.id))
    }

    #[tool(
        description = "Add or replace a complete cut by id, including both anchors and beats. Each anchor's lights map overrides intensity and/or colorHex by scene light id before beats. Returns path conflict warnings."
    )]
    async fn upsert_cut(&self, Parameters(r): Parameters<UpsertCutReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.upsert_cut(r))
    }

    #[tool(description = "Remove a cut by id, including its anchors and beats.")]
    async fn remove_cut(&self, Parameters(r): Parameters<IdReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.remove_cut(r.id))
    }

    #[tool(description = "Add or replace a bone tag by id on a library asset (asset_id, tag). In memory only. Use sphere or cube for rendered markers.")]
    async fn upsert_bone_tag(&self, Parameters(r): Parameters<UpsertBoneTagReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.upsert_bone_tag(r))
    }

    #[tool(description = "Copy a base placement (id, optional new_id) 0.5 m along world X, keeping its group. One undo step.")]
    async fn clone_placement(&self, Parameters(r): Parameters<ClonePlacementReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.clone_placement(r))
    }

    #[tool(description = "Change the active render pass (pbr|cel|depth|mask) without moving the camera.")]
    async fn set_render_pass(&self, Parameters(r): Parameters<SetRenderPassReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.set_render_pass(r))
    }

    #[tool(description = "Undo one edit. Returns changed=false for empty history.")]
    async fn undo(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.undo())
    }

    #[tool(description = "Redo one undone edit. Returns changed=false for empty history.")]
    async fn redo(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.redo())
    }

    #[tool(
        description = "Render every cut's evaluated start and end into a contact sheet (width, height, pass, out_dir). Returns html and png paths and cutIds."
    )]
    async fn export_contact_sheet(&self, Parameters(r): Parameters<ContactSheetReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.export_contact_sheet(r)).await
    }

    #[tool(
        description = "Render a rig's axis test sheet (asset_id, bones?, angle_deg? = 45, width?, height?, out_dir?). Each canonical bone (default: every boneMap entry) is rotated by -angle and +angle about local X, Y and Z, through the boneMap exactly as a pose would be, one pbr render per probe of the asset alone at a 3/4 view. Rows are bone.axis, columns neg | pos. The active scene, library and undo history are unchanged. Returns html and png paths and probes [{ bone, axis, node, nodeAxes, neg, pos }] (nodeAxes: where the canonical unit axis lands on the rig's node)."
    )]
    async fn pose_test_sheet(&self, Parameters(r): Parameters<PoseTestSheetReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.pose_test_sheet(r)).await
    }

    #[tool(
        description = "Render the live camera (width, height, pass: pbr|cel|depth|mask, out_path relative .png). Returns full PNG metadata and a preview up to 512 px unless path_only=true."
    )]
    async fn capture_photo(&self, Parameters(r): Parameters<CaptureTool<CapturePhotoReq>>) -> Result<CallToolResult, ErrorData> {
        self.capture(Shot::Photo(r.request), r.path_only).await
    }

    #[tool(
        description = "Evaluate cut_id at anchor (start by default, or end) or frame without switching cuts. Pass: pbr|cel|depth|mask. Returns cutId, frame, PNG metadata, dependency and path warnings and a preview up to 512 px unless path_only=true."
    )]
    async fn capture_still(&self, Parameters(r): Parameters<CaptureTool<CaptureStillReq>>) -> Result<CallToolResult, ErrorData> {
        self.capture(Shot::Still(r.request), r.path_only).await
    }

    #[tool(
        description = "Read-only frame report for cut_id at anchor (start by default, or end) or frame (width, height default to the scene's). Returns {cutId, frame, width, height, placements:[{id, visible, screen:[u,v], bounds:{left,top,right,bottom}, height, visibleFraction, landmarks:{head,neck,hand.L,hand.R,eye.L,eye.R:{world,screen}}, headClipped, headTopMargin, headTopSource, torsoHeightFraction, unavailable}]} in normalized viewport units, origin top-left. Set include_body_landmarks to add upper_arm, forearm, thigh, shin and foot on each side. Unavailable values are null with the reason in `unavailable`."
    )]
    async fn frame_report(&self, Parameters(r): Parameters<FrameReportReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.frame_report(r)).await
    }

    #[tool(
        description = "Render the frames of a cut, interpolated between its start and end anchors (cut_id, passes: pbr|cel|depth|mask, from/to frame, width, height, out_dir relative). At most 600 images per call; per-frame progress goes to the log. Returns {cutId, frames:[{path,width,height,sha256}]}."
    )]
    async fn render_sequence(&self, Parameters(r): Parameters<RenderSequenceReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.render_sequence(r)).await
    }

    #[tool(description = "Live Linux telemetry: ram_used_mb, ram_available_mb, psi_memory_avg10, vram_used_mb, pressure_level.")]
    async fn get_resource_status(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.get_resource_status())
    }
}

#[tool_handler]
impl ServerHandler for RagattaMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }
}

#[cfg(test)]
mod tests;
