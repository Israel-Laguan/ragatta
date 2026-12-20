//! T-060 / T-064: frame report and framing overlay. Pure math over what the renderer observed, so it runs without Bevy or a GPU.
//! Screen coordinates are normalized viewport units with the origin at the top-left.

use ragatta_core::CameraDef;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Canonical landmarks used by the default report, including torso fallbacks.
pub const LANDMARKS: [&str; 13] =
    ["head", "neck", "hand.L", "hand.R", "eye.L", "eye.R", "upper_arm.L", "upper_arm.R", "thigh.L", "thigh.R", "chest", "pelvis", "spine"];
const EXTRA_JOINTS: [&str; 6] = ["forearm.L", "forearm.R", "shin.L", "shin.R", "foot.L", "foot.R"];
/// Renderer observations also include torso fallbacks for incomplete rigs.
pub fn observed_landmarks() -> impl Iterator<Item = &'static str> {
    LANDMARKS.into_iter().chain(EXTRA_JOINTS)
}
/// The landmarks a report record lists with `world` and `screen` (`landmarks.<name>`).
pub const REPORTED_LANDMARKS: [&str; 6] = ["head", "neck", "hand.L", "hand.R", "eye.L", "eye.R"];
/// Extra landmark key: the top of the meshes parented under the head node, when the rig has any.
pub const HEAD_TOP: &str = "head.top";
/// S-013: the head counts as clipped when its top is closer than this to the top edge (fraction of image height).
const HEAD_CLIP_MARGIN: f32 = 0.04;
/// Head top above the head bone (skull base) when no head mesh is found. shortcut: world +Y for an upright adult; scale with the rig if children get framed.
const HEAD_TOP_OFFSET_M: f32 = 0.2;
const NEAR_M: f32 = 0.05;

/// Achieved contact position and residual error for one contact constraint (F-036).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactObservation {
    pub limb: ragatta_core::ContactLimb,
    pub target_pos: [f32; 3],
    pub achieved_pos: [f32; 3],
    pub residual_m: f32,
    pub clamped: bool,
    pub degenerate: bool,
}

/// What the renderer saw for one visible placement. Pixel counts come from the semantic-mask pass.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlacementObservation {
    pub id: String,
    /// World-space origin of the placement after rig constraints and sockets have been applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_position: Option<[f32; 3]>,
    /// Pixels of this placement in the full frame (what survives occlusion).
    pub visible_px: u32,
    /// Pixels of this placement rendered alone (its in-frame silhouette).
    pub silhouette_px: u32,
    /// Silhouette bounds in pixels `[x0, y0, x1, y1)`; `None` when nothing of it is in frame.
    pub bounds: Option<[u32; 4]>,
    /// Evaluated world position per canonical bone (`None`: the rig has no such node). The whole field is `None` for placements without a skeleton.
    pub landmarks: Option<BTreeMap<String, Option<[f32; 3]>>>,
    /// Solved contact diagnostics (F-036), when the placement has contact constraints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contacts: Option<Vec<ContactObservation>>,
}

pub mod solve;

pub type V3 = [f32; 3];
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
/// glam's `try_normalize`.
fn norm(a: V3) -> Option<V3> {
    let r = 1.0 / dot(a, a).sqrt();
    (r.is_finite() && r > 0.0).then(|| a.map(|x| x * r))
}

/// Projects a world point through the capture camera (same look-at, roll, FOV and aspect as the renderer).
/// `None` when the point is behind the near plane.
pub fn project(cam: &CameraDef, width: u32, height: u32, p: V3) -> Option<[f32; 2]> {
    // Bevy's `Transform::look_to`: forward -Z when target == pos; looking straight up or down, right is
    // `Vec3::Y.any_orthonormal_vector()`, which is -Z.
    let f = norm(sub(cam.target, cam.pos)).unwrap_or([0.0, 0.0, -1.0]);
    let right = norm(cross(f, [0.0, 1.0, 0.0])).unwrap_or([0.0, 0.0, -1.0]);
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
    report_with_body(cam, width, height, observed, false)
}

pub fn report_with_body(cam: &CameraDef, width: u32, height: u32, observed: &[PlacementObservation], include_body: bool) -> Vec<Value> {
    observed.iter().map(|o| record(cam, width, height, o, include_body)).collect()
}

fn record(cam: &CameraDef, width: u32, height: u32, o: &PlacementObservation, include_body: bool) -> Value {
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
    let body = ["upper_arm.L", "upper_arm.R", "thigh.L", "thigh.R"].into_iter().chain(EXTRA_JOINTS);
    for name in REPORTED_LANDMARKS.into_iter().chain(body.filter(|_| include_body)) {
        let entry = match world(name) {
            Ok(p) => json!({"world":p.map(r4), "screen":screen_of(name).map_or_else(|r| gone(&format!("landmarks.{name}.screen"), r), pt2)}),
            Err(reason) => gone(&format!("landmarks.{name}"), reason),
        };
        landmarks.insert(name.into(), entry);
    }

    // Head top: the higher of the head meshes' top and the bone plus a fixed offset (never more optimistic than the bone estimate).
    let bone_top = world("head").map(|h| [h[0], h[1] + HEAD_TOP_OFFSET_M, h[2]]);
    let (top, source) = match (world(HEAD_TOP), bone_top) {
        (Ok(mesh), Ok(bone)) if mesh[1] > bone[1] => (Ok(mesh), "mesh"),
        (_, bone) => (bone, "bone"),
    };
    let (head_top_margin, head_clipped, head_top_source) = match top.and_then(|p| project(cam, width, height, p).ok_or("behindCamera")) {
        Ok([_, v]) => (json!(r4(v)), json!(v < HEAD_CLIP_MARGIN), json!(source)),
        Err(reason) => (gone("headTopMargin", reason), gone("headClipped", reason), gone("headTopSource", reason)),
    };

    // Torso: projected shoulder midpoint to hip midpoint, in pixels, over image height. Rigs without arm or leg joints fall back
    // to chest (else neck) and pelvis (else spine); the reason stays the primary pair's.
    let mid = |a: &str, b: &str| -> Result<[f32; 2], &'static str> {
        let (a, b) = (world(a)?, world(b)?);
        project(cam, width, height, [0, 1, 2].map(|i| (a[i] + b[i]) / 2.0)).ok_or("behindCamera")
    };
    let shoulders = mid("upper_arm.L", "upper_arm.R").or_else(|e| screen_of("chest").or_else(|_| screen_of("neck")).map_err(|_| e));
    let hips = mid("thigh.L", "thigh.R").or_else(|e| screen_of("pelvis").or_else(|_| screen_of("spine")).map_err(|_| e));
    let torso = match (shoulders, hips) {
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
        "headTopSource": head_top_source,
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

/// Draws `s` from `(x, y)`, shifted left and up as far as needed to keep it inside the image (a label wider than the image is cut).
fn text(img: &mut image::RgbaImage, (x, y): (i64, i64), s: &str, scale: i64, c: [u8; 4]) {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let (x, y) = (x.min(w - (s.chars().count() as i64 * 4 - 1) * scale).max(0), y.min(h - 5 * scale).max(0));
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
