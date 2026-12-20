//! T-057 sockets and T-062 lookAt/aimAt on the real test rigs, checked against the evaluated landmarks `frame_report` uses.

use bevy::math::{Quat, Vec3};
use ragatta_capture::frame::{PlacementObservation, project};
use ragatta_core::{AppState, AssetDef, Diff, Placement, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, RuntimeError};
use serde_json::json;
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const W: u32 = 320;
const H: u32 = 240;

/// The fixture rigs with calibrated joints: RiggedFigure as `fig` at the origin, CesiumMan as `man` at x=1.2, and a 5 cm `gun`
/// box whose pivot is its centre. `edit` adjusts the placements before the scene loads.
fn state(edit: impl FnOnce(&mut std::collections::BTreeMap<String, Placement>)) -> AppState {
    let mut state = AppState::default();
    let gun: AssetDef = serde_json::from_value(json!({ "id": "BOX", "name": "box", "sourceUri": "builtin:box", "pivot": [0, 0.5, 0] })).unwrap();
    for mut a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap().into_iter().chain([gun]) {
        let map = |pairs: &[(&str, &str)]| pairs.iter().map(|(b, n)| (b.to_string(), serde_json::from_value(json!(n)).unwrap())).collect::<Vec<_>>();
        match a.id.as_str() {
            // `upper_arm.R` names the forearm joint here, so its only child is the hand: aiming it puts the hand on the aim line.
            "TEST-RIGGEDFIGURE" => {
                a.legacy_map.remove("forearm.R");
                a.legacy_map.extend(map(&[("upper_arm.R", "arm_joint_R_2"), ("hand.R", "arm_joint_R_3"), ("neck", "neck_joint_1"), ("head", "neck_joint_2")]));
                a.poses.values_mut().for_each(|p| {
                    p.legacy_euler.remove("forearm.R");
                });
            }
            "TEST-CESIUMMAN" => a.legacy_map.extend(map(&[("neck", "Skeleton_neck_joint_1"), ("head", "Skeleton_neck_joint_2")])),
            _ => {}
        }
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    let (mut fig, mut man) = (scene.placements.remove("pl_fig").unwrap(), scene.placements.remove("pl_man").unwrap());
    (fig.id, fig.pose_or_anim, fig.transform.pos) = ("fig".into(), None, [0.0; 3]);
    (man.id, man.transform.pos) = ("man".into(), [1.2, 0.0, 0.0]);
    let mut gun = man.clone();
    (gun.id, gun.asset_id, gun.transform.pos, gun.transform.scale) = ("gun".into(), "BOX".into(), [0.0, 0.0, 2.0], [0.05; 3]);
    scene.placements = [fig, man, gun].into_iter().map(|p| (p.id.clone(), p)).collect();
    edit(&mut scene.placements);
    let mut state = reconcile(&state, Diff::LoadScene { scene }).unwrap().0;
    (state.active_camera.pos, state.active_camera.target) = ([0.4, 1.0, 4.0], [0.4, 0.8, 0.0]);
    state
}

fn socket(p: &mut std::collections::BTreeMap<String, Placement>) {
    p.get_mut("fig").unwrap().sockets = serde_json::from_value(json!([{ "joint": "hand.R", "placementId": "gun" }])).unwrap();
}

fn vec3(v: &serde_json::Value) -> Option<Vec3> {
    let a = v.as_array()?;
    Some(Vec3::new(a[0].as_f64()? as f32, a[1].as_f64()? as f32, a[2].as_f64()? as f32))
}

fn get<'a>(obs: &'a [PlacementObservation], id: &str) -> &'a PlacementObservation {
    obs.iter().find(|o| o.id == id).unwrap_or_else(|| panic!("no {id}"))
}

fn bone(obs: &[PlacementObservation], id: &str, name: &str) -> Vec3 {
    Vec3::from(get(obs, id).landmarks.as_ref().and_then(|l| l[name]).unwrap_or_else(|| panic!("{id} has no {name}")))
}

/// Pixel distance between the gun's un-occluded silhouette centre and the projection of `hand`.
fn gun_offset_px(state: &AppState, obs: &[PlacementObservation], hand: Vec3) -> f32 {
    let [x0, y0, x1, y1] = get(obs, "gun").bounds.expect("the gun is in frame").map(|n| n as f32);
    let [u, v] = project(&state.active_camera, W, H, hand.to_array()).expect("the hand is in front of the camera");
    ((x0 + x1) / 2.0 - u * W as f32).hypot((y0 + y1) / 2.0 - v * H as f32)
}

