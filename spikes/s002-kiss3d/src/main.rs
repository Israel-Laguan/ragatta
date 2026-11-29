//! S-002 spike: render one Ragatta photo with kiss3d 0.47 (headless). Throwaway.
//! Usage: s002-kiss3d --scene S.json [--library L.json] [--cut CUT-02] [--anchor start|end]
//!                    [--pass pbr|mask|cel] [--width W --height H] [--no-shadows] --out out.png

mod camera;
mod gpu;
mod post;
mod scene;

use image::{ImageBuffer, ImageFormat, Rgb};
use kiss3d::post_processing::Tonemap;
use kiss3d::prelude::*;
use ragatta_core::{load_library_file, load_scene_file, AppState, CutAnchorMode, Diff, History};
use sha2::{Digest, Sha256};
use std::{io::Cursor, path::PathBuf};

/// Calibrated by eye against the Bevy CUT-02 render (kiss3d's light units differ from Bevy's lux).
const AMBIENT: f32 = 0.22;
const KEY_GAIN: f32 = 3.5;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let lib = PathBuf::from(arg(&args, "--library").unwrap_or("assets/library.json".into()));
    let scene_path = PathBuf::from(arg(&args, "--scene").ok_or("--scene required")?);
    let out = PathBuf::from(arg(&args, "--out").ok_or("--out required")?);
    let pass = arg(&args, "--pass").unwrap_or("pbr".into());

    // Same state construction as the CLI: every mutation through History/reconcile.
    let mut state = AppState::default();
    let mut history = History::default();
    let mut apply = |s: &mut AppState, d: Diff| -> Result<(), String> {
        *s = history.apply(s, d).map_err(|e| e.to_string())?.0;
        Ok(())
    };
    for asset in load_library_file(&lib).map_err(|e| e.to_string())? {
        apply(&mut state, Diff::ImportAsset { asset })?;
    }
    let doc = load_scene_file(&scene_path).map_err(|e| e.to_string())?;
    let (w, h) = (arg(&args, "--width").map_or(doc.render_width, |v| v.parse().unwrap()), arg(&args, "--height").map_or(doc.render_height, |v| v.parse().unwrap()));
    apply(&mut state, Diff::LoadScene { scene: doc })?;
    if let Some(cut_id) = arg(&args, "--cut") {
        let anchor = if arg(&args, "--anchor").as_deref() == Some("end") { CutAnchorMode::End } else { CutAnchorMode::Start };
        apply(&mut state, Diff::SwitchCut { cut_id, anchor, hard_cut: true })?;
    }

    let aov = pass == "mask-aov";
    let flat = pass == "mask";
    let mask = flat || aov;
    let doc = state.active_scene().ok_or("no active scene")?.clone();
    let mut cam = camera::PhotoCamera::new(&state.active_camera, w, h);

    gpu::init_from_env();
    let mut surface = kiss3d::pollster::block_on(OffscreenSurface::new(w, h));
    let adapter = gpu::adapter_name();
    // The scene needs kiss3d's global mesh/texture managers, which exist only after the surface does.
    let key = arg(&args, "--key").map_or(KEY_GAIN, |v| v.parse().unwrap());
    let mut built = scene::build(&state, &doc, mask, flat, key)?;
    surface.set_shadows_enabled(!args.iter().any(|a| a == "--no-shadows"));
    // kiss3d allocates a 2048^2 x 16-layer depth atlas by default (~270 MB). A directional light needs one layer
    // per cascade (4), a point light 6; fewer layers give the same pixels as long as every light fits.
    let layers: u32 = if mask { 1 } else { doc.lights.values().filter(|l| l.cast_shadow).map(|l| if l.kind == "point" { 6 } else { 4 }).sum::<u32>().clamp(1, 16) };
    surface.set_shadow_atlas_layers(arg(&args, "--shadow-layers").map_or(layers, |v| v.parse().unwrap()));
    if let Some(v) = arg(&args, "--shadow-res") {
        surface.set_shadow_resolution(v.parse().unwrap());
    }
    if args.iter().any(|a| a == "--probe") {
        return Ok(()); // RSS probe: exit right after the surface exists
    }

    let img: ImageBuffer<Rgb<u8>, Vec<u8>> = if flat {
        // Bit-exact flat colours: no tonemap, no bloom, no exposure change, no lights, black clear.
        surface.set_background_color(Color::new(0.0, 0.0, 0.0, 1.0));
        surface.set_ambient(0.0);
        surface.set_tonemap(Tonemap::None);
        surface.set_bloom_enabled(false);
        surface.set_shadows_enabled(false);
        kiss3d::pollster::block_on(surface.render_image_3d(&mut built.scene, &mut cam))
    } else if aov {
        // snap_segmentation: kiss3d's AOV renderer has no skinning, so posed characters come out in bind pose.
        surface.set_background_color(Color::new(0.0, 0.0, 0.0, 1.0));
        let ids = surface.snap_segmentation(&mut built.scene, &mut cam);
        let table: std::collections::HashMap<u32, [u8; 3]> = built.ids.iter().map(|(i, p)| (*i, scene::mask_rgb(p))).collect();
        ImageBuffer::from_fn(w, h, |x, y| Rgb(table.get(&ids[(y * w + x) as usize]).copied().unwrap_or([0, 0, 0])))
    } else {
        surface.set_background_color(scene::lin(0.62, 0.68, 0.74));
        surface.set_ambient(arg(&args, "--ambient").map_or(AMBIENT, |v| v.parse().unwrap()));
        if pass == "cel" {
            post::render_cel(&mut surface, &mut built.scene, &mut cam)
        } else {
            kiss3d::pollster::block_on(surface.render_image_3d(&mut built.scene, &mut cam))
        }
    };

    let mut png = Cursor::new(Vec::new());
    img.write_to(&mut png, ImageFormat::Png).map_err(|e| e.to_string())?;
    let png = png.into_inner();
    if let Some(d) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(&out, &png).map_err(|e| e.to_string())?;
    let sha: String = Sha256::digest(&png).iter().map(|b| format!("{b:02x}")).collect();
    println!("{}", serde_json::json!({"path": out, "sha256": sha, "width": w, "height": h, "pass": pass, "adapter": adapter, "missingJoints": built.missing_joints}));
    Ok(())
}
