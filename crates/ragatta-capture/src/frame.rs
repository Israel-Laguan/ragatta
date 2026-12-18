//! T-060 / T-064: frame report and framing overlay. Pure math over what the renderer observed, so it runs without Bevy or a GPU.
//! Screen coordinates are normalized viewport units with the origin at the top-left.

use ragatta_core::CameraDef;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Canonical bones the renderer reports: the four named by the report, plus the shoulder and hip joints that define torso height.
pub const LANDMARKS: [&str; 8] = ["head", "neck", "hand.L", "hand.R", "upper_arm.L", "upper_arm.R", "thigh.L", "thigh.R"];
/// S-013: the head counts as clipped when its landmark is closer than this to the top edge (fraction of image height).
const HEAD_CLIP_MARGIN: f32 = 0.04;
const NEAR_M: f32 = 0.05;

/// What the renderer saw for one visible placement. Pixel counts come from the semantic-mask pass.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlacementObservation {
    pub id: String,
    /// Pixels of this placement in the full frame (what survives occlusion).
    pub visible_px: u32,
    /// Pixels of this placement rendered alone (its in-frame silhouette).
    pub silhouette_px: u32,
    /// Silhouette bounds in pixels `[x0, y0, x1, y1)`; `None` when nothing of it is in frame.
    pub bounds: Option<[u32; 4]>,
    /// Evaluated world position per canonical bone (`None`: the rig has no such node). The whole field is `None` for placements without a skeleton.
    pub landmarks: Option<BTreeMap<String, Option<[f32; 3]>>>,
}

type V3 = [f32; 3];
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-9);
    [a[0] / l, a[1] / l, a[2] / l]
}

/// Projects a world point through the capture camera (same look-at, roll, FOV and aspect as the renderer).
/// `None` when the point is behind the near plane. shortcut: a camera looking straight up or down has no defined roll origin; the renderer's fallback is not mirrored.
pub fn project(cam: &CameraDef, width: u32, height: u32, p: V3) -> Option<[f32; 2]> {
    let f = norm(sub(cam.target, cam.pos));
    let right = norm(cross(f, [0.0, 1.0, 0.0]));
    let up = cross(right, f);
    let (s, c) = (-cam.roll_deg.to_radians()).sin_cos();
    let (right, up) = ([0, 1, 2].map(|i| c * right[i] + s * up[i]), [0, 1, 2].map(|i| -s * right[i] + c * up[i]));
    let d = sub(p, cam.pos);
    let depth = dot(d, f);
    if depth <= NEAR_M {
        return None;
    }
    let t = (cam.vertical_fov_rad() / 2.0).tan();
    let aspect = width as f32 / height as f32;
    Some([(dot(d, right) / (depth * t * aspect) + 1.0) / 2.0, (1.0 - dot(d, up) / (depth * t)) / 2.0])
}

fn r4(x: f32) -> f64 {
    (x as f64 * 1e4).round() / 1e4
}
fn pt2(p: [f32; 2]) -> Value {
    json!([r4(p[0]), r4(p[1])])
}

/// One report record per observed placement.
pub fn report(cam: &CameraDef, width: u32, height: u32, observed: &[PlacementObservation]) -> Vec<Value> {
    observed.iter().map(|o| record(cam, width, height, o)).collect()
}

