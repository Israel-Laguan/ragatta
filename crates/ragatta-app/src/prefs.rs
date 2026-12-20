//! Saved app preferences, layout presets, grid snap, align helpers, and scene templates (T-077).

use bevy::prelude::*;
use ragatta_core::SceneDoc;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LayoutPreset {
    #[default]
    Standard,
    WideViewport,
    Storyboard,
}

impl LayoutPreset {
    fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::WideViewport => "WideViewport",
            Self::Storyboard => "Storyboard",
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "WideViewport" => Self::WideViewport,
            "Storyboard" => Self::Storyboard,
            _ => Self::Standard,
        }
    }
}

#[derive(Resource, Clone, Debug, PartialEq, Default)]
pub struct AppPrefs {
    pub grid_snap_m: Option<f32>,
    pub layout_preset: LayoutPreset,
}

impl AppPrefs {
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else { return Self::default() };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else { return Self::default() };
        Self {
            grid_snap_m: v.get("grid_snap_m").and_then(serde_json::Value::as_f64).map(|f| f as f32),
            layout_preset: v.get("layout_preset").and_then(serde_json::Value::as_str).map(LayoutPreset::parse).unwrap_or_default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let v = serde_json::json!({ "grid_snap_m": self.grid_snap_m, "layout_preset": self.layout_preset.as_str() });
        std::fs::write(path, serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }
}

pub fn snap_position(pos: [f32; 3], step: f32) -> [f32; 3] {
    if !step.is_finite() || step <= 0.0 {
        return pos;
    }
    [(pos[0] / step).round() * step, pos[1], (pos[2] / step).round() * step]
}

pub fn align_positions(positions: &[[f32; 3]], axis: usize) -> Vec<[f32; 3]> {
    if positions.is_empty() || axis >= 3 {
        return positions.to_vec();
    }
    let mean = positions.iter().map(|p| p[axis]).sum::<f32>() / positions.len() as f32;
    positions
        .iter()
        .map(|&p| {
            let mut out = p;
            out[axis] = mean;
            out
        })
        .collect()
}

pub fn scene_template(name: &str) -> SceneDoc {
    let camera = match name {
        "Studio Portrait" => serde_json::json!({ "pos": [0.0, 1.5, 2.4], "target": [0.0, 1.4, 0.0], "focalLengthMm": 85.0 }),
        "Two-Shot Clearing" => serde_json::json!({ "pos": [0.0, 1.6, 5.5], "target": [0.0, 1.1, 0.0], "focalLengthMm": 35.0 }),
        _ => serde_json::json!({ "pos": [0.0, 1.5, 5.0], "target": [0.0, 1.0, 0.0], "focalLengthMm": 35.0 }),
    };
    serde_json::from_value(serde_json::json!({
        "schemaVersion": 2,
        "id": "template",
        "name": name,
        "placements": {},
        "cuts": [{
            "id": "CUT-01",
            "name": name,
            "order": 0,
            "durationFrames": 48,
            "deterministicSeed": 1,
            "start": { "camera": camera },
            "end": { "camera": camera }
        }],
        "selectedCutId": "CUT-01"
    }))
    .expect("valid scene template")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_align_templates_and_prefs_round_trip() {
        assert_eq!(snap_position([1.12, 0.5, -0.38], 0.25), [1.0, 0.5, -0.5]);
        assert_eq!(align_positions(&[[0.0, 1.0, 0.0], [2.0, 1.0, 4.0]], 0), [[1.0, 1.0, 0.0], [1.0, 1.0, 4.0]]);
        assert_eq!(scene_template("Studio Portrait").cuts[0].start.camera.focal_length_mm, 85.0);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        let prefs = AppPrefs { grid_snap_m: Some(0.5), layout_preset: LayoutPreset::Storyboard };
        prefs.save(&path).unwrap();
        assert_eq!(AppPrefs::load(&path), prefs);
    }
}
