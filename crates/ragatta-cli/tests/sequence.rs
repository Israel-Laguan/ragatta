//! `ragatta-cli sequence`: frames interpolated between a cut's anchors, on the committed fixture models (no gitignored input/).

use std::path::Path;
use std::process::{Command, Output};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// assets/test/scene.json with CUT-01 moving: 5 frames, the camera slides 2 m sideways and the observer figure walks.
fn moving_scene(dir: &Path) -> String {
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(Path::new(ROOT).join("assets/test/scene.json")).unwrap()).unwrap();
    m["cuts"][0]["durationFrames"] = 5.into();
    m["cuts"][0]["end"]["camera"]["pos"] = serde_json::json!([2.0, 1.0, 4.0]);
    m["cuts"][0]["end"]["placements"] = serde_json::json!({ "pl_man": { "transform": { "pos": [0.2, 0, 0], "rot": [0, 0, 0], "scale": [1, 1, 1] } } });
    let p = dir.join("moving.json");
    std::fs::write(&p, m.to_string()).unwrap();
    p.display().to_string()
}

fn cli(scene: &str, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
        .current_dir(ROOT)
        .arg("sequence")
        .args(["--library", "assets/test/test-library.json", "--scene", scene, "--software", "--width", "160", "--height", "90"])
        .args(extra)
        .output()
        .unwrap()
}

fn hashes(o: &Output) -> Option<Vec<String>> {
    if String::from_utf8_lossy(&o.stderr).contains("render engine unavailable") {
        eprintln!("SKIP: no Vulkan adapter");
        return None;
    }
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    Some(v.as_array().unwrap().iter().map(|r| r["sha256"].as_str().unwrap().to_string()).collect())
}

#[test]
fn sequence_renders_interpolated_frames_deterministically_and_matches_the_anchor_photos() {
    let d = tempfile::tempdir().unwrap();
    let scene = moving_scene(d.path());
    let (a, b) = (d.path().join("a"), d.path().join("b"));
    let Some(first) = hashes(&cli(&scene, &["--cut", "CUT-01", "--pass", "pbr", "--out-dir", a.to_str().unwrap()])) else { return };
    assert_eq!(first.len(), 5, "one PNG per frame");
    for f in 0..5 {
        assert!(a.join(format!("CUT-01-{f:05}-pbr.png")).exists(), "frame {f}");
    }
    assert!(first[0] != first[2] && first[2] != first[4] && first[0] != first[4], "the camera and the figure move, so frames differ: {first:?}");
    // Cold run: same bytes.
    let second = hashes(&cli(&scene, &["--cut", "CUT-01", "--pass", "pbr", "--out-dir", b.to_str().unwrap()])).unwrap();
    assert_eq!(first, second, "cold sequence runs must be byte-identical");
    // The first and last frames are exactly the start and end anchors.
    for (frame, anchor) in [(0, "start"), (4, "end")] {
        let o = Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
            .current_dir(ROOT)
            .args([
                "photo",
                "--library",
                "assets/test/test-library.json",
                "--software",
                "--width",
                "160",
                "--height",
                "90",
                "--pass",
                "pbr",
                "--cut",
                "CUT-01",
                "--anchor",
                anchor,
                "--scene",
            ])
            .arg(&scene)
            .arg("--out")
            .arg(d.path().join(format!("{anchor}.png")))
            .output()
            .unwrap();
        let photo: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        assert_eq!(photo["sha256"], first[frame], "frame {frame} must equal the {anchor} anchor photo");
    }
}

#[test]
fn sequence_renders_a_frame_range_in_several_passes() {
    let d = tempfile::tempdir().unwrap();
    let scene = moving_scene(d.path());
    let out = d.path().join("r");
    let Some(h) =
        hashes(&cli(&scene, &["--cut", "CUT-01", "--pass", "depth", "--pass", "mask", "--from", "1", "--to", "2", "--out-dir", out.to_str().unwrap()]))
    else {
        return;
    };
    assert_eq!(h.len(), 4, "2 frames x 2 passes");
    for name in ["CUT-01-00001-depth.png", "CUT-01-00001-mask.png", "CUT-01-00002-depth.png", "CUT-01-00002-mask.png"] {
        assert!(out.join(name).exists(), "{name}");
    }
    assert!(!out.join("CUT-01-00000-depth.png").exists() && !out.join("CUT-01-00003-depth.png").exists(), "only the requested range");
}

