//! Timeline beats: effects that run over a frame range of a cut, on top of the start/end interpolation.
//!
//! A beat is active for `startFrame <= frame <= endFrame` (inclusive) and has no effect outside that range, so a frame outside every
//! beat renders exactly like the same cut without beats. Six kinds are typed (`light`, `camera_shake`, `placement_path`, `particles`,
//! `camera_follow`, `action_ref`). Any other `kind` is kept as raw JSON so a manifest written by a newer version round-trips untouched.
//!
//! Everything here is pure and wall-clock free: camera shake is a hash of (cut seed, beat id, sample index), never a thread RNG.

use crate::model::{CameraDef, LightDef, Placement};
use crate::particles::{Emitter, MAX_LIVE, Particle};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum CutBeat {
    Known(KnownBeat),
    /// A kind this version does not know. Never evaluated, written back as read.
    Unknown(Value),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KnownBeat {
    /// Ramp a light's intensity and/or colour from the first value to the second across the range.
    #[serde(rename_all = "camelCase")]
    Light {
        id: String,
        start_frame: u32,
        end_frame: u32,
        light_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        intensity: Option<[f32; 2]>,
        /// `#rrggbb` pair.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color_hex: Option<[String; 2]>,
        #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
        extra: serde_json::Map<String, Value>,
    },
    /// Handheld shake: smooth noise on the camera position (metres, target moves with it) and roll (degrees).
    #[serde(rename_all = "camelCase")]
    CameraShake {
        id: String,
        start_frame: u32,
        end_frame: u32,
        amplitude_m: f32,
        #[serde(default)]
        amplitude_roll_deg: f32,
        frequency_hz: f32,
        #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
        extra: serde_json::Map<String, Value>,
    },
    /// Move a placement along a polyline at a constant speed from the first waypoint, holding at the last one.
    #[serde(rename_all = "camelCase")]
    PlacementPath {
        id: String,
        start_frame: u32,
        end_frame: u32,
        placement_id: String,
        waypoints: Vec<[f32; 3]>,
        #[serde(rename = "speedMetersPerSec")]
        speed_m_s: f32,
        #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
        extra: serde_json::Map<String, Value>,
    },
    /// A burst of seeded particles from `origin`, flying out in random directions (see `particles.rs`). They exist only inside the
    /// frame range, so the frames outside it match the cut without the beat.
    #[serde(rename_all = "camelCase")]
    Particles {
        id: String,
        start_frame: u32,
        end_frame: u32,
        origin: [f32; 3],
        #[serde(default = "d_rate")]
        rate_per_sec: f32,
        #[serde(default = "d_one")]
        lifetime_sec: f32,
        #[serde(default = "d_one", rename = "speedMetersPerSec")]
        speed_m_s: f32,
        /// Vertical acceleration in m/s² (negative falls).
        #[serde(default, rename = "gravityMps2")]
        gravity_m_s2: f32,
        #[serde(default = "d_size")]
        size_m: f32,
        #[serde(default = "d_white")]
        color_hex: String,
        #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
        extra: serde_json::Map<String, Value>,
    },
    /// Camera at `world(placement) + offsetM` looking at `world(lookAtPlacementId or placement) + lookOffsetM` (world-space metres),
    /// after paths and before shake. Lens and roll keep their interpolated values; the last active follow wins.
    #[serde(rename_all = "camelCase")]
    CameraFollow {
        id: String,
        start_frame: u32,
        end_frame: u32,
        placement_id: String,
        offset_m: [f32; 3],
        #[serde(default)]
        look_offset_m: [f32; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        look_at_placement_id: Option<String>,
        #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
        extra: serde_json::Map<String, Value>,
    },
    /// Plays the scene action `actionId` (shared `placement_path` beats) at source frame `sourceStartFrame + frame - startFrame`,
    /// in place in the cut's beat order. Dormant while the action is missing.
    #[serde(rename_all = "camelCase")]
    ActionRef {
        id: String,
        start_frame: u32,
        end_frame: u32,
        action_id: String,
        #[serde(default)]
        source_start_frame: u32,
        #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
        extra: serde_json::Map<String, Value>,
    },
}

fn d_rate() -> f32 {
    30.0
}
fn d_one() -> f32 {
    1.0
}
fn d_size() -> f32 {
    0.05
}
fn d_white() -> String {
    "#ffffff".into()
}

const KNOWN_KINDS: [&str; 6] = ["light", "camera_shake", "placement_path", "particles", "camera_follow", "action_ref"];

impl CutBeat {
    pub fn id(&self) -> Option<&str> {
        match self {
            CutBeat::Known(k) => Some(k.id()),
            CutBeat::Unknown(v) => v.get("id").and_then(Value::as_str),
        }
    }

    /// Checks a beat before it enters the state. A known kind that failed to parse (a missing field) is rejected here instead of
    /// being silently kept as `Unknown`.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            CutBeat::Unknown(v) => {
                let kind = v.get("kind").and_then(Value::as_str).ok_or_else(|| "beat needs a string `kind`".to_string())?;
                if KNOWN_KINDS.contains(&kind) {
                    return Err(format!("beat of kind `{kind}` is malformed (check the field names and types)"));
                }
                if self.id().is_none_or(str::is_empty) {
                    return Err("beat needs a non-empty `id`".into());
                }
                Ok(())
            }
            CutBeat::Known(k) => k.validate(),
        }
    }
}