#[test]
fn a_socketed_prop_follows_the_hand_through_rotation_poses_and_clips() {
    let engine = CaptureEngine::spawn(24);
    let observe = |s: &AppState| engine.observe(s.clone(), W, H);
    let rest = state(socket);
    let first = observe(&rest);
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let first = first.expect("observe");
    let turned = state(|p| {
        socket(p);
        p.get_mut("fig").unwrap().transform.rot[1] = std::f32::consts::FRAC_PI_2;
    });
    let seated = state(|p| {
        socket(p);
        p.get_mut("fig").unwrap().pose_or_anim = Some("seated".into());
    });
    let clip = |t: f32| {
        state(move |p| {
            socket(p);
            let fig = p.get_mut("fig").unwrap();
            (fig.pose_or_anim, fig.anim_time_sec) = (Some("clip0".into()), Some(t));
        })
    };
    let (early, late) = (clip(0.3), clip(0.9));
    let hidden = state(|p| {
        socket(p);
        p.get_mut("fig").unwrap().visible = false;
    });
    let cases: Vec<(&str, &AppState, Vec<PlacementObservation>)> =
        [("rest", &rest), ("turned", &turned), ("seated", &seated), ("clip 0.3", &early), ("clip 0.9", &late), ("hidden parent", &hidden)]
            .into_iter()
            .map(|(name, s)| (name, s, observe(s).unwrap_or_else(|e| panic!("{name}: {e}"))))
            .collect();
    engine.shutdown();
    assert_eq!(first, cases[0].2, "deterministic");

    let mut hands = vec![];
    for (name, s, obs) in &cases[..5] {
        let hand = bone(obs, "fig", "hand.R");
        let off = gun_offset_px(s, obs, hand);
        assert!(off < 3.0, "{name}: the gun is {off:.1} px from the hand at {hand}");
        hands.push(hand);
    }
    assert!(hands[0].distance(hands[1]) > 0.1, "turning the body moves the hand");
    assert!(hands[0].distance(hands[2]) > 0.1, "the seated pose moves the hand");
    assert!(hands[3].distance(hands[4]) > 0.01, "the clip moves the hand between frames");
    // A hidden parent is still evaluated, so its prop stays in its hand.
    let (_, s, obs) = &cases[5];
    assert!(obs.iter().all(|o| o.id != "fig"), "the hidden parent is not reported");
    assert!(gun_offset_px(s, obs, hands[0]) < 3.0, "the gun stays at the hidden parent's hand");
}

#[test]
fn look_and_aim_follow_points_and_moving_bones_without_turning_the_body() {
    let engine = CaptureEngine::spawn(24);
    let man_at = |t: f32| {
        move |p: &mut std::collections::BTreeMap<String, Placement>| {
            let man = p.get_mut("man").unwrap();
            (man.pose_or_anim, man.anim_time_sec) = (Some("clip0".into()), Some(t));
        }
    };
    let base = engine.observe(state(man_at(0.2)), W, H);
    if let Err(RuntimeError::EngineUnavailable(m)) = &base {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let base = base.expect("observe");
    let with = |t: f32, rig: serde_json::Value| {
        let s = state(|p| {
            man_at(t)(p);
            let fig = p.get_mut("fig").unwrap();
            fig.look_at = rig.get("lookAt").map(|v| serde_json::from_value(v.clone()).unwrap());
            fig.aim_at = rig.get("aimAt").map(|v| serde_json::from_value(v.clone()).unwrap());
        });
        engine.observe(s, W, H)
    };
    let point = [2.0, 1.6, 1.0];
    let looks = [(0.2, json!(point)), (0.2, json!("man:head")), (0.8, json!("man:head"))];
    let looked: Vec<_> = looks.iter().map(|(t, target)| with(*t, json!({ "lookAt": { "target": target, "joints": ["neck"] } })).expect("lookAt")).collect();
    let aims = [(0.2, json!([-1.5, 2.0, 1.0])), (0.2, json!("man:head")), (0.8, json!("man:head"))];
    let aimed: Vec<_> = aims.iter().map(|(t, target)| with(*t, json!({ "aimAt": { "joint": "upper_arm.R", "target": target } })).expect("aimAt")).collect();
    let man_late = engine.observe(state(man_at(0.8)), W, H).expect("observe");
    let on_joint = bone(&base, "fig", "upper_arm.R").to_array();
    let degenerate = with(0.2, json!({ "aimAt": { "joint": "upper_arm.R", "target": on_joint } }));
    engine.shutdown();

    let fig = state(|_| {}).library["TEST-RIGGEDFIGURE"].forward_axis.map_or(Vec3::Z, Vec3::from);
    let (neck, head) = (bone(&base, "fig", "neck"), bone(&base, "fig", "head"));
    let man_head = |t: f32| bone(if t < 0.5 { &base } else { &man_late }, "man", "head");
    assert!(man_head(0.2).distance(man_head(0.8)) > 0.01, "the target bone moves between the two clip times");
    for ((t, target), obs) in looks.iter().zip(&looked) {
        let to = vec3(target).unwrap_or_else(|| man_head(*t));
        // joints = [neck]: the neck (also the aim point) turns the forward axis onto the target, carrying the head with it.
        let want = neck + Quat::from_rotation_arc(fig, (to - neck).normalize()) * (head - neck);
        let got = bone(obs, "fig", "head");
        assert!(got.distance(want) < 2e-3, "lookAt {target} at {t}: head {got}, want {want}");
        for unmoved in ["neck", "upper_arm.L", "thigh.L", "thigh.R"] {
            assert!(bone(obs, "fig", unmoved).distance(bone(&base, "fig", unmoved)) < 1e-4, "lookAt moved {unmoved}");
        }
    }
    for ((t, target), obs) in aims.iter().zip(&aimed) {
        let to = vec3(target).unwrap_or_else(|| man_head(*t));
        let (joint, hand) = (bone(obs, "fig", "upper_arm.R"), bone(obs, "fig", "hand.R"));
        let cos = (hand - joint).normalize().dot((to - joint).normalize());
        assert!(cos > 0.999, "aimAt {target} at {t}: cos {cos}");
        assert!(bone(obs, "fig", "head").distance(head) < 1e-4, "aimAt moved the head");
    }
    assert!(matches!(degenerate, Err(RuntimeError::Asset(m)) if m.contains("degenerate")));
}
