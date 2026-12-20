//! T-066: `builtin:sprite` placements: camera-facing, alpha-blended in pbr, alpha-cut in mask/depth/cel, toggled per cut, socketed.

use bevy::math::Vec3;
use ragatta_capture::frame::{PlacementObservation, project};
use ragatta_core::{AppState, AssetDef, CutAnchorMode, CutDef, Diff, Placement, RenderPassMode, load_library_file, load_scene_file, reconcile};
use ragatta_runtime::{CaptureEngine, CaptureRequest, RuntimeError};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const W: u32 = 320;
const H: u32 = 240;
/// The sprite's centre and size (a 0.6 m square).
const AT: [f32; 3] = [0.0, 1.0, 1.0];
const SIZE: f32 = 0.6;
/// A point inside the quad but outside the disc: a transparent texel.
const CORNER: [f32; 3] = [AT[0] + 0.25, AT[1] + 0.25, AT[2]];

/// 64x64 opaque red disc (radius 0.35 of the side) on full transparency: ~38% of the quad.
fn disc(path: &Path) {
    image::RgbaImage::from_fn(64, 64, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - 32.0, y as f32 + 0.5 - 32.0);
        image::Rgba(if dx.hypot(dy) < 0.35 * 64.0 { [230, 20, 20, 255] } else { [0, 255, 0, 0] })
    })
    .save(path)
    .unwrap();
}

/// CesiumMan as `man` at x=1.2 (hand.R mapped) and sprite `fx` at `AT` with `color` = `tex`, seen straight on from z=4.
fn state(tex: &str, edit: impl FnOnce(&mut BTreeMap<String, Placement>)) -> AppState {
    let mut state = AppState::default();
    let fx: AssetDef = serde_json::from_value(json!({ "id": "FX", "name": "fx", "sourceUri": "builtin:sprite" })).unwrap();
    for mut a in load_library_file(&Path::new(ROOT).join("assets/test/test-library.json")).unwrap().into_iter().chain([fx]) {
        if a.id == "TEST-CESIUMMAN" {
            a.legacy_map.insert("hand.R".into(), serde_json::from_value(json!("Skeleton_arm_joint_R__3_")).unwrap());
        }
        state = reconcile(&state, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&Path::new(ROOT).join("assets/test/scene.json")).unwrap();
    let mut man = scene.placements.remove("pl_man").unwrap();
    (man.id, man.transform.pos) = ("man".into(), [1.2, 0.0, 0.0]);
    let mut fx = man.clone();
    (fx.id, fx.asset_id, fx.transform.pos, fx.transform.scale) = ("fx".into(), "FX".into(), AT, [SIZE, SIZE, 1.0]);
    fx.material_overrides = [("color".to_string(), tex.to_string())].into();
    scene.placements = [man, fx].into_iter().map(|p| (p.id.clone(), p)).collect();
    edit(&mut scene.placements);
    let mut state = reconcile(&state, Diff::LoadScene { scene }).unwrap().0;
    (state.active_camera.pos, state.active_camera.target) = ([0.0, 1.0, 4.0], AT);
    state
}

fn hide_fx(p: &mut BTreeMap<String, Placement>) {
    p.get_mut("fx").unwrap().visible = false;
}

fn obs<'a>(o: &'a [PlacementObservation], id: &str) -> Option<&'a PlacementObservation> {
    o.iter().find(|o| o.id == id)
}

fn px(state: &AppState, p: [f32; 3]) -> (u32, u32) {
    let [u, v] = project(&state.active_camera, W, H, p).expect("in front of the camera");
    ((u * W as f32) as u32, (v * H as f32) as u32)
}

fn shot(engine: &CaptureEngine, s: &AppState, pass: RenderPassMode, dir: &Path, name: &str) -> Result<image::DynamicImage, RuntimeError> {
    let r = engine.capture(s.clone(), CaptureRequest { width: W, height: H, pass, out_path: dir.join(name) })?;
    Ok(image::open(r.path).unwrap())
}