/// Validates every beat of a cut and rejects a repeated id: `UpsertBeat` and `RemoveBeat` address beats by id, so a twin would keep running.
pub fn validate_all(beats: &[CutBeat]) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for b in beats {
        b.validate()?;
        if let Some(id) = b.id().filter(|id| !seen.insert(*id)) {
            return Err(format!("beat id `{id}` is used more than once in the cut"));
        }
    }
    Ok(())
}

fn hex_rgb(s: &str) -> Option<[f32; 3]> {
    let h = s.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let c = |i| f32::from(u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0));
    Some([c(0) / 255.0, c(2) / 255.0, c(4) / 255.0])
}

fn rgb_hex(c: [f32; 3]) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

/// Deterministic value in [-1, 1] from the cut seed, the beat id, an axis and a sample index (splitmix64 finaliser).
pub(crate) fn noise(seed: u64, id: &str, axis: u64, n: i64) -> f32 {
    let name = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    let mut z = seed ^ name ^ axis.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (n as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

/// Value noise: one random value per `1/frequency` seconds, linearly blended between, so the shake is smooth rather than white.
fn smooth_noise(seed: u64, id: &str, axis: u64, x: f32) -> f32 {
    let (i, f) = (x.floor(), x - x.floor());
    let (a, b) = (noise(seed, id, axis, i as i64), noise(seed, id, axis, (i as i64).wrapping_add(1)));
    a + (b - a) * f
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Point at `dist` metres along the polyline (clamped to its ends).
fn along(points: &[[f32; 3]], mut dist: f32) -> [f32; 3] {
    for w in points.windows(2) {
        let len = (0..3).map(|i| (w[1][i] - w[0][i]).powi(2)).sum::<f32>().sqrt();
        if dist <= len && len > 0.0 {
            return std::array::from_fn(|i| lerp(w[0][i], w[1][i], dist / len));
        }
        dist -= len;
    }
    points.last().copied().unwrap_or_default()
}

impl KnownBeat {
    pub fn id(&self) -> &str {
        match self {
            KnownBeat::Light { id, .. }
            | KnownBeat::CameraShake { id, .. }
            | KnownBeat::PlacementPath { id, .. }
            | KnownBeat::Particles { id, .. }
            | KnownBeat::CameraFollow { id, .. }
            | KnownBeat::ActionRef { id, .. } => id,
        }
    }

    /// First and last frame the beat is active on.
    pub fn range(&self) -> (u32, u32) {
        match self {
            KnownBeat::Light { start_frame, end_frame, .. }
            | KnownBeat::CameraShake { start_frame, end_frame, .. }
            | KnownBeat::PlacementPath { start_frame, end_frame, .. }
            | KnownBeat::Particles { start_frame, end_frame, .. }
            | KnownBeat::CameraFollow { start_frame, end_frame, .. }
            | KnownBeat::ActionRef { start_frame, end_frame, .. } => (*start_frame, *end_frame),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let id = self.id();
        if id.is_empty() {
            return Err("beat needs a non-empty `id`".into());
        }
        let (start, end) = self.range();
        if start > end {
            return Err(format!("beat `{id}`: startFrame {start} is after endFrame {end}"));
        }
        let finite = |vs: &[f32]| vs.iter().all(|v| v.is_finite());
        match self {
            KnownBeat::Light { intensity, color_hex, .. } => {
                if intensity.is_none() && color_hex.is_none() {
                    return Err(format!("beat `{id}`: a light beat needs `intensity` or `colorHex`"));
                }
                if intensity.is_some_and(|i| !finite(&i) || i.iter().any(|v| *v < 0.0)) {
                    return Err(format!("beat `{id}`: intensity must be finite and not negative"));
                }
                if color_hex.as_ref().is_some_and(|c| c.iter().any(|h| hex_rgb(h).is_none())) {
                    return Err(format!("beat `{id}`: colorHex must be two `#rrggbb` colours"));
                }
            }
            KnownBeat::CameraShake { amplitude_m, amplitude_roll_deg, frequency_hz, .. } => {
                if !finite(&[*amplitude_m, *amplitude_roll_deg, *frequency_hz]) || *amplitude_m < 0.0 || *amplitude_roll_deg < 0.0 || *frequency_hz <= 0.0 {
                    return Err(format!("beat `{id}`: amplitudes must be finite and not negative, frequencyHz above 0"));
                }
            }
            KnownBeat::PlacementPath { waypoints, speed_m_s, .. } => {
                if waypoints.is_empty() || waypoints.iter().any(|w| !finite(w)) || !speed_m_s.is_finite() || *speed_m_s < 0.0 {
                    return Err(format!("beat `{id}`: needs finite waypoints (at least one) and a speed of 0 or more"));
                }
            }
            KnownBeat::Particles { origin, rate_per_sec, lifetime_sec, speed_m_s, gravity_m_s2, size_m, color_hex, .. } => {
                let ok = finite(origin) && finite(&[*rate_per_sec, *lifetime_sec, *speed_m_s, *gravity_m_s2, *size_m]);
                if !ok || *rate_per_sec <= 0.0 || *lifetime_sec <= 0.0 || *speed_m_s < 0.0 || *size_m <= 0.0 {
                    return Err(format!(
                        "beat `{id}`: origin and numbers must be finite; ratePerSec, lifetimeSec and sizeM above 0, speedMetersPerSec not negative"
                    ));
                }
                if rate_per_sec * lifetime_sec > MAX_LIVE {
                    return Err(format!("beat `{id}`: ratePerSec * lifetimeSec must not exceed {MAX_LIVE} live particles"));
                }
                if hex_rgb(color_hex).is_none() {
                    return Err(format!("beat `{id}`: colorHex must be `#rrggbb`"));
                }
            }
            KnownBeat::CameraFollow { placement_id, offset_m, look_offset_m, look_at_placement_id, .. } => {
                if placement_id.is_empty() || look_at_placement_id.as_ref().is_some_and(String::is_empty) {
                    return Err(format!("beat `{id}`: placementId and lookAtPlacementId must not be empty"));
                }
                if !finite(offset_m) || !finite(look_offset_m) {
                    return Err(format!("beat `{id}`: offsetM and lookOffsetM must be finite"));
                }
                if look_at_placement_id.as_ref().is_none_or(|l| l == placement_id) && offset_m == look_offset_m {
                    return Err(format!("beat `{id}`: offsetM equals lookOffsetM on the same placement, so the camera would sit on its target"));
                }
            }
            KnownBeat::ActionRef { action_id, .. } => {
                if action_id.is_empty() {
                    return Err(format!("beat `{id}`: actionId must not be empty"));
                }
            }
        }
        Ok(())
    }

    /// Applies the beat to the interpolated frame state. Does nothing outside its frame range, or when it names a light or
    /// placement the scene does not have (a beat can outlive the thing it targets).
    pub fn apply(
        &self,
        frame: u32,
        fps: f32,
        seed: u64,
        camera: &mut CameraDef,
        lights: &mut BTreeMap<String, LightDef>,
        placements: &mut BTreeMap<String, Placement>,
    ) {
        let (start, end) = self.range();
        if frame < start || frame > end {
            return;
        }
        let local = frame - start;
        match self {
            KnownBeat::Light { light_id, intensity, color_hex, .. } => {
                let Some(light) = lights.get_mut(light_id) else { return };
                let t = if end == start { 0.0 } else { local as f32 / (end - start) as f32 };
                if let Some([a, b]) = intensity {
                    light.intensity = lerp(*a, *b, t);
                }
                if let Some([a, b]) = color_hex.as_ref().and_then(|[a, b]| Some([hex_rgb(a)?, hex_rgb(b)?])) {
                    light.color_hex = rgb_hex(std::array::from_fn(|i| lerp(a[i], b[i], t)));
                }
            }
            KnownBeat::CameraShake { id, amplitude_m, amplitude_roll_deg, frequency_hz, .. } => {
                let x = frame as f32 / fps * frequency_hz;
                if !x.is_finite() {
                    return;
                }
                let off: [f32; 3] = std::array::from_fn(|axis| smooth_noise(seed, id, axis as u64, x) * amplitude_m);
                for i in 0..3 {
                    camera.pos[i] += off[i];
                    camera.target[i] += off[i];
                }
                camera.roll_deg += smooth_noise(seed, id, 3, x) * amplitude_roll_deg;
            }
            KnownBeat::PlacementPath { placement_id, waypoints, speed_m_s, .. } => {
                let Some(p) = placements.get_mut(placement_id) else { return };
                p.transform.pos = along(waypoints, speed_m_s * local as f32 / fps);
            }
            // Particles: `emit` adds them. Follow and action refs need the scene (`sequence.rs`).
            KnownBeat::Particles { .. } | KnownBeat::CameraFollow { .. } | KnownBeat::ActionRef { .. } => {}
        }
    }

    /// Adds the particles of a `particles` beat live at `frame` (none outside its range or for other kinds).
    pub fn emit(&self, frame: u32, fps: f32, seed: u64, out: &mut Vec<Particle>) {
        let KnownBeat::Particles { id, origin, rate_per_sec, lifetime_sec, speed_m_s, gravity_m_s2, size_m, color_hex, .. } = self else { return };
        let (start, end) = self.range();
        let Some(color) = hex_rgb(color_hex).filter(|_| (start..=end).contains(&frame)) else { return };
        let e = Emitter {
            origin: *origin,
            rate_per_sec: *rate_per_sec,
            lifetime_sec: *lifetime_sec,
            speed_m_s: *speed_m_s,
            gravity_m_s2: *gravity_m_s2,
            size_m: *size_m,
            color,
        };
        e.sample(seed, id, (frame - start) as f32 / fps, (end - start) as f32 / fps, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_kinds_round_trip_byte_for_byte_and_known_kinds_parse() {
        let raw = json!([{ "kind": "sparkle", "id": "p1", "startFrame": 2, "extra": { "n": [1, 2] } }, { "kind": "light", "id": "l", "startFrame": 0, "endFrame": 3, "lightId": "key", "intensity": [1.0, 2.0] }]);
        let beats: Vec<CutBeat> = serde_json::from_value(raw.clone()).unwrap();
        assert!(matches!(beats[0], CutBeat::Unknown(_)) && matches!(beats[1], CutBeat::Known(KnownBeat::Light { .. })));
        assert_eq!(serde_json::to_value(&beats).unwrap(), raw);
    }

    #[test]
    fn a_malformed_known_kind_is_rejected_not_kept_as_unknown() {
        let b: CutBeat = serde_json::from_value(json!({ "kind": "camera_shake", "id": "s", "startFrame": 0, "endFrame": 3 })).unwrap();
        assert!(b.validate().unwrap_err().contains("malformed"));
    }

    #[test]
    fn noise_is_deterministic_bounded_and_seed_dependent() {
        let a: Vec<f32> = (0..50).map(|n| noise(7, "s", 0, n)).collect();
        assert_eq!(a, (0..50).map(|n| noise(7, "s", 0, n)).collect::<Vec<_>>());
        assert!(a.iter().all(|v| (-1.0..=1.0).contains(v)));
        assert_ne!(a, (0..50).map(|n| noise(8, "s", 0, n)).collect::<Vec<_>>());
    }

    #[test]
    fn along_walks_the_polyline_and_holds_at_the_end() {
        let pts = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 0.0, 2.0]];
        assert_eq!(along(&pts, 1.0), [1.0, 0.0, 0.0]);
        assert_eq!(along(&pts, 3.0), [2.0, 0.0, 1.0]);
        assert_eq!(along(&pts, 99.0), [2.0, 0.0, 2.0]);
    }

    #[test]
    fn duplicate_beat_ids_in_one_cut_are_rejected() {
        let light = |id: &str| json!({ "kind": "light", "id": id, "startFrame": 0, "endFrame": 1, "lightId": "k", "intensity": [0, 1] });
        let ok: Vec<CutBeat> = serde_json::from_value(json!([light("a"), light("b")])).unwrap();
        assert!(validate_all(&ok).is_ok());
        let dup: Vec<CutBeat> = serde_json::from_value(json!([light("a"), light("a")])).unwrap();
        assert!(validate_all(&dup).unwrap_err().contains("more than once"));
    }

    #[test]
    fn a_huge_frequency_does_not_overflow_the_sample_index() {
        let v = smooth_noise(1, "s", 0, 1e30);
        assert!((-1.0..=1.0).contains(&v));
    }

    #[test]
    fn known_kinds_preserve_extra_fields_on_round_trip() {
        let raw = json!({
            "kind": "light",
            "id": "b1",
            "startFrame": 0,
            "endFrame": 10,
            "lightId": "key",
            "intensity": [0.5, 1.0],
            "futureField": { "nested": true }
        });
        let beat: CutBeat = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(serde_json::to_value(&beat).unwrap(), raw);
    }
}
