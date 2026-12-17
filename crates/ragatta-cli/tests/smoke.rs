//! End-to-end: example manifest -> move Photo-Mode camera -> deterministic PNGs (llvmpipe).

use std::path::Path;
use std::process::Command;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

const CLASSROOM: &str = "input/sketchfab/LowPoly-Stylized-Classroom-35762c5a/scene.gltf";

const MIXAMO_B: &str = "input/sketchfab/Rigged-T-Pose-Human-Male-w-50-Face-Blendshapes-cc7e4596/scene.gltf";

/// The CC-BY models are not committed (see .gitignore); a render test skips only when a model it actually renders is missing.
fn skip_unless(models: &[&str]) -> bool {
    let missing = models.iter().find(|p| !Path::new(ROOT).join(p).exists());
    if let Some(p) = missing {
        eprintln!("SKIP: {p} is not present");
    }
    missing.is_some()
}

/// Tests that render the example manifest need both its characters and its classroom.
fn skip_without_assets() -> bool {
    skip_unless(&["input/source/HumanModels.glb", CLASSROOM])
}

/// Runs a capture; `None` when no Vulkan adapter is available (test is skipped).
fn photo(out: &Path, extra: &[&str]) -> Option<serde_json::Value> {
    photo_scene("docs/schemas/scene-manifest.example.json", out, extra)
}

fn photo_scene(scene: &str, out: &Path, extra: &[&str]) -> Option<serde_json::Value> {
    let o = Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
        .current_dir(ROOT)
        .args(["photo", "--scene", scene, "--software", "--width", "320", "--height", "180"])
        .args(extra)
        .arg("--out")
        .arg(out)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr);
    if stderr.contains("render engine unavailable") {
        eprintln!("SKIP: no Vulkan adapter: {stderr}");
        return None;
    }
    assert!(o.status.success(), "ragatta-cli failed: {stderr}");
    Some(serde_json::from_slice(&o.stdout).unwrap())
}

#[test]
fn cli_captures_deterministic_photos() {
    if skip_without_assets() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let cam = ["--cut", "CUT-02", "--pos=-2.0,1.3,2.5", "--focal", "85", "--pass", "pbr"];
    let Some(a) = photo(&d.path().join("a.png"), &cam) else { return };
    let b = photo(&d.path().join("b.png"), &cam).unwrap();
    assert_eq!(a["sha256"], b["sha256"], "same camera must give byte-identical PNGs");
    assert_eq!(std::fs::read(d.path().join("a.png")).unwrap(), std::fs::read(d.path().join("b.png")).unwrap());
    assert_eq!((a["width"].as_u64(), a["height"].as_u64()), (Some(320), Some(180)));

    let moved = photo(&d.path().join("c.png"), &["--cut", "CUT-02", "--pos=-1.0,1.6,2.5", "--focal", "85", "--pass", "pbr"]).unwrap();
    assert_ne!(a["sha256"], moved["sha256"], "moving the camera must change the photo");

    let mask = photo(&d.path().join("m.png"), &["--pass", "mask"]).unwrap();
    assert_eq!(mask["pass"], "SemanticMask");
    assert!(std::fs::read(d.path().join("m.png")).unwrap().starts_with(b"\x89PNG"));
}

#[test]
fn cli_rejects_bad_camera_and_unknown_pass() {
    if skip_without_assets() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    for (args, needle) in [(&["--pass", "bogus"][..], "bogus"), (&["--focal", "0"][..], "invalid camera")] {
        let o = Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
            .current_dir(ROOT)
            .args(["photo", "--scene", "docs/schemas/scene-manifest.example.json", "--software"])
            .args(args)
            .arg("--out")
            .arg(d.path().join("x.png"))
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr);
        if stderr.contains("render engine unavailable") {
            return;
        }
        assert!(!o.status.success());
        assert!(stderr.contains(needle), "{stderr}");
    }
}