#[test]
fn a_sprite_faces_every_camera_and_only_its_opaque_texels_count() {
    let dir = tempfile::tempdir().unwrap();
    let tex = dir.path().join("disc.png");
    disc(&tex);
    let tex = tex.display().to_string();
    let engine = CaptureEngine::spawn(24);
    let s = state(&tex, |_| {});
    let first = engine.observe(s.clone(), W, H);
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let run = || -> Result<(), RuntimeError> {
        let flat = state("#FFFFFF", |_| {});
        let disc_px = obs(&first?, "fx").expect("the sprite is observed").silhouette_px;
        let quad_px = obs(&engine.observe(flat.clone(), W, H)?, "fx").unwrap().silhouette_px;
        let ratio = disc_px as f32 / quad_px as f32;
        assert!((0.3..0.47).contains(&ratio), "only alpha >= 0.5 texels are in the mask: {disc_px} of {quad_px} px");

        // Same distance, turned and rolled camera: a camera-facing quad keeps its area; an unturned one would be foreshortened.
        let turn = |mut s: AppState| {
            let d = Vec3::new(1.0, 0.5, 1.0).normalize() * 3.0;
            (s.active_camera.pos, s.active_camera.roll_deg) = ((Vec3::from(AT) + d).to_array(), 30.0);
            s
        };
        let turned = obs(&engine.observe(turn(flat), W, H)?, "fx").unwrap().silhouette_px as f32;
        assert!((turned / quad_px as f32 - 1.0).abs() < 0.1, "the quad faces the turned camera: {turned} vs {quad_px} px");

        // Transparent texels leave the pbr, depth and cel passes as they are without the sprite; the disc does not.
        let hidden = state(&tex, hide_fx);
        let (cx, cy) = px(&s, CORNER);
        let (mx, my) = px(&s, AT);
        for (pass, name) in [(RenderPassMode::PbrLit, "pbr"), (RenderPassMode::Depth, "depth"), (RenderPassMode::CelOutline, "cel")] {
            let with = shot(&engine, &s, pass, dir.path(), &format!("{name}.png"))?.to_rgb16();
            let without = shot(&engine, &hidden, pass, dir.path(), &format!("{name}-hidden.png"))?.to_rgb16();
            let near = |a: &image::Rgb<u16>, b: &image::Rgb<u16>| a.0.iter().zip(b.0).all(|(x, y)| x.abs_diff(y) <= 3 * 257);
            assert!(near(with.get_pixel(cx, cy), without.get_pixel(cx, cy)), "{name}: a transparent texel changed the frame");
            assert!(!near(with.get_pixel(mx, my), without.get_pixel(mx, my)), "{name}: the disc is not drawn");
        }
        let pbr = image::open(dir.path().join("pbr.png")).unwrap().to_rgb8();
        let [r, g, b] = pbr.get_pixel(mx, my).0;
        assert!(r > 180 && g < 60 && b < 60, "unlit texture colour at the centre: {r} {g} {b}");

        // A cut override hides it.
        let cut: CutDef = serde_json::from_value(json!({
            "id": "c1", "order": 0, "name": "c1", "durationFrames": 24, "deterministicSeed": 0,
            "start": { "camera": s.active_camera, "placements": { "fx": { "visible": false } } },
            "end": { "camera": s.active_camera },
        }))
        .unwrap();
        let s = reconcile(&s, Diff::UpsertCut { cut }).unwrap().0;
        let at = |anchor| reconcile(&s, Diff::SwitchCut { cut_id: "c1".into(), anchor, hard_cut: true }).unwrap().0;
        assert!(obs(&engine.observe(at(CutAnchorMode::Start), W, H)?, "fx").is_none(), "hidden at the start anchor");
        assert!(obs(&engine.observe(at(CutAnchorMode::End), W, H)?, "fx").is_some(), "shown at the end anchor");
        Ok(())
    };
    let r = run();
    engine.shutdown();
    r.unwrap();
}

