//! MCP server (stdio). Tool names and semantics mirror the REST routes (docs/ai-api.md §2).

use crate::service::*;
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
pub struct CutTool {
    pub id: String,
    /// start (default) | end
    pub anchor: Option<String>,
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

    async fn blocking(&self, f: impl FnOnce(&Service) -> ApiResult + Send + 'static) -> Result<CallToolResult, ErrorData> {
        let svc = self.svc.clone();
        let r = tokio::task::spawn_blocking(move || f(&svc)).await.map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        out(r)
    }
}

#[tool_router]
impl RagattaMcp {
    #[tool(
        description = "List library glTF assets with id, kind, poses, clips, material_slots, bone_tags, memory footprint and attribution (author, license, source_url) when the asset has one."
    )]
    async fn list_assets(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.list_assets())
    }

    #[tool(description = "Import a server-local .glb/.gltf (incl. Three.js GLTFExporter output) into the content-addressed library.")]
    async fn import_asset(&self, Parameters(r): Parameters<ImportAssetReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.import_asset(r)).await
    }

    #[tool(description = "Return the active SceneDoc, active cut, Photo-Mode camera, render pass and effective placements.")]
    async fn get_scene(&self) -> Result<CallToolResult, ErrorData> {
        out(self.svc.get_scene())
    }

    #[tool(description = "Load a scene.json manifest (server-local `path` or inline `scene`) into the compositor.")]
    async fn load_scene(&self, Parameters(r): Parameters<LoadSceneReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.load_scene(r))
    }

    #[tool(description = "Instantiate a library asset into the active scene (asset_id, transform, pose_or_anim, material_overrides).")]
    async fn add_placement(&self, Parameters(r): Parameters<AddPlacementReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.add_placement(r))
    }

    #[tool(description = "Move/rotate/scale a placement, change its pose, toggle visibility, or override material slots.")]
    async fn update_placement(&self, Parameters(r): Parameters<UpdatePlacementTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.update_placement(r.id, r.update))
    }

    #[tool(description = "Remove a placement from the active scene.")]
    async fn remove_placement(&self, Parameters(r): Parameters<IdReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.remove_placement(r.id))
    }

    #[tool(description = "Move the Photo-Mode camera (pos, target, focal_length_mm 24-135 typical, roll_deg, render_pass).")]
    async fn set_camera(&self, Parameters(r): Parameters<SetCameraReq>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.set_camera(r))
    }

    #[tool(description = "Jump to a Cut's start or end anchor (camera + placement overrides).")]
    async fn switch_cut(&self, Parameters(r): Parameters<CutTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.switch_cut(r.id, CutAnchorReq { anchor: r.anchor }))
    }

    #[tool(description = "Persist the current Photo-Mode camera into a Cut's start or end anchor.")]
    async fn save_camera_to_cut(&self, Parameters(r): Parameters<CutTool>) -> Result<CallToolResult, ErrorData> {
        out(self.svc.save_camera_to_cut(r.id, CutAnchorReq { anchor: r.anchor }))
    }

    #[tool(description = "Deterministically render a photo (width, height, pass: pbr|mask, out_path relative .png); returns {path,width,height,sha256}.")]
    async fn capture_photo(&self, Parameters(r): Parameters<CapturePhotoReq>) -> Result<CallToolResult, ErrorData> {
        self.blocking(move |s| s.capture_photo(r)).await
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
