//! F-033: solve a static camera for one cut anchor from evaluated frame reports, optionally from a character's eye-level POV.
use super::capture::CaptureStillReq;
use super::*;
use ragatta_capture::frame::solve::{Goal, Mode, solve};
use ragatta_capture::frame::{self, PlacementObservation, V3};

/// Measure, solve and re-measure at most this many times.
const ROUNDS: usize = 4;
/// A round within this (normalized units) of every screen goal stops early; never finer than one pixel, which a silhouette cannot resolve.
const TOLERANCE: f32 = 0.005;
/// Clipped mesh head tops are pulled down to this margin from the top edge (the report's clip margin plus a little).
const HEAD_TOP_V: f32 = 0.05;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FrameTarget {
    pub placement_id: String,
    /// Desired normalized screen position, origin top-left.
    pub screen_u: f32,
    pub screen_v: f32,
    /// Shoulder-to-hip distance as a fraction of image height (sets the camera distance).
    pub torso_height_frac: Option<f32>,
    /// head | neck | hand.L | hand.R | eye.L | eye.R (default: the placement's silhouette centre).
    pub landmark: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FrameCutReq {
    /// Anchor whose camera is replaced: start (default) | end. Required when `frame` is given.
    pub anchor: Option<String>,
    /// Zero-based frame whose evaluated state is framed (default: the destination anchor's frame).
    pub frame: Option<u32>,
    pub targets: Vec<FrameTarget>,
    /// Minimum gap between each target's silhouette and the image edges, as a fraction (default 0.05).
    pub margin: Option<f32>,
    /// Place the camera at this placement's evaluated eyes (else head) and solve only the aim.
    pub pov_placement_id: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

fn landmark(o: &PlacementObservation, name: &str) -> Option<V3> {
    o.landmarks.as_ref()?.get(name).copied().flatten()
}

fn mid(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|i| (a[i] + b[i]) / 2.0)
}

/// Shoulder and hip midpoints with the same fallbacks as the report's `torsoHeightFraction`.
fn torso(o: &PlacementObservation) -> Option<(V3, V3)> {
    let pair = |a, b| Some(mid(landmark(o, a)?, landmark(o, b)?));
    let shoulders = pair("upper_arm.L", "upper_arm.R").or_else(|| landmark(o, "chest")).or_else(|| landmark(o, "neck"))?;
    let hips = pair("thigh.L", "thigh.R").or_else(|| landmark(o, "pelvis")).or_else(|| landmark(o, "spine"))?;
    Some((shoulders, hips))
}

impl Service {
    pub fn frame_cut(&self, cut_id: String, r: FrameCutReq) -> ApiResult {
        if r.frame.is_some() && r.anchor.is_none() {
            return Err(ApiError::bad("with frame, give anchor too: it names the anchor whose camera is replaced"));
        }
        let dest = anchor(&r.anchor)?;
        if r.targets.is_empty() {
            return Err(ApiError::bad("give at least one target"));
        }
        for t in &r.targets {
            if !(0.0..=1.0).contains(&t.screen_u) || !(0.0..=1.0).contains(&t.screen_v) {
                return Err(ApiError::bad(format!("target `{}`: screen_u and screen_v must lie in 0..=1", t.placement_id)));
            }
            if t.torso_height_frac.is_some_and(|f| !(f > 0.0 && f <= 1.0)) {
                return Err(ApiError::bad(format!("target `{}`: torso_height_frac must lie in (0, 1]", t.placement_id)));
            }
            if let Some(l) = t.landmark.as_deref().filter(|l| !frame::REPORTED_LANDMARKS.contains(l)) {
                return Err(ApiError::bad(format!("target `{}`: unknown landmark `{l}`", t.placement_id)));
            }
        }
        let margin = r.margin.unwrap_or(0.05);
        if !(0.0..0.45).contains(&margin) {
            return Err(ApiError::bad("margin must lie in 0..0.45"));
        }

        // One consistent read-solve-write: no other edit can land between the evaluated state and the saved camera.
        let _transition = self.transition.lock().unwrap();
        let live = self.bus.state();
        let still = CaptureStillReq {
            cut_id: cut_id.clone(),
            anchor: r.frame.is_none().then(|| r.anchor.clone()).flatten(),
            frame: r.frame,
            overlay: false,
            overlay_placements: None,
            overlay_kinds: None,
            photo: Default::default(),
        };
        let (mut state, frame_no) = still.evaluate(&live)?;
        let scene = state.active_scene().ok_or_else(|| rejected(ReconcileError::NoActiveScene))?;
        let (w, h) = (r.width.unwrap_or(scene.render_width), r.height.unwrap_or(scene.render_height));
        for id in r.targets.iter().map(|t| &t.placement_id).chain(&r.pov_placement_id) {
            if !scene.placements.contains_key(id) {
                return Err(rejected(ReconcileError::UnknownPlacement(id.clone())));
            }
        }
        let origins: BTreeMap<String, V3> =
            r.targets.iter().filter_map(|t| Some((t.placement_id.clone(), scene.world_transform(&t.placement_id)?.pos))).collect();
        let base = live.active_scene().and_then(|s| s.cuts.iter().find(|c| c.id == cut_id)).map(|c| c.anchor(dest).camera.clone());
        let mut cam = base.ok_or_else(|| rejected(ReconcileError::UnknownCut(cut_id.clone())))?;
        let mut observe = |cam: &CameraDef| -> Result<Vec<PlacementObservation>, ApiError> {
            state.active_camera = cam.clone();
            Ok(self.engine.observe(state.clone(), w, h)?)
        };

        let mut obs = observe(&cam)?;
        let (mode, eye_source) = match &r.pov_placement_id {
            None => (Mode::Position, None),
            Some(id) => {
                let o = obs.iter().find(|o| &o.id == id);
                let eyes = o.and_then(|o| Some(mid(landmark(o, "eye.L")?, landmark(o, "eye.R")?)));
                let (eye, source) = match (eyes, o.and_then(|o| landmark(o, "head"))) {
                    (Some(e), _) => (e, "eyes"),
                    (None, Some(head)) => (head, "head"),
                    _ => return Err(ApiError::bad(format!("pov placement `{id}` has no evaluated eyes or head at this frame (hidden, or not a rig)"))),
                };
                let look = [0, 1, 2].map(|i| cam.target[i] - cam.pos[i]);
                cam = CameraDef { pos: eye, target: [0, 1, 2].map(|i| eye[i] + look[i]), ..cam };
                obs = observe(&cam)?;
                (Mode::Aim, Some(source))
            }
        };

        let mut rounds = 0;
        let mut report = frame::report(&cam, w, h, &obs);
        while rounds < ROUNDS {
            let mut goals = vec![];
            let mut worst: f32 = 0.0;
            for t in &r.targets {
                let o = obs.iter().find(|o| o.id == t.placement_id);
                let rec = report.iter().find(|p| p["id"] == t.placement_id.as_str());
                let (Some(o), Some(rec)) = (o, rec) else {
                    return Err(ApiError::bad(format!("target `{}` is not visible at this frame", t.placement_id)));
                };
                let want = [t.screen_u, t.screen_v];
                let (world, uv, seen) = match t.landmark.as_deref() {
                    Some(name) => {
                        let p = landmark(o, name).ok_or_else(|| ApiError::bad(format!("target `{}`: landmark `{name}` is unavailable", t.placement_id)))?;
                        (p, want, frame::project(&cam, w, h, p))
                    }
                    // The silhouette centre has no world point: aim the placement origin, offset by where the centre is seen. A
                    // silhouette cut by an image edge has a false centre, so aim the hips (else head, else origin) until it is whole.
                    None => {
                        let seen = rec["screen"].as_array().map(|s| [s[0].as_f64().unwrap_or(0.0) as f32, s[1].as_f64().unwrap_or(0.0) as f32]);
                        let b = &rec["bounds"];
                        let whole = ["left", "top"].iter().all(|e| b[e].as_f64().is_some_and(|v| v > 0.0))
                            && ["right", "bottom"].iter().all(|e| b[e].as_f64().is_some_and(|v| v < 1.0));
                        let origin = origins[&t.placement_id];
                        match seen.zip(frame::project(&cam, w, h, origin)).filter(|_| whole) {
                            Some((s, o)) => (origin, [want[0] - (s[0] - o[0]), want[1] - (s[1] - o[1])], seen),
                            None => (torso(o).map(|t| t.1).or_else(|| landmark(o, "head")).unwrap_or(origin), want, seen),
                        }
                    }
                };
                worst = worst.max(seen.map_or(1.0, |s| (s[0] - want[0]).abs().max((s[1] - want[1]).abs())));
                goals.push(Goal::Point { world, uv });
                if let Some(frac) = t.torso_height_frac {
                    let (shoulders, hips) = torso(o).ok_or_else(|| ApiError::bad(format!("target `{}`: torso landmarks are unavailable", t.placement_id)))?;
                    if let Some(now) = rec["torsoHeightFraction"].as_f64() {
                        worst = worst.max((now as f32 - frac).abs());
                    }
                    goals.push(Goal::Torso { shoulders, hips, frac });
                }
                // Only a mesh-measured head top is trusted as a clearance guard; a bone estimate is reported as unverified.
                if rec["headTopSource"] == "mesh" && rec["headClipped"] == true {
                    let top = landmark(o, frame::HEAD_TOP).expect("mesh source implies a head top");
                    goals.push(Goal::Below { world: top, v: HEAD_TOP_V });
                    worst = 1.0;
                }
            }
            // Distance is free when no torso fraction pins it: dolly back until the targets fit inside the margins.
            let free = mode == Mode::Position && r.targets.iter().all(|t| t.torso_height_frac.is_none());
            if worst < TOLERANCE.max(1.0 / w.min(h) as f32) && !(free && fit_ratio(&report, &r.targets, margin) > 1.0) {
                break;
            }
            // A single point leaves the distance to the margins (or to the start camera).
            let mode = if mode == Mode::Position && goals.len() == 1 { Mode::Pan } else { mode };
            cam = solve(&cam, w, h, &goals, mode);
            if free {
                obs = observe(&cam)?;
                report = frame::report(&cam, w, h, &obs);
                let k = fit_ratio(&report, &r.targets, margin);
                if k > 1.0 {
                    let centre = mid(
                        origins.values().fold([f32::MAX; 3], |a, p| [0, 1, 2].map(|i| a[i].min(p[i]))),
                        origins.values().fold([f32::MIN; 3], |a, p| [0, 1, 2].map(|i| a[i].max(p[i]))),
                    );
                    let back = [0, 1, 2].map(|i| (cam.pos[i] - centre[i]) * (k - 1.0));
                    cam = CameraDef { pos: [0, 1, 2].map(|i| cam.pos[i] + back[i]), target: [0, 1, 2].map(|i| cam.target[i] + back[i]), ..cam };
                    cam = solve(&cam, w, h, &goals, mode);
                }
            }
            obs = observe(&cam)?;
            report = frame::report(&cam, w, h, &obs);
            rounds += 1;
        }

        let diagnostics = diagnostics(&report, &r.targets, margin, eye_source, rounds);
        self.dispatch_locked(Diff::SetCutCamera { cut_id: cut_id.clone(), anchor: dest, camera: cam.clone() })?;
        let warnings = self.anchor_follow_warnings(&cut_id, dest);
        Ok(json!({"cutId":cut_id,"anchor":dest,"frame":frame_no,"camera":cam,"report":{"width":w,"height":h,"placements":report},"diagnostics":diagnostics,
            "warnings":warnings}))
    }
}

/// How much farther the camera must be for every target's silhouette to fit inside the margins (1 when it already fits).
/// Dollying back by `k` shrinks each edge's distance from the target's requested screen point (which the solve holds) by about
/// `1/k`, so each side needs `k >= reach / room`, measured from that point.
fn fit_ratio(report: &[Value], targets: &[FrameTarget], margin: f32) -> f32 {
    let m = margin as f64;
    let mut k: f64 = 1.0;
    for t in targets {
        let b = &report.iter().find(|p| p["id"] == t.placement_id.as_str()).map_or(Value::Null, |p| p["bounds"].clone());
        let (Some(l), Some(tp), Some(r), Some(bt)) = (b["left"].as_f64(), b["top"].as_f64(), b["right"].as_f64(), b["bottom"].as_f64()) else { continue };
        let (u, v) = (t.screen_u as f64, t.screen_v as f64);
        // A box cut by an image edge may extend past it: treat that side as at least 25% longer than what is seen.
        let cut = |edge: f64| if edge <= 0.0 || edge >= 1.0 { 1.25 } else { 1.0 };
        // (over the margin, distance from the point to the edge, room from the point to the margin line)
        for (over, reach, room) in [
            (l < m, (u - l) * cut(l), u - m),
            (r > 1.0 - m, (r - u) * cut(r), 1.0 - m - u),
            (tp < m, (v - tp) * cut(tp), v - m),
            (bt > 1.0 - m, (bt - v) * cut(bt), 1.0 - m - v),
        ] {
            // A requested point inside the margin cannot be fixed by distance; diagnostics report it.
            if over && room > 0.0 && reach > 0.0 {
                k = k.max(reach / room);
            }
        }
    }
    (k.max(1.0) * if k > 1.0 { 1.02 } else { 1.0 }) as f32
}

fn diagnostics(report: &[Value], targets: &[FrameTarget], margin: f32, eye_source: Option<&str>, rounds: usize) -> Value {
    let m = margin as f64;
    let r4 = |v: f64| (v * 10_000.0).round() / 10_000.0;
    let mut residuals = vec![];
    let mut margin_violations = vec![];
    let mut achievable_margins = vec![];
    let mut conflicts = vec![];
    let mut head = serde_json::Map::new();
    let mut max_err = 0.0_f64;
    for t in targets {
        let Some(rec) = report.iter().find(|p| p["id"] == t.placement_id.as_str()) else { continue };
        let seen = t.landmark.as_deref().map_or_else(|| rec["screen"].clone(), |name| rec["landmarks"][name]["screen"].clone());
        let err = seen.as_array().map(|s| (s[0].as_f64().unwrap_or(0.0) - t.screen_u as f64).hypot(s[1].as_f64().unwrap_or(0.0) - t.screen_v as f64));
        if let Some(e) = err {
            max_err = max_err.max(e);
        }
        residuals.push(json!({"placementId":t.placement_id,"want":[t.screen_u,t.screen_v],"screen":seen,"error":err,"torsoHeightFraction":rec["torsoHeightFraction"],"wantTorsoHeightFraction":t.torso_height_frac}));
        // Compare against margins in f32, matching the request fields and avoiding a false
        // outside result from promoting separately rounded f32 values to f64.
        if t.screen_u < margin || t.screen_u > 1.0_f32 - margin || t.screen_v < margin || t.screen_v > 1.0_f32 - margin {
            conflicts.push(json!({"reason":"targetInsideMargin","placementId":t.placement_id,"want":[t.screen_u,t.screen_v],"margin":margin}));
        }
        let b = &rec["bounds"];
        if let (Some(l), Some(tp), Some(r), Some(bt)) = (b["left"].as_f64(), b["top"].as_f64(), b["right"].as_f64(), b["bottom"].as_f64()) {
            let (rm, bm) = (1.0 - r, 1.0 - bt);
            let min_m = l.min(tp).min(rm).min(bm);
            achievable_margins.push(json!({"placementId":t.placement_id,"left":r4(l),"top":r4(tp),"right":r4(rm),"bottom":r4(bm),"minMargin":r4(min_m)}));
        }
        let edges: Vec<&str> = [
            ("left", b["left"].as_f64().is_some_and(|v| v < m)),
            ("top", b["top"].as_f64().is_some_and(|v| v < m)),
            ("right", b["right"].as_f64().is_some_and(|v| v > 1.0 - m)),
            ("bottom", b["bottom"].as_f64().is_some_and(|v| v > 1.0 - m)),
        ]
        .into_iter()
        .filter_map(|(e, bad)| bad.then_some(e))
        .collect();
        if !edges.is_empty() {
            margin_violations.push(json!({"placementId":t.placement_id,"edges":edges}));
        }
        let clearance = match (rec["headTopSource"].as_str(), rec["headClipped"].as_bool()) {
            (Some("mesh"), Some(true)) => "clipped",
            (Some("mesh"), Some(false)) => "ok",
            (Some(_), _) => "unverified",
            _ => "unavailable",
        };
        head.insert(t.placement_id.clone(), json!(clearance));
    }
    if targets.iter().any(|t| t.torso_height_frac.is_some()) && !margin_violations.is_empty() {
        conflicts.push(json!({"reason":"torsoScaleLocksDistance","marginViolations":margin_violations.len()}));
    }
    if targets.len() >= 2 && max_err > 0.05 {
        conflicts.push(json!({"reason":"multiTargetSpreadConflict","maxResidual":r4(max_err)}));
    }
    json!({"eyeSource":eye_source,"residuals":residuals,"marginViolations":margin_violations,"achievableMargins":achievable_margins,"conflicts":conflicts,"headClearance":head,"rounds":rounds})
}
