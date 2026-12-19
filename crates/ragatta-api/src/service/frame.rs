//! T-060: read-only frame report for an evaluated cut frame.
use super::capture::CaptureStillReq;
use super::*;
use ragatta_capture::frame;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FrameReportReq {
    pub cut_id: String,
    /// start (default) or end. Mutually exclusive with frame.
    pub anchor: Option<String>,
    /// Zero-based frame within the cut.
    pub frame: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Include the rig's bilateral shoulder, elbow, hip, knee and ankle joints.
    #[serde(default)]
    pub include_body_landmarks: bool,
}

impl Service {
    /// One report record per effective placement of `state` as the renderer sees it at `width` x `height`.
    pub(crate) fn observe_frame(&self, state: &AppState, width: u32, height: u32, include_body: bool) -> Result<Vec<Value>, ApiError> {
        let observed = self.engine.observe(state.clone(), width, height)?;
        Ok(frame::report_with_body(&state.active_camera, width, height, &observed, include_body))
    }

    /// Selection and default size follow `capture_still`. Nothing is written and no scene state changes.
    pub fn frame_report(&self, r: FrameReportReq) -> ApiResult {
        let (width, height) = (r.width, r.height);
        let still = CaptureStillReq {
            cut_id: r.cut_id,
            anchor: r.anchor,
            frame: r.frame,
            overlay: false,
            overlay_placements: None,
            overlay_kinds: None,
            photo: CapturePhotoReq { width, height, ..Default::default() },
        };
        let (state, frame) = still.evaluate(&self.bus.state())?;
        let scene = state.active_scene().ok_or_else(|| rejected(ReconcileError::NoActiveScene))?;
        let (width, height) = (width.unwrap_or(scene.render_width), height.unwrap_or(scene.render_height));
        let placements = self.observe_frame(&state, width, height, r.include_body_landmarks)?;
        Ok(json!({"cutId":still.cut_id,"frame":frame,"width":width,"height":height,"placements":placements}))
    }
}