#[test]
fn a_missing_sprite_texture_fails_and_is_retried_once_written() {
    let dir = tempfile::tempdir().unwrap();
    let tex = dir.path().join("late.png");
    let s = state(&tex.display().to_string(), |_| {});
    let engine = CaptureEngine::spawn(24);
    let first = shot(&engine, &s, RenderPassMode::PbrLit, dir.path(), "a.png");
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    disc(&tex);
    let second = shot(&engine, &s, RenderPassMode::SemanticMask, dir.path(), "b.png");
    engine.shutdown();
    assert!(matches!(first, Err(RuntimeError::Asset(_))), "a missing texture must fail the capture: {first:?}");
    assert!(second.is_ok(), "the texture now exists, so the failed handle must be reloaded: {second:?}");
}

#[test]
fn a_socketed_sprite_follows_the_hand_through_a_clip_and_still_faces_the_camera() {
    let dir = tempfile::tempdir().unwrap();
    let tex = dir.path().join("disc.png");
    disc(&tex);
    let at = |t: f32| {
        state(&tex.display().to_string(), |p| {
            let man = p.get_mut("man").unwrap();
            (man.pose_or_anim, man.anim_time_sec) = (Some("clip0".into()), Some(t));
            man.sockets = serde_json::from_value(json!([{ "joint": "hand.R", "placementId": "fx", "rotDeg": [0.0, 90.0, 0.0] }])).unwrap();
        })
    };
    let engine = CaptureEngine::spawn(24);
    let mut centres = vec![];
    for t in [0.2, 0.9] {
        let s = at(t);
        let o = match engine.observe(s.clone(), W, H) {
            Err(RuntimeError::EngineUnavailable(m)) => {
                eprintln!("SKIP: no render engine: {m}");
                return engine.shutdown();
            }
            r => r.expect("observe"),
        };
        let hand = obs(&o, "man").and_then(|m| m.landmarks.as_ref()).and_then(|l| l["hand.R"]).expect("hand.R landmark");
        let fx = obs(&o, "fx").expect("the sprite is in frame");
        let [x0, y0, x1, y1] = fx.bounds.unwrap().map(|n| n as f32);
        let (hx, hy) = px(&s, hand);
        assert!(((x0 + x1) / 2.0 - hx as f32).hypot((y0 + y1) / 2.0 - hy as f32) < 3.0, "t={t}: the sprite sits on the hand");
        // A sprite turned by the socket's 90 degrees would be seen edge-on: a square disc means it still faces the camera.
        let (w, h) = (x1 - x0, y1 - y0);
        assert!(w > 10.0 && (w / h - 1.0).abs() < 0.15, "t={t}: the disc is seen face-on: {w}x{h} px");
        centres.push(((x0 + x1) / 2.0, (y0 + y1) / 2.0));
    }
    engine.shutdown();
    assert!((centres[0].0 - centres[1].0).hypot(centres[0].1 - centres[1].1) > 2.0, "the hand moved between clip times: {centres:?}");
}

#[test]
fn a_sprite_sharing_a_png_with_a_glb_slot_still_gets_its_mask() {
    let dir = tempfile::tempdir().unwrap();
    let tex = dir.path().join("disc.png");
    disc(&tex);
    let tex = tex.display().to_string();
    // The glTF slot loads the file render-world only, first; the sprite then asks for the same path.
    let shared = state(&tex, |p| {
        p.get_mut("man").unwrap().material_overrides.insert("Cesium_Man-effect".into(), tex.clone());
        p.get_mut("fx").unwrap().visible = false;
    });
    let engine = CaptureEngine::spawn(24);
    let first = shot(&engine, &shared, RenderPassMode::PbrLit, dir.path(), "slot.png");
    if let Err(RuntimeError::EngineUnavailable(m)) = &first {
        eprintln!("SKIP: no render engine: {m}");
        return engine.shutdown();
    }
    let both = state(&tex, |p| {
        p.get_mut("man").unwrap().material_overrides.insert("Cesium_Man-effect".into(), tex.clone());
    });
    let pbr = shot(&engine, &both, RenderPassMode::PbrLit, dir.path(), "both.png");
    let mask = engine.observe(both, W, H);
    engine.shutdown();
    first.expect("slot capture");
    pbr.expect("pbr capture");
    let px = obs(&mask.expect("the mask pass needs the sprite's alpha"), "fx").expect("the sprite is observed").silhouette_px;
    assert!(px > 0, "the sprite has a silhouette");
}
