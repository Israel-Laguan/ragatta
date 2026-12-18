//! F-033: camera solve for screen-space framing goals, through the same `project` the frame report uses.
//! Damped Gauss-Newton (Levenberg-Marquardt) over at most three camera parameters with a numeric Jacobian.

use super::{V3, project};
use ragatta_core::CameraDef;

/// A screen-space goal for the solve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Goal {
    /// Put `world` at normalized `uv` (origin top-left).
    Point { world: V3, uv: [f32; 2] },
    /// Make the projected shoulder-to-hip distance `frac` of the image height (as the report's `torsoHeightFraction`).
    Torso { shoulders: V3, hips: V3, frac: f32 },
}

/// What the solve may change. Lens and roll are always kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Move the camera; its view direction (target - pos) is kept.
    Position,
    /// Move the camera only across its view (right and up), keeping its distance along the view direction.
    Pan,
    /// Keep the position; turn the camera (yaw and pitch).
    Aim,
}

/// Residual for a point behind the camera: large and flat, so the solve steps away from it.
const BEHIND: f32 = 4.0;
const MAX_PITCH: f32 = 1.5;

fn residuals(cam: &CameraDef, w: u32, h: u32, goals: &[Goal]) -> Vec<f32> {
    let aspect = w as f32 / h as f32;
    goals
        .iter()
        .flat_map(|g| match *g {
            Goal::Point { world, uv } => project(cam, w, h, world).map_or([BEHIND, BEHIND], |p| [p[0] - uv[0], p[1] - uv[1]]).to_vec(),
            Goal::Torso { shoulders, hips, frac } => match (project(cam, w, h, shoulders), project(cam, w, h, hips)) {
                (Some(s), Some(p)) => vec![((s[0] - p[0]) * aspect).hypot(s[1] - p[1]) - frac],
                _ => vec![BEHIND],
            },
        })
        .collect()
}

fn cost(r: &[f32]) -> f32 {
    r.iter().map(|x| x * x).sum()
}

/// Solves `a x = b` for n <= 3 by Gaussian elimination with partial pivoting; `None` when singular.
fn linsolve(mut a: Vec<Vec<f32>>, mut b: Vec<f32>) -> Option<Vec<f32>> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))?;
        if a[p][c].abs() < 1e-12 {
            return None;
        }
        a.swap(c, p);
        b.swap(c, p);
        for r in c + 1..n {
            let k = a[r][c] / a[c][c];
            for k2 in c..n {
                a[r][k2] -= k * a[c][k2];
            }
            b[r] -= k * b[c];
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        x[r] = (b[r] - (r + 1..n).map(|k| a[r][k] * x[k]).sum::<f32>()) / a[r][r];
    }
    Some(x)
}