#[test]
fn batch_matches_single_photos() {
    if skip_without_assets() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let scene = "--scene docs/schemas/scene-manifest.example.json --width 320 --height 180 --cut CUT-02";
    let (a, b) = (d.path().join("a.png"), d.path().join("b.png"));
    let jobs = d.path().join("jobs.txt");
    std::fs::write(&jobs, format!("# two photos\n{scene} --pass pbr --out {}\n{scene} --pass mask --out {}\n", a.display(), b.display())).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_ragatta-cli")).current_dir(ROOT).args(["batch", "--software"]).arg(&jobs).output().unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr);
    if stderr.contains("render engine unavailable") {
        return eprintln!("SKIP: no Vulkan adapter: {stderr}");
    }
    assert!(o.status.success(), "batch failed: {stderr}");
    let r: Vec<serde_json::Value> = serde_json::from_slice(&o.stdout).unwrap();
    let single = photo(&d.path().join("s.png"), &["--cut", "CUT-02", "--pass", "pbr"]).unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(r[0]["sha256"], single["sha256"], "warm batch capture must equal a cold single photo");
    assert_ne!(r[0]["sha256"], r[1]["sha256"]);
}

/// Example manifest with CUT-02's end camera moved, so start and end differ (and `id` replaceable).
fn manifest_with_distinct_end(dir: &Path, cut2_id: &str) -> String {
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(format!("{ROOT}/docs/schemas/scene-manifest.example.json")).unwrap()).unwrap();
    m["cuts"][1]["id"] = cut2_id.into();
    m["cuts"][1]["end"]["camera"]["pos"] = serde_json::json!([-1.0, 1.6, 2.5]);
    let p = dir.join("scene.json");
    std::fs::write(&p, m.to_string()).unwrap();
    p.display().to_string()
}

fn cuts(scene: &str, out_dir: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
        .current_dir(ROOT)
        .args(["cuts", "--scene", scene, "--software", "--pass", "pbr", "--width", "320", "--height", "180", "--sheet", "--out-dir"])
        .arg(out_dir)
        .output()
        .unwrap()
}

#[test]
fn cuts_renders_every_cut_anchor_in_one_run() {
    if skip_without_assets() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let scene = manifest_with_distinct_end(d.path(), "CUT-02");
    let o = cuts(&scene, d.path());
    let stderr = String::from_utf8_lossy(&o.stderr);
    if stderr.contains("render engine unavailable") {
        return eprintln!("SKIP: no Vulkan adapter: {stderr}");
    }
    assert!(o.status.success(), "cuts failed: {stderr}");
    let r: Vec<serde_json::Value> = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(r.len(), 4, "2 cuts x start/end");
    for f in ["CUT-01-start-pbr.png", "CUT-01-end-pbr.png", "CUT-02-start-pbr.png", "CUT-02-end-pbr.png"] {
        assert!(d.path().join(f).exists(), "{f}");
    }
    let sheet = image::open(d.path().join("contact-sheet.png")).unwrap();
    assert_eq!((sheet.width(), sheet.height()), (2 * 480 + 24, 2 * 270 + 3 * 8), "2 cuts x 2 anchors of 480x270 thumbnails");
    let html = std::fs::read_to_string(d.path().join("contact-sheet.html")).unwrap();
    assert!(html.contains("CUT-02-end-pbr.png"));
    // r order: CUT-01 start, CUT-01 end, CUT-02 start, CUT-02 end.
    for (i, anchor) in [(2, "start"), (3, "end")] {
        let cold = photo_scene(&scene, &d.path().join("s.png"), &["--cut", "CUT-02", "--anchor", anchor, "--pass", "pbr"]).unwrap();
        assert_eq!(r[i]["sha256"], cold["sha256"], "warm CUT-02 {anchor} must equal a cold single photo");
    }
    assert_ne!(r[2]["sha256"], r[3]["sha256"], "start and end anchors must differ, or the test cannot detect a wrong anchor");
}

#[test]
fn cuts_rejects_cut_id_that_escapes_out_dir() {
    if skip_without_assets() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let scene = manifest_with_distinct_end(d.path(), "../escaped");
    let out = d.path().join("out");
    let o = cuts(&scene, &out);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("single file name component"));
    assert!(!d.path().join("escaped-start-pbr.png").exists());
}

fn cuts_without_pass(scene: &str, out_dir: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
        .current_dir(ROOT)
        .args(["cuts", "--scene", scene, "--software", "--width", "320", "--height", "180", "--out-dir"])
        .arg(out_dir)
        .output()
        .unwrap()
}