fn record(cam: &CameraDef, width: u32, height: u32, o: &PlacementObservation) -> Value {
    let mut why = Map::new();
    let mut gone = |key: &str, reason: &str| {
        why.insert(key.into(), json!(reason));
        Value::Null
    };
    let (wf, hf) = (width as f32, height as f32);

    let (screen, bounds, box_height, fraction) = match o.bounds.filter(|_| o.silhouette_px > 0) {
        Some([x0, y0, x1, y1]) => {
            let (l, t, r, b) = (x0 as f32 / wf, y0 as f32 / hf, x1 as f32 / wf, y1 as f32 / hf);
            let fraction = (o.visible_px as f32 / o.silhouette_px as f32).min(1.0);
            (pt2([(l + r) / 2.0, (t + b) / 2.0]), json!({"left":r4(l),"top":r4(t),"right":r4(r),"bottom":r4(b)}), json!(r4(b - t)), json!(r4(fraction)))
        }
        None => {
            let reason = "noInFrameSilhouette";
            (gone("screen", reason), gone("bounds", reason), gone("height", reason), gone("visibleFraction", reason))
        }
    };

    let world = |name: &str| -> Result<V3, &'static str> {
        match &o.landmarks {
            None => Err("noSkeleton"),
            Some(map) => map.get(name).copied().flatten().ok_or("missingBone"),
        }
    };
    let screen_of = |name: &str| world(name).and_then(|p| project(cam, width, height, p).ok_or("behindCamera"));
    let mut landmarks = Map::new();
    for name in ["head", "neck", "hand.L", "hand.R"] {
        let entry = match world(name) {
            Ok(p) => json!({"world":p.map(r4), "screen":screen_of(name).map_or_else(|r| gone(&format!("landmarks.{name}.screen"), r), pt2)}),
            Err(reason) => gone(&format!("landmarks.{name}"), reason),
        };
        landmarks.insert(name.into(), entry);
    }

    let (head_top_margin, head_clipped) = match screen_of("head") {
        Ok([_, v]) => (json!(r4(v)), json!(v < HEAD_CLIP_MARGIN)),
        Err(reason) => (gone("headTopMargin", reason), gone("headClipped", reason)),
    };

    // Torso: projected shoulder midpoint to hip midpoint, in pixels, over image height.
    let mid = |a: &str, b: &str| -> Result<[f32; 2], &'static str> {
        let (a, b) = (world(a)?, world(b)?);
        project(cam, width, height, [0, 1, 2].map(|i| (a[i] + b[i]) / 2.0)).ok_or("behindCamera")
    };
    let torso = match (mid("upper_arm.L", "upper_arm.R"), mid("thigh.L", "thigh.R")) {
        (Ok(s), Ok(h)) => json!(r4(((s[0] - h[0]) * wf).hypot((s[1] - h[1]) * hf) / hf)),
        (Err(reason), _) | (_, Err(reason)) => gone("torsoHeightFraction", reason),
    };

    json!({
        "id": o.id,
        "visible": o.visible_px > 0,
        "screen": screen,
        "bounds": bounds,
        "height": box_height,
        "visibleFraction": fraction,
        "landmarks": landmarks,
        "headClipped": head_clipped,
        "headTopMargin": head_top_margin,
        "torsoHeightFraction": torso,
        "unavailable": why,
    })
}

// --- T-064 overlay ---------------------------------------------------------------------------------------------------------

const GLYPH_CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-.";
/// 3x5 bitmap font, rows top to bottom, in `GLYPH_CHARS` order. Lowercase draws as uppercase; anything else as a solid block.
#[rustfmt::skip]
const GLYPHS: [[&str; 5]; 39] = [
    [".#.", "#.#", "###", "#.#", "#.#"], ["##.", "#.#", "##.", "#.#", "##."], [".##", "#..", "#..", "#..", ".##"], ["##.", "#.#", "#.#", "#.#", "##."],
    ["###", "#..", "##.", "#..", "###"], ["###", "#..", "##.", "#..", "#.."], [".##", "#..", "#.#", "#.#", ".##"], ["#.#", "#.#", "###", "#.#", "#.#"],
    ["###", ".#.", ".#.", ".#.", "###"], ["..#", "..#", "..#", "#.#", ".#."], ["#.#", "#.#", "##.", "#.#", "#.#"], ["#..", "#..", "#..", "#..", "###"],
    ["#.#", "###", "###", "#.#", "#.#"], ["##.", "#.#", "#.#", "#.#", "#.#"], [".#.", "#.#", "#.#", "#.#", ".#."], ["##.", "#.#", "##.", "#..", "#.."],
    [".#.", "#.#", "#.#", "##.", ".##"], ["##.", "#.#", "##.", "#.#", "#.#"], [".##", "#..", ".#.", "..#", "##."], ["###", ".#.", ".#.", ".#.", ".#."],
    ["#.#", "#.#", "#.#", "#.#", "###"], ["#.#", "#.#", "#.#", "#.#", ".#."], ["#.#", "#.#", "###", "###", "#.#"], ["#.#", "#.#", ".#.", "#.#", "#.#"],
    ["#.#", "#.#", ".#.", ".#.", ".#."], ["###", "..#", ".#.", "#..", "###"],
    ["###", "#.#", "#.#", "#.#", "###"], [".#.", "##.", ".#.", ".#.", "###"], ["##.", "..#", ".#.", "#..", "###"], ["##.", "..#", ".#.", "..#", "##."],
    ["#.#", "#.#", "###", "..#", "..#"], ["###", "#..", "##.", "..#", "##."], [".##", "#..", "###", "#.#", "###"], ["###", "..#", ".#.", ".#.", ".#."],
    ["###", "#.#", "###", "#.#", "###"], ["###", "#.#", "###", "..#", "##."],
    ["...", "...", "...", "...", "###"], ["...", "...", "###", "...", "..."], ["...", "...", "...", "...", ".#."],
];