/// The camera that best meets `goals`, starting from `cam`. With fewer constraints than parameters the damping keeps the
/// unconstrained ones near the start (one point goal keeps the camera distance).
pub fn solve(cam: &CameraDef, w: u32, h: u32, goals: &[Goal], mode: Mode) -> CameraDef {
    let d = [0, 1, 2].map(|i| cam.target[i] - cam.pos[i]);
    let len = super::dot(d, d).sqrt().max(1e-3);
    let right = super::norm(super::cross(d, [0.0, 1.0, 0.0])).unwrap_or([1.0, 0.0, 0.0]);
    let up = super::cross(right, super::norm(d).unwrap_or([0.0, 0.0, -1.0]));
    let make = |x: &[f32]| match mode {
        Mode::Pan => {
            let pos = [0, 1, 2].map(|i| cam.pos[i] + x[0] * right[i] + x[1] * up[i]);
            CameraDef { pos, target: [0, 1, 2].map(|i| pos[i] + d[i]), ..cam.clone() }
        }
        Mode::Position => CameraDef { pos: [x[0], x[1], x[2]], target: [0, 1, 2].map(|i| x[i] + d[i]), ..cam.clone() },
        Mode::Aim => {
            let (pitch, yaw) = (x[1].clamp(-MAX_PITCH, MAX_PITCH), x[0]);
            let dir = [pitch.cos() * yaw.sin(), pitch.sin(), pitch.cos() * yaw.cos()];
            CameraDef { target: [0, 1, 2].map(|i| cam.pos[i] + dir[i] * len), ..cam.clone() }
        }
    };
    let mut x: Vec<f32> = match mode {
        Mode::Position => cam.pos.to_vec(),
        Mode::Pan => vec![0.0, 0.0],
        // Start looking at the point goals: a point behind the camera has a flat residual, so the solve could not turn to it.
        Mode::Aim => {
            let points: Vec<V3> = goals.iter().filter_map(|g| if let Goal::Point { world, .. } = g { Some(*world) } else { None }).collect();
            let look = if points.is_empty() {
                d
            } else {
                let n = points.len() as f32;
                [0, 1, 2].map(|i| points.iter().map(|p| p[i]).sum::<f32>() / n - cam.pos[i])
            };
            let look = if super::dot(look, look) > 1e-8 { look } else { d };
            vec![look[0].atan2(look[2]), look[1].atan2(look[0].hypot(look[2]))]
        }
    };
    if goals.is_empty() {
        return make(&x);
    }
    let n = x.len();
    let mut r = residuals(&make(&x), w, h, goals);
    let mut lambda = 1e-3;
    for _ in 0..60 {
        let eps = 1e-3 * if mode != Mode::Aim { len.max(1.0) } else { 1.0 };
        let jac: Vec<Vec<f32>> = (0..n)
            .map(|k| {
                let mut xp = x.clone();
                xp[k] += eps;
                residuals(&make(&xp), w, h, goals).iter().zip(&r).map(|(a, b)| (a - b) / eps).collect()
            })
            .collect();
        let jtj: Vec<Vec<f32>> = (0..n).map(|i| (0..n).map(|j| jac[i].iter().zip(&jac[j]).map(|(a, b)| a * b).sum()).collect()).collect();
        let jtr: Vec<f32> = (0..n).map(|i| -jac[i].iter().zip(&r).map(|(a, b)| a * b).sum::<f32>()).collect();
        let mut improved = false;
        while lambda < 1e6 {
            let damped = (0..n).map(|i| (0..n).map(|j| jtj[i][j] + if i == j { lambda * (1.0 + jtj[i][i]) } else { 0.0 }).collect()).collect();
            let Some(step) = linsolve(damped, jtr.clone()) else { break };
            let next: Vec<f32> = x.iter().zip(&step).map(|(a, b)| a + b).collect();
            let rn = residuals(&make(&next), w, h, goals);
            if cost(&rn) < cost(&r) {
                (x, r, lambda) = (next, rn, (lambda / 10.0).max(1e-7));
                improved = true;
                break;
            }
            lambda *= 10.0;
        }
        if !improved || cost(&r) < 1e-10 {
            break;
        }
    }
    make(&x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> CameraDef {
        CameraDef { pos: [0.0, 1.5, 5.0], target: [0.0, 1.5, 0.0], ..Default::default() }
    }

    fn at(c: &CameraDef, p: V3) -> [f32; 2] {
        project(c, 160, 90, p).unwrap()
    }

    fn close(a: [f32; 2], b: [f32; 2]) {
        assert!((a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3, "{a:?} != {b:?}");
    }

    #[test]
    fn one_point_lands_and_keeps_direction_and_distance() {
        let c = solve(&cam(), 160, 90, &[Goal::Point { world: [0.0, 1.6, 0.0], uv: [1.0 / 3.0, 0.4] }], Mode::Position);
        close(at(&c, [0.0, 1.6, 0.0]), [1.0 / 3.0, 0.4]);
        assert_eq!([0, 1, 2].map(|i| c.target[i] - c.pos[i]), [0.0, 0.0, -5.0]);
        assert!((c.pos[2] - 5.0).abs() < 0.05, "{:?}", c.pos);
        assert_eq!((c.focal_length_mm, c.roll_deg), (50.0, 0.0));
    }

    #[test]
    fn two_points_keep_order_and_torso_sets_distance() {
        let (a, b) = ([-0.5, 1.6, 0.0], [0.5, 1.6, 0.0]);
        let goals = [Goal::Point { world: a, uv: [0.3, 0.4] }, Goal::Point { world: b, uv: [0.7, 0.4] }];
        let c = solve(&cam(), 160, 90, &goals, Mode::Position);
        close(at(&c, a), [0.3, 0.4]);
        close(at(&c, b), [0.7, 0.4]);
        let torso = [Goal::Point { world: [0.0, 1.5, 0.0], uv: [0.5, 0.5] }, Goal::Torso { shoulders: [0.0, 1.5, 0.0], hips: [0.0, 0.9, 0.0], frac: 0.5 }];
        let c = solve(&cam(), 160, 90, &torso, Mode::Position);
        let (s, h) = (at(&c, [0.0, 1.5, 0.0]), at(&c, [0.0, 0.9, 0.0]));
        assert!(((h[1] - s[1]) - 0.5).abs() < 1e-3, "{s:?} {h:?}");
    }

    #[test]
    fn pan_keeps_the_distance() {
        let c = solve(&cam(), 160, 90, &[Goal::Point { world: [0.3, 1.0, 0.0], uv: [0.5, 0.5] }], Mode::Pan);
        close(at(&c, [0.3, 1.0, 0.0]), [0.5, 0.5]);
        assert!((c.pos[2] - 5.0).abs() < 1e-5 && (c.pos[0] - 0.3).abs() < 1e-3, "{:?}", c.pos);
    }

    #[test]
    fn aim_turns_from_a_fixed_eye() {
        let eye = CameraDef { pos: [0.0, 1.65, 0.0], target: [0.0, 1.65, 1.0], ..Default::default() };
        let world = [2.0, 1.2, 4.0];
        let c = solve(&eye, 160, 90, &[Goal::Point { world, uv: [0.5, 0.5] }], Mode::Aim);
        assert_eq!(c.pos, eye.pos);
        close(at(&c, world), [0.5, 0.5]);
        // A target behind the starting view is still reached.
        let behind = [1.0, 1.0, -3.0];
        let c = solve(&eye, 160, 90, &[Goal::Point { world: behind, uv: [0.4, 0.5] }], Mode::Aim);
        close(at(&c, behind), [0.4, 0.5]);
    }
}