/// Same scene with `renderPass` set to pbr (faster than the example's cel pass, which renders three times).
fn pbr_scene(dir: &Path, cut2_id: &str) -> String {
    let path = manifest_with_distinct_end(dir, cut2_id);
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    m["renderPass"] = "pbr".into();
    std::fs::write(&path, m.to_string()).unwrap();
    path
}

#[test]
fn cuts_names_files_after_the_scene_pass_and_accepts_hyphen_ids() {
    if skip_without_assets() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let scene = pbr_scene(d.path(), "-x");
    let out = d.path().join("out");
    let o = cuts_without_pass(&scene, &out);
    let stderr = String::from_utf8_lossy(&o.stderr);
    if stderr.contains("render engine unavailable") {
        return eprintln!("SKIP: no Vulkan adapter: {stderr}");
    }
    assert!(o.status.success(), "cuts failed: {stderr}");
    for f in ["CUT-01-start-pbr.png", "CUT-01-end-pbr.png", "-x-start-pbr.png", "-x-end-pbr.png"] {
        assert!(out.join(f).exists(), "{f}");
    }
}

#[test]
fn cuts_rejects_duplicate_cut_ids_before_rendering() {
    let d = tempfile::tempdir().unwrap();
    let scene = manifest_with_distinct_end(d.path(), "CUT-01");
    let out = d.path().join("out");
    let o = cuts(&scene, &out);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("more than one cut"));
    assert!(std::fs::read_dir(&out).unwrap().next().is_none(), "no output may be written");
}

/// Example manifest with `Skin` set to `value` on both characters (absolute or relative texture path, or `#hex`).
fn manifest_with_skin(dir: &Path, name: &str, value: &str) -> String {
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(format!("{ROOT}/docs/schemas/scene-manifest.example.json")).unwrap()).unwrap();
    for pl in ["pl_observer", "pl_subject"] {
        m["placements"][pl]["materialOverrides"] = serde_json::json!({ "Skin": value });
    }
    let p = dir.join(name);
    std::fs::write(&p, m.to_string()).unwrap();
    p.display().to_string()
}

#[test]
fn texture_material_override_changes_the_render_deterministically() {
    if skip_without_assets() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let tex = d.path().join("skin.png");
    image::RgbImage::from_fn(8, 8, |x, y| if (x + y) % 2 == 0 { image::Rgb([20, 200, 40]) } else { image::Rgb([240, 240, 20]) }).save(&tex).unwrap();
    let hex = manifest_with_skin(d.path(), "hex.json", "#D9B8A0");
    let textured = manifest_with_skin(d.path(), "tex.json", &tex.display().to_string());
    let args = ["--cut", "CUT-02", "--pass", "pbr"];
    let Some(base) = photo_scene(&hex, &d.path().join("h.png"), &args) else { return };
    let a = photo_scene(&textured, &d.path().join("a.png"), &args).unwrap();
    let b = photo_scene(&textured, &d.path().join("b.png"), &args).unwrap();
    assert_eq!(a["sha256"], b["sha256"], "textured render must be byte-identical across cold runs");
    assert_ne!(a["sha256"], base["sha256"], "a texture override must change the render");

    // `#` in a file name is literal, not asset-label syntax (a trailing `#` used to panic the render thread).
    let hash_tex = d.path().join("skin#v2.png");
    std::fs::copy(&tex, &hash_tex).unwrap();
    let hashed = manifest_with_skin(d.path(), "hash.json", &hash_tex.display().to_string());
    let h = photo_scene(&hashed, &d.path().join("hash.png"), &args).unwrap();
    assert_eq!(h["sha256"], a["sha256"], "skin#v2.png must load like skin.png");

    // Relative paths resolve against the CLI's working directory (ROOT).
    let rel_tex = manifest_with_skin(d.path(), "rel.json", &pathdiff(&tex));
    let c = photo_scene(&rel_tex, &d.path().join("c.png"), &args).unwrap();
    assert_eq!(c["sha256"], a["sha256"], "relative and absolute texture paths must render the same");
}

/// `tex` relative to ROOT, e.g. `../../../tmp/x/skin.png`.
fn pathdiff(tex: &Path) -> String {
    let up = Path::new(ROOT).canonicalize().unwrap().components().count() - 1;
    format!("{}{}", "../".repeat(up), tex.strip_prefix("/").unwrap().display())
}

