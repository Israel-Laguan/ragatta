//! Export both evaluated anchors of every cut from one immutable snapshot.
use super::*;

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ContactSheetReq {
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// pbr | cel | depth | mask (default: active pass)
    #[schemars(with = "Option<PhotoPass>")]
    pub pass: Option<String>,
    /// Relative directory below the server output directory.
    pub out_dir: Option<String>,
}

impl Service {
    pub fn export_contact_sheet(&self, r: ContactSheetReq) -> ApiResult {
        let state = self.bus.state();
        let scene = state.active_scene().ok_or_else(|| ApiError::new(409, "noActiveScene", "load a scene first"))?;
        let width = r.width.unwrap_or(scene.render_width);
        let height = r.height.unwrap_or(scene.render_height);
        let pass = r.pass.as_deref().map(|p| parse_enum("pass", p)).transpose()?.unwrap_or(state.render_pass);
        let _guard = self.sheet_lock.lock().unwrap();
        let dir = self.output_path(&r.out_dir.unwrap_or_else(|| "contact-sheet".into()))?;
        let ids: Vec<_> = scene.cuts.iter().map(|c| c.id.clone()).collect();
        if ids.is_empty() || ids.len() > MAX_SEQUENCE_IMAGES as usize / 2 {
            return Err(ApiError::bad(format!("a contact sheet requires 1..={} cuts", MAX_SEQUENCE_IMAGES / 2)));
        }
        let mut seen = std::collections::HashSet::new();
        for id in &ids {
            if Path::new(id).file_name() != Some(id.as_ref()) || id.contains(['\\', '\0']) || !seen.insert(id) {
                return Err(ApiError::bad("cut ids must be unique single file names"));
            }
        }
        ragatta_capture::sheet::check_size(width, height, ids.len()).map_err(ApiError::bad)?;
        let frame_path = |id: &str, label: &str| dir.join(format!("{id}-{label}-{}.png", pass.tag()));
        for file in ["contact-sheet.png", "contact-sheet.html"] {
            Self::check_destination(&dir.join(file))?;
        }
        for id in &ids {
            for label in ["start", "end"] {
                Self::check_destination(&frame_path(id, label))?;
            }
        }
        for id in &ids {
            for (anchor, label) in [(CutAnchorMode::Start, "start"), (CutAnchorMode::End, "end")] {
                let at = state_at_anchor(&state, id, anchor).map_err(rejected)?;
                let out_path = frame_path(id, label);
                self.engine.capture(at, CaptureRequest { width, height, pass, out_path })?;
            }
        }
        ragatta_capture::sheet::write(&dir, &ids, pass.tag()).map_err(|e| ApiError::new(500, "capture", e))?;
        Ok(json!({"html":dir.join("contact-sheet.html"), "png":dir.join("contact-sheet.png"), "cutIds":ids}))
    }
}
