//! CPU particle emitter for the `particles` beat (S-005: bevy_hanabi was not byte-identical across cold llvmpipe runs).
//!
//! A pure function of (cut seed, beat id, time since the beat started): particle `i` is born at `i / rate`, flies on a ballistic
//! arc with a direction hashed from (seed, id, i), and dies after `lifetime`. No state between frames, so frame `f` never replays
//! frames `0..f`, and no wall clock or thread RNG is involved.

use crate::beat::noise;

/// One live particle at the sampled time: world position, edge length in metres and sRGB (0..1, as written in the hex colour).
#[derive(Debug, Clone, PartialEq)]
pub struct Particle {
    pub pos: [f32; 3],
    pub size_m: f32,
    pub color: [f32; 3],
}

/// Emitter settings of a `particles` beat, already validated.
pub struct Emitter {
    pub origin: [f32; 3],
    pub rate_per_sec: f32,
    pub lifetime_sec: f32,
    pub speed_m_s: f32,
    pub gravity_m_s2: f32,
    pub size_m: f32,
    pub color: [f32; 3],
}

/// Upper bound on live particles (`rate * lifetime`), enforced by beat validation, so a frame is always cheap to build.
pub const MAX_LIVE: f32 = 5000.0;

impl Emitter {
    /// Appends the particles alive `t` seconds after the beat started; emission stops after `emit_secs`.
    pub fn sample(&self, seed: u64, id: &str, t: f32, emit_secs: f32, out: &mut Vec<Particle>) {
        let (rate, life) = (f64::from(self.rate_per_sec), f64::from(self.lifetime_sec));
        let first = ((f64::from(t) - life) * rate).ceil().max(0.0) as u64;
        let last = (f64::from(t.min(emit_secs)) * rate).floor() as u64;
        for i in first..=last {
            let age = (f64::from(t) - i as f64 / rate) as f32;
            if !(0.0..self.lifetime_sec).contains(&age) {
                continue;
            }
            // Uniform direction on the sphere: height uniform in [-1, 1], angle uniform in [-pi, pi].
            let (h, phi) = (noise(seed, id, 0, i as i64), noise(seed, id, 1, i as i64) * std::f32::consts::PI);
            let r = (1.0 - h * h).sqrt();
            let dir = [r * phi.cos(), h, r * phi.sin()];
            let mut pos: [f32; 3] = std::array::from_fn(|k| self.origin[k] + dir[k] * self.speed_m_s * age);
            pos[1] += 0.5 * self.gravity_m_s2 * age * age;
            out.push(Particle { pos, size_m: self.size_m, color: self.color });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emitter() -> Emitter {
        Emitter { origin: [0.0; 3], rate_per_sec: 10.0, lifetime_sec: 1.0, speed_m_s: 2.0, gravity_m_s2: 0.0, size_m: 0.1, color: [1.0; 3] }
    }

    fn sample(seed: u64, t: f32, emit_secs: f32) -> Vec<Particle> {
        let mut v = Vec::new();
        emitter().sample(seed, "fx", t, emit_secs, &mut v);
        v
    }

    #[test]
    fn same_inputs_give_the_same_particles_and_the_seed_changes_them() {
        assert_eq!(sample(1, 0.55, 5.0), sample(1, 0.55, 5.0));
        assert_ne!(sample(1, 0.55, 5.0), sample(2, 0.55, 5.0));
    }

    #[test]
    fn live_count_follows_rate_and_lifetime_and_emission_stops() {
        assert_eq!(sample(1, 0.0, 5.0).len(), 1, "particle 0 is born at t = 0");
        assert_eq!(sample(1, 3.0, 5.0).len(), 10, "steady state: rate * lifetime");
        assert_eq!(sample(1, 3.0, 1.0).len(), 0, "emission ended at 1 s and every particle has died by 3 s");
    }

    #[test]
    fn particles_move_away_from_the_origin_at_the_requested_speed() {
        let p = &sample(1, 0.25, 5.0);
        let d = p[0].pos.iter().map(|c| c * c).sum::<f32>().sqrt();
        assert!((d - 2.0 * 0.25).abs() < 1e-4, "{d}");
    }
}