const CROSSHAIR: [u8; 4] = [255, 40, 40, 255];
const GRID: [u8; 4] = [255, 220, 0, 110];
const BOX: [u8; 4] = [0, 230, 90, 255];

fn plot(img: &mut image::RgbaImage, x: i64, y: i64, c: [u8; 4]) {
    if x < 0 || y < 0 || x >= img.width() as i64 || y >= img.height() as i64 {
        return;
    }
    let px = img.get_pixel_mut(x as u32, y as u32);
    let a = c[3] as u32;
    for i in 0..3 {
        px[i] = ((c[i] as u32 * a + px[i] as u32 * (255 - a)) / 255) as u8;
    }
}

fn line(img: &mut image::RgbaImage, (x0, y0): (i64, i64), (x1, y1): (i64, i64), c: [u8; 4]) {
    // Only axis-aligned lines are drawn here.
    for y in y0.min(y1)..=y0.max(y1) {
        for x in x0.min(x1)..=x0.max(x1) {
            plot(img, x, y, c);
        }
    }
}

fn text(img: &mut image::RgbaImage, (x, y): (i64, i64), s: &str, scale: i64, c: [u8; 4]) {
    for (n, ch) in s.chars().enumerate() {
        let glyph = GLYPH_CHARS.find(ch.to_ascii_uppercase()).map(|i| GLYPHS[i]);
        for row in 0..5 {
            for col in 0..3 {
                if glyph.is_none_or(|g| g[row].as_bytes()[col] == b'#') {
                    let (px, py) = (x + (n as i64 * 4 + col as i64) * scale, y + row as i64 * scale);
                    for (dx, dy) in (0..scale).flat_map(|dx| (0..scale).map(move |dy| (dx, dy))) {
                        plot(img, px + dx, py + dy, c);
                    }
                }
            }
        }
    }
}

/// Centre crosshair, thirds grid, and a box plus ID for each report record that has bounds. Boxes come from the report's own
/// normalized coordinates, clipped to the image. Drawn in place; it never changes what the report says.
pub fn draw_overlay(img: &mut image::RgbaImage, placements: &[Value]) {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let at = |n: f64, size: i64| ((n * size as f64).round() as i64).clamp(0, size - 1);
    for third in [1.0 / 3.0, 2.0 / 3.0] {
        line(img, (at(third, w), 0), (at(third, w), h - 1), GRID);
        line(img, (0, at(third, h)), (w - 1, at(third, h)), GRID);
    }
    let (cx, cy, arm) = (w / 2, h / 2, (w.min(h) / 20).max(3));
    line(img, (cx - arm, cy), (cx + arm, cy), CROSSHAIR);
    line(img, (cx, cy - arm), (cx, cy + arm), CROSSHAIR);
    for p in placements {
        let b = &p["bounds"];
        let (Some(l), Some(t), Some(r), Some(bt)) = (b["left"].as_f64(), b["top"].as_f64(), b["right"].as_f64(), b["bottom"].as_f64()) else { continue };
        let (x0, y0, x1, y1) = (at(l, w), at(t, h), at(r, w), at(bt, h));
        line(img, (x0, y0), (x1, y0), BOX);
        line(img, (x0, y1), (x1, y1), BOX);
        line(img, (x0, y0), (x0, y1), BOX);
        line(img, (x1, y0), (x1, y1), BOX);
        text(img, (x0 + 2, y0 + 2), p["id"].as_str().unwrap_or(""), (h / 180).max(1), BOX);
    }
}

#[cfg(test)]
mod tests;
