//! Anchor lighting overlays existing lights. Removed lights stay absent even if a cut still references them.
use crate::{CutAnchorMode, CutDef, LightDef, SceneDoc};
use std::collections::BTreeMap;

pub(crate) fn rgba(color: &str) -> Option<[u8; 4]> {
    let h = color.strip_prefix('#')?;
    if !matches!(h.len(), 3 | 4 | 6 | 8) || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = if h.len() <= 4 { 1 } else { 2 };
    let mut out = [255; 4];
    for (i, channel) in out.iter_mut().enumerate().take(h.len() / n) {
        *channel = u8::from_str_radix(&h[i * n..(i + 1) * n], 16).ok()? * if n == 1 { 17 } else { 1 };
    }
    Some(out)
}

impl CutDef {
    pub(crate) fn apply_light(&self, id: &str, light: &mut LightDef, t: f32) {
        let (a, b) = (self.start.lights.get(id), self.end.lights.get(id));
        if a.is_none() && b.is_none() {
            return;
        }
        let start = a.and_then(|o| o.intensity).unwrap_or(light.intensity);
        let end = b.and_then(|o| o.intensity).unwrap_or(light.intensity);
        light.intensity = if t == 1.0 { end } else { start + (end - start) * t };
        let from = a.and_then(|o| o.color_hex.as_ref()).unwrap_or(&light.color_hex);
        let to = b.and_then(|o| o.color_hex.as_ref()).unwrap_or(&light.color_hex);
        light.color_hex = if from == to || t == 0.0 {
            from.clone()
        } else if t == 1.0 {
            to.clone()
        } else if let (Some(x), Some(y)) = (rgba(from), rgba(to)) {
            let [r, g, b, a] = std::array::from_fn(|i| (x[i] as f32 * (1.0 - t) + y[i] as f32 * t).round() as u8);
            if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
        } else {
            return;
        };
    }
}

impl SceneDoc {
    /// Live anchor projection, without frame-local beats.
    pub fn effective_lights(&self, cut: Option<&CutDef>, anchor: CutAnchorMode) -> BTreeMap<String, LightDef> {
        let mut lights = self.lights.clone();
        if let Some(cut) = cut {
            let t = if anchor == CutAnchorMode::End && cut.duration_frames > 1 { 1.0 } else { 0.0 };
            for (id, l) in &mut lights {
                cut.apply_light(id, l, t);
            }
        }
        lights
    }
}
