//! Single-image capture from the live camera or an evaluated cut snapshot.
use super::*;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CaptureStillReq {
    pub cut_id: String,
    /// start (default) or end. Mutually exclusive with frame.
    pub anchor: Option<String>,
    /// Zero-based frame within the cut.
    pub frame: Option<u32>,
    /// Draw a centre crosshair, thirds grid and each placement's box and ID from the frame report (default false; not for the depth pass).
    #[serde(default)]
    pub overlay: bool,
    /// Optional placement IDs to include in the overlay (requires overlay: true).
    #[serde(default)]
    pub overlay_placements: Option<Vec<String>>,
    /// Optional asset kinds to include in the overlay, e.g. ["Character"] (requires overlay: true).
    #[serde(default)]
    pub overlay_kinds: Option<Vec<String>>,
    #[serde(flatten)]
    pub photo: CapturePhotoReq,
}

pub(crate) enum Shot {
    Photo(CapturePhotoReq),
    Still(CaptureStillReq),
}

impl CaptureStillReq {
    pub(super) fn evaluate(&self, state: &AppState) -> Result<(AppState, u32), ApiError> {
        let scene = state.active_scene().ok_or_else(|| rejected(ReconcileError::NoActiveScene))?;
        if self.cut_id.trim().is_empty() || !Service::valid_cut_filename(&self.cut_id) {
            return Err(ApiError::bad("cut_id must be a single file name component"));
        }
        let mut matches = scene.cuts.iter().filter(|c| c.id == self.cut_id);
        let cut = matches.next().ok_or_else(|| rejected(ReconcileError::UnknownCut(self.cut_id.clone())))?;
        if matches.next().is_some() {
            return Err(ApiError::bad(format!("ambiguous cut_id: {}", self.cut_id)));
        }
        let frames = cut.duration_frames.max(1);
        let frame = match self.frame {
            Some(_) if self.anchor.is_some() => return Err(ApiError::bad("pass anchor or frame, not both")),
            Some(f) if f >= frames => return Err(ApiError::bad(format!("frame {f} must lie inside 0..{frames}"))),
            Some(f) => f,
            None => match anchor(&self.anchor)? {
                CutAnchorMode::Start => 0,
                CutAnchorMode::End => frames - 1,
            },
        };
        Ok((state_at(state, &self.cut_id, frame).map_err(rejected)?, frame))
    }
}

// The renderer can draw a placeholder or a bind pose for unresolved references.
// Check after evaluation and group visibility so only this shot's dependencies count.
fn dependency_warnings(state: &AppState) -> Vec<Value> {
    let mut warnings = Vec::new();
    let Some(scene) = state.active_scene() else { return warnings };
    for p in state.effective_placements().into_iter().filter(|p| p.visible) {
        let mut warn = |reason: &str, value: &str| {
            warnings.push(json!({"placementId":p.id,"assetId":p.asset_id,"reason":reason,"value":value}));
        };
        let Some(asset) = state.library.get(&p.asset_id) else {
            warn("missingAsset", &p.asset_id);
            continue;
        };
        match asset.source_uri.as_str() {
            "builtin:box" | "builtin:room" | "builtin:sprite" => {}
            uri if !Path::new(uri).is_file() => warn("missingSource", uri),
            _ => {}
        }
        // Asset import and pose edits already validate each named pose's source clip.
        if let Some(id) = &p.pose_or_anim
            && !scene.pose_ids(asset).any(|known| known == id)
        {
            warn("missingPoseOrClip", id);
        }
    }
    warnings
}

impl Service {
    pub fn capture_photo(&self, r: CapturePhotoReq) -> ApiResult {
        self.capture_one(Shot::Photo(r), false).map(|(metadata, _)| metadata)
    }

    pub fn capture_still(&self, r: CaptureStillReq) -> ApiResult {
        self.capture_one(Shot::Still(r), false).map(|(metadata, _)| metadata)
    }