#[test]
fn sequence_rejects_bad_requests_before_rendering() {
    let d = tempfile::tempdir().unwrap();
    let scene = moving_scene(d.path());
    let out = d.path().join("none");
    for (extra, needle) in [
        (vec!["--cut", "NOPE"], "unknown cut"),
        (vec!["--cut", "CUT-01", "--from", "3", "--to", "9"], "frame range"),
        (vec!["--cut", "CUT-01", "--from", "4", "--to", "2"], "frame range"),
        (vec!["--cut", "../escape"], "single file name component"),
        (vec!["--cut", "CUT-01", "--pass", "bogus"], "--pass"),
    ] {
        let mut args = extra.clone();
        args.extend(["--out-dir", out.to_str().unwrap()]);
        let o = cli(&scene, &args);
        assert!(!o.status.success(), "{extra:?}");
        assert!(String::from_utf8_lossy(&o.stderr).contains(needle), "{extra:?}: {}", String::from_utf8_lossy(&o.stderr));
    }
    assert!(!out.exists() || std::fs::read_dir(&out).unwrap().next().is_none(), "nothing may be written for a rejected request");
}

/// F-007: a placement showing a baked clip walks through the sequence even with a static camera, and wraps modulo the clip duration.
#[test]
fn sequence_plays_a_baked_clip_over_the_frames() {
    let d = tempfile::tempdir().unwrap();
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(Path::new(ROOT).join("assets/test/scene.json")).unwrap()).unwrap();
    m["cuts"][0]["durationFrames"] = 9.into(); // 0..=8 at 4 fps = 0.0..=2.0 s, wrapping the 2 s clip back to frame 0
    m["fps"] = 4.into(); // 0.25 s per frame: big enough steps to change pixels at 160x90
    m["placements"]["pl_man"]["poseOrAnim"] = "clip0".into();
    let scene = d.path().join("walk.json");
    std::fs::write(&scene, m.to_string()).unwrap();
    let out = d.path().join("w");
    let Some(h) = hashes(&cli(scene.to_str().unwrap(), &["--cut", "CUT-01", "--pass", "pbr", "--out-dir", out.to_str().unwrap()])) else { return };
    assert_eq!(h.len(), 9);
    let distinct: std::collections::HashSet<_> = h[..4].iter().collect();
    assert_eq!(distinct.len(), 4, "the clip advances every frame, so the first 4 frames differ: {h:?}");
    assert_eq!(h[0], h[8], "frame 8 (2.0 s) wraps modulo the 2 s clip back to frame 0: {h:?}");
}

/// F-029: equal anchor samples hold the clip at that absolute time instead of advancing it by frame / fps.
#[test]
fn sequence_holds_a_clip_at_equal_anchor_samples() {
    let d = tempfile::tempdir().unwrap();
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(Path::new(ROOT).join("assets/test/scene.json")).unwrap()).unwrap();
    m["cuts"][0]["durationFrames"] = 3.into();
    m["fps"] = 4.into();
    m["placements"]["pl_man"]["poseOrAnim"] = "clip0".into();
    let write = |name: &str, m: &serde_json::Value| {
        let p = d.path().join(name);
        std::fs::write(&p, m.to_string()).unwrap();
        p.display().to_string()
    };
    let playing = write("playing.json", &m);
    for anchor in ["start", "end"] {
        m["cuts"][0][anchor]["placements"]["pl_man"] = serde_json::json!({ "animTimeSec": 0.5 });
    }
    let held = write("held.json", &m);
    let Some(play) = hashes(&cli(&playing, &["--cut", "CUT-01", "--pass", "pbr", "--out-dir", d.path().join("p").to_str().unwrap()])) else { return };
    let hold = hashes(&cli(&held, &["--cut", "CUT-01", "--pass", "pbr", "--out-dir", d.path().join("h").to_str().unwrap()])).unwrap();
    assert!(hold.iter().all(|h| *h == play[2]), "every held frame shows 0.5 s, which the playing run reaches at frame 2: {hold:?} vs {play:?}");
}