#[test]
fn missing_texture_and_bad_colour_overrides_are_errors() {
    if skip_without_assets() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    for (value, needle) in [("/no/such/texture.png", "texture.png"), ("#nothex", "invalid colour")] {
        let scene = manifest_with_skin(d.path(), "bad.json", value);
        let o = Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
            .current_dir(ROOT)
            .args(["photo", "--scene", &scene, "--software", "--width", "320", "--height", "180", "--cut", "CUT-02", "--pass", "pbr", "--out"])
            .arg(d.path().join("bad.png"))
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr);
        if stderr.contains("render engine unavailable") {
            return eprintln!("SKIP: no Vulkan adapter");
        }
        assert!(!o.status.success() && stderr.contains(needle), "{value}: {stderr}");
    }
}

/// T-010: the Sketchfab classroom (unitScale 0.15) replaces the builtin proxy and renders deterministically.
#[test]
fn sketchfab_classroom_renders_instead_of_the_proxy() {
    if skip_unless(&[CLASSROOM]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(Path::new(ROOT).join("docs/schemas/scene-manifest.example.json")).unwrap()).unwrap();
    m["renderPass"] = "pbr".into();
    m["cuts"] = serde_json::json!([]);
    m["placements"] = serde_json::json!({ "pl_room": m["placements"]["pl_room"].clone() });
    let mut scene = |asset: &str, name: &str| {
        m["placements"]["pl_room"]["assetId"] = asset.into();
        let p = d.path().join(name);
        std::fs::write(&p, m.to_string()).unwrap();
        p.to_str().unwrap().to_string()
    };
    let (sk, proxy) = (scene("ENV-CLASSROOM-SKETCHFAB", "sk.json"), scene("ENV-CLASSROOM-LOWPOLY", "proxy.json"));
    let cam = ["--pos=0,1.6,3.0", "--target=0,1.2,-4.0", "--pass", "pbr"];
    let Some(a) = photo_scene(&sk, &d.path().join("a.png"), &cam) else { return };
    let b = photo_scene(&sk, &d.path().join("b.png"), &cam).unwrap();
    assert_eq!(a["sha256"], b["sha256"], "cold renders of the classroom must match");
    let p = photo_scene(&proxy, &d.path().join("p.png"), &cam).unwrap();
    assert_ne!(a["sha256"], p["sha256"], "the classroom must not render as the proxy");
    // At unitScale 1.0 the camera sits inside furniture; at 0.15 the floor is visible, so the frame is not one flat colour.
    let img = image::open(d.path().join("a.png")).unwrap().to_rgb8();
    let first = *img.get_pixel(0, 0);
    assert!(img.pixels().filter(|px| **px != first).count() > img.pixels().count() / 2, "frame looks empty");
}

/// T-021: the bone map lets the canonical seated pose drive a Mixamo rig (CHAR-SKETCHFAB-B); posing changes the render.
#[test]
fn mapped_pose_changes_the_mixamo_rig_render() {
    if skip_unless(&[MIXAMO_B]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(Path::new(ROOT).join("docs/schemas/scene-manifest.example.json")).unwrap()).unwrap();
    m["cuts"] = serde_json::json!([]);
    let mut scene = |pose: Option<&str>, name: &str| {
        m["placements"] = serde_json::json!({ "c": { "id": "c", "assetId": "CHAR-SKETCHFAB-B", "transform": { "pos": [0, 0, 0], "rot": [0, 0, 0], "scale": [1, 1, 1] }, "poseOrAnim": pose } });
        let p = d.path().join(name);
        std::fs::write(&p, m.to_string()).unwrap();
        p.to_str().unwrap().to_string()
    };
    let (posed, rest) = (scene(Some("seated_sketching"), "p.json"), scene(None, "r.json"));
    let cam = ["--pos=4,0.9,3", "--target=0,0.6,0", "--pass", "pbr"];
    let Some(a) = photo_scene(&posed, &d.path().join("a.png"), &cam) else { return };
    let b2 = photo_scene(&posed, &d.path().join("b.png"), &cam).unwrap();
    assert_eq!(a["sha256"], b2["sha256"], "posed renders must be deterministic");
    let r = photo_scene(&rest, &d.path().join("r.png"), &cam).unwrap();
    assert_ne!(a["sha256"], r["sha256"], "the mapped pose must change the render");
}