    pub(crate) fn capture_one(&self, shot: Shot, preview: bool) -> Result<(Value, Option<Vec<u8>>), ApiError> {
        let state = self.bus.state();
        let (state, r, selection) = match shot {
            Shot::Photo(r) => (state, r, None),
            Shot::Still(r) => {
                if (r.overlay_placements.is_some() || r.overlay_kinds.is_some()) && !r.overlay {
                    return Err(ApiError::bad("overlay_placements and overlay_kinds require overlay: true"));
                }
                let overlay_kinds = r
                    .overlay_kinds
                    .as_ref()
                    .map(|kinds| kinds.iter().map(|k| parse_enum::<AssetKind>("overlay_kinds", k)).collect::<Result<Vec<_>, _>>())
                    .transpose()?;
                let (at, frame) = r.evaluate(&state)?;
                (at, r.photo, Some((r.cut_id, frame, r.overlay, r.overlay_placements, overlay_kinds)))
            }
        };
        let scene = state.active_scene().ok_or_else(|| rejected(ReconcileError::NoActiveScene))?;
        let pass = r.pass.as_deref().map(|p| parse_enum("pass", p)).transpose()?.unwrap_or(state.render_pass);
        let mut warnings = vec![];
        if let Some((id, frame, ..)) = &selection {
            warnings = dependency_warnings(&state);
            if let Some(cut) = scene.cuts.iter().find(|c| &c.id == id) {
                warnings.extend(beats::path_warnings(scene, cut, beats::PathScope::Frame(*frame)));
            }
        }
        let _guard = self.capture_write.lock().unwrap();
        let req = CaptureRequest {
            width: r.width.unwrap_or(scene.render_width),
            height: r.height.unwrap_or(scene.render_height),
            pass,
            out_path: self.resolve_out(r.out_path)?,
        };
        // Every failure after this point keeps the dependency warnings: they usually explain it.
        let with_warnings = |mut error: ApiError| {
            if !warnings.is_empty() {
                error.body["warnings"] = json!(warnings);
            }
            error
        };
        // The overlay is drawn from the report of this same evaluated state, observed before the state moves into the capture.
        let overlay = match &selection {
            Some((_, _, true, _, _)) if pass == RenderPassMode::Depth => return Err(ApiError::bad("overlay is not available for the depth pass")),
            Some((_, _, true, filter_ids, filter_kinds)) => {
                let mut placements = self.observe_frame(&state, req.width, req.height, false).map_err(&with_warnings)?;
                filter_overlay_placements(&mut placements, &state, filter_ids.as_deref(), filter_kinds.as_deref());
                Some(placements)
            }
            _ => None,
        };
        let mut result = self.engine.capture(state, req).map_err(|error| with_warnings(error.into()))?;
        if let Some(placements) = overlay {
            result.sha256 = draw_overlay(&result.path, &placements).map_err(&with_warnings)?;
        }
        self.bus.log.push("info", "photo captured", json!({"path":result.path,"sha256":result.sha256}));
        let mut metadata = serde_json::to_value(&result).expect("serializable");
        // Preview readback is optional. A saved PNG remains a successful capture.
        let png = preview.then(|| preview_png(&result.path, &result.sha256)).and_then(|image| match image {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                warnings.push(json!({"reason":"previewUnavailable","message":error.to_string()}));
                None
            }
        });
        if let Some((id, frame, ..)) = &selection {
            metadata["cutId"] = json!(id);
            metadata["frame"] = json!(frame);
        }
        if selection.is_some() || !warnings.is_empty() {
            metadata["warnings"] = Value::Array(warnings);
        }
        Ok((metadata, png))
    }
}

/// Filters frame-report entries for the capture overlay by placement ID and/or asset kind.
fn filter_overlay_placements(placements: &mut Vec<Value>, state: &AppState, ids: Option<&[String]>, kinds: Option<&[AssetKind]>) {
    if ids.is_none() && kinds.is_none() {
        return;
    }
    let scene = state.active_scene();
    placements.retain(|entry| {
        let Some(id) = entry.get("id").and_then(Value::as_str) else { return false };
        let id_ok = ids.is_none_or(|wanted| wanted.iter().any(|w| w == id));
        let kind_ok = kinds.is_none_or(|wanted| {
            scene.and_then(|s| s.placements.get(id)).and_then(|p| state.library.get(&p.asset_id)).is_some_and(|a| wanted.contains(&a.kind))
        });
        id_ok && kind_ok
    });
}

/// Draws the framing overlay onto the saved capture and returns the new file's SHA-256.
fn draw_overlay(path: &Path, placements: &[Value]) -> Result<String, ApiError> {
    let failed = |e: String| ApiError::new(500, "capture", format!("overlay failed: {e}"));
    let mut image = image::open(path).map_err(|e| failed(e.to_string()))?.to_rgba8();
    ragatta_capture::frame::draw_overlay(&mut image, placements);
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).map_err(|e| failed(e.to_string()))?;
    std::fs::write(path, png.get_ref()).map_err(|e| failed(e.to_string()))?;
    Ok(ragatta_capture::blob::sha256_hex(png.get_ref()))
}

fn preview_png(path: &Path, expected_sha256: &str) -> Result<Vec<u8>, String> {
    const LIMIT: u32 = 512;
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let actual_sha256 = ragatta_capture::blob::sha256_hex(&bytes);
    if actual_sha256 != expected_sha256 {
        return Err(format!("capture changed before preview readback (expected {expected_sha256}, found {actual_sha256})"));
    }
    let image = image::load_from_memory(&bytes).map_err(|error| error.to_string())?;
    let small = if image.width().max(image.height()) > LIMIT { image.thumbnail(LIMIT, LIMIT) } else { image };
    let mut png = std::io::Cursor::new(Vec::new());
    small.write_to(&mut png, image::ImageFormat::Png).map_err(|error| error.to_string())?;
    Ok(png.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_readback_requires_the_captured_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("capture.png");
        image::RgbaImage::new(8, 8).save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let digest = ragatta_capture::blob::sha256_hex(&bytes);

        assert!(preview_png(&path, &digest).is_ok());
        assert!(preview_png(&path, "different-capture").is_err());
    }
}