// ---- Fixture tests: run on the committed assets/test models, so CI exercises the renderer (no gitignored input/ needed). ----

const FIXTURE: [&str; 4] = ["--library", "assets/test/test-library.json", "--scene", "assets/test/scene.json"];

/// Photo of the fixture scene; `None` when no Vulkan adapter is available.
fn fixture_photo(out: &Path, extra: &[&str]) -> Option<serde_json::Value> {
    let o = Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
        .current_dir(ROOT)
        .arg("photo")
        .args(FIXTURE)
        .args(["--software", "--width", "320", "--height", "180"])
        .args(extra)
        .arg("--out")
        .arg(out)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr);
    if stderr.contains("render engine unavailable") {
        eprintln!("SKIP: no Vulkan adapter: {stderr}");
        return None;
    }
    assert!(o.status.success(), "ragatta-cli failed: {stderr}");
    Some(serde_json::from_slice(&o.stdout).unwrap())
}

/// F-002: the depth pass is a deterministic 16-bit grey PNG, near white and far (background) black.
#[test]
fn fixture_depth_pass_is_deterministic_16_bit_grey() {
    let d = tempfile::tempdir().unwrap();
    let Some(a) = fixture_photo(&d.path().join("a.png"), &["--pass", "depth"]) else { return };
    let b = fixture_photo(&d.path().join("b.png"), &["--pass", "depth"]).unwrap();
    assert_eq!((a["pass"].as_str(), &a["sha256"]), (Some("Depth"), &b["sha256"]), "cold depth renders must match");
    let img = image::open(d.path().join("a.png")).unwrap();
    assert!(matches!(img, image::DynamicImage::ImageLuma16(_)), "depth must be 16-bit grey, got {:?}", img.color());
    let g = img.to_luma16();
    let nearest = g.pixels().map(|p| p[0]).max().unwrap();
    assert_eq!(g.get_pixel(0, 0)[0], 0, "background is the far plane");
    assert!(nearest > 30_000, "a figure ~4 m away must be well above the far plane, got {nearest}");
}

/// F-001: the cel pass is deterministic, differs from pbr, and draws dark outline pixels.
#[test]
fn fixture_cel_pass_is_deterministic_and_outlined() {
    let d = tempfile::tempdir().unwrap();
    let Some(a) = fixture_photo(&d.path().join("a.png"), &["--pass", "cel"]) else { return };
    let b = fixture_photo(&d.path().join("b.png"), &["--pass", "cel"]).unwrap();
    assert_eq!((a["pass"].as_str(), &a["sha256"]), (Some("CelOutline"), &b["sha256"]), "cold cel renders must match");
    let pbr = fixture_photo(&d.path().join("p.png"), &["--pass", "pbr"]).unwrap();
    assert_ne!(a["sha256"], pbr["sha256"]);
    let img = image::open(d.path().join("a.png")).unwrap().to_rgb8();
    assert!(img.pixels().any(|p| p.0 == [20, 20, 24]), "no outline pixels");
}

/// T-021 on the fixtures: the bone-mapped seated pose changes the render, deterministically.
#[test]
fn fixture_mapped_pose_changes_the_render() {
    let d = tempfile::tempdir().unwrap();
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(Path::new(ROOT).join("assets/test/scene.json")).unwrap()).unwrap();
    m["placements"]["pl_fig"].as_object_mut().unwrap().remove("poseOrAnim");
    let rest = d.path().join("rest.json");
    std::fs::write(&rest, m.to_string()).unwrap();
    let Some(posed) = fixture_photo(&d.path().join("a.png"), &["--pass", "pbr"]) else { return };
    let again = fixture_photo(&d.path().join("b.png"), &["--pass", "pbr"]).unwrap();
    assert_eq!(posed["sha256"], again["sha256"], "posed renders must be deterministic");
    let o = Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
        .current_dir(ROOT)
        .args(["photo", "--library", "assets/test/test-library.json", "--software", "--width", "320", "--height", "180", "--pass", "pbr", "--scene"])
        .arg(&rest)
        .arg("--out")
        .arg(d.path().join("r.png"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let r: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_ne!(posed["sha256"], r["sha256"], "the seated pose must change the render");
}

/// B-005: a literal `#` in a model path is part of the file name, not an asset label.
#[test]
fn fixture_model_path_with_a_hash_is_not_parsed_as_a_label() {
    let d = tempfile::tempdir().unwrap();
    let model = d.path().join("model#1.glb");
    std::fs::copy(Path::new(ROOT).join("assets/test/RiggedFigure.glb"), &model).unwrap();
    let lib = serde_json::json!([{ "id": "CHAR-HASH", "kind": "Character", "name": "hash", "sourceUri": model }]);
    std::fs::write(d.path().join("library.json"), lib.to_string()).unwrap();
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(Path::new(ROOT).join("assets/test/scene.json")).unwrap()).unwrap();
    m["placements"] =
        serde_json::json!({ "c": { "id": "c", "assetId": "CHAR-HASH", "transform": { "pos": [0, 0, 0], "rot": [0, 0, 0], "scale": [1, 1, 1] } } });
    std::fs::write(d.path().join("scene.json"), m.to_string()).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
        .current_dir(ROOT)
        .args(["photo", "--software", "--width", "160", "--height", "90", "--pass", "pbr", "--library"])
        .arg(d.path().join("library.json"))
        .arg("--scene")
        .arg(d.path().join("scene.json"))
        .arg("--out")
        .arg(d.path().join("o.png"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr);
    if stderr.contains("render engine unavailable") {
        return;
    }
    assert!(o.status.success(), "model path with `#` failed: {stderr}");
}

/// F-002 accuracy: the encoded value is exactly `1 - distance / 30 m` (no fog-start offset). The builtin room's back wall
/// front face is 4.45 m from a camera at z=0 looking straight at it, so the centre pixel is known without any external asset.
#[test]
fn depth_value_matches_the_documented_encoding() {
    let d = tempfile::tempdir().unwrap();
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(Path::new(ROOT).join("assets/test/scene.json")).unwrap()).unwrap();
    m["placements"] = serde_json::json!({ "room": { "id": "room", "assetId": "ENV-CLASSROOM-LOWPOLY", "transform": { "pos": [0, 0, 0], "rot": [0, 0, 0], "scale": [1, 1, 1] } } });
    let scene = d.path().join("room.json");
    std::fs::write(&scene, m.to_string()).unwrap();
    let out = d.path().join("d.png");
    let o = Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
        .current_dir(ROOT)
        .args(["photo", "--software", "--width", "160", "--height", "90", "--pass", "depth", "--pos=0,2,0", "--target=0,2,-4.5", "--scene"])
        .arg(&scene)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr);
    if stderr.contains("render engine unavailable") {
        return;
    }
    assert!(o.status.success(), "{stderr}");
    let v = image::open(&out).unwrap().to_luma16().get_pixel(80, 45)[0];
    let expected = ((1.0 - 4.45 / 30.0) * 65535.0_f64).round() as i32;
    assert!(
        (i32::from(v) - expected).abs() <= 45,
        "centre pixel {v}, expected {expected} (1 - 4.45/30); a fog start of 0.05 would give {}",
        ((30.0 - 4.45) / 29.95 * 65535.0_f64).round()
    );
}

/// T-050: `--library` repeats; the same id in two libraries fails before anything renders.
#[test]
fn repeated_library_flags_combine_and_a_duplicate_id_fails() {
    let run = |libs: &[&str]| {
        let args: Vec<&str> = libs.iter().flat_map(|l| ["--library", l]).collect();
        Command::new(env!("CARGO_BIN_EXE_ragatta-cli")).current_dir(ROOT).arg("notice").args(args).output().unwrap()
    };
    assert!(run(&["assets/library.json", "assets/test/test-library.json"]).status.success());
    let twice = run(&["assets/test/test-library.json", "assets/test/test-library.json"]);
    assert!(!twice.status.success());
    assert!(String::from_utf8_lossy(&twice.stderr).contains("is defined in both"), "{}", String::from_utf8_lossy(&twice.stderr));
}
