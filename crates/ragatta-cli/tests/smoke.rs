//! End-to-end: example manifest -> move Photo-Mode camera -> deterministic PNGs (llvmpipe).

use std::path::Path;
use std::process::Command;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Runs a capture; `None` when no Vulkan adapter is available (test is skipped).
fn photo(out: &Path, extra: &[&str]) -> Option<serde_json::Value> {
    let o = Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
        .current_dir(ROOT)
        .args(["photo", "--scene", "docs/schemas/scene-manifest.example.json", "--software", "--width", "320", "--height", "180"])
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
fn cli_rejects_unimplemented_pass_and_bad_camera() {
    let d = tempfile::tempdir().unwrap();
    for (args, needle) in [
        (&["--pass", "cel"][..], "not implemented"),
        (&["--focal", "0"][..], "invalid camera"),
    ] {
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

#[test]
fn cuts_renders_every_cut_anchor_in_one_run() {
    let d = tempfile::tempdir().unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_ragatta-cli"))
        .current_dir(ROOT)
        .args(["cuts", "--scene", "docs/schemas/scene-manifest.example.json", "--software", "--pass", "pbr", "--width", "320", "--height", "180", "--out-dir"])
        .arg(d.path())
        .output()
        .unwrap();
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
    let single = photo(&d.path().join("s.png"), &["--cut", "CUT-02", "--anchor", "end", "--pass", "pbr"]).unwrap();
    assert_eq!(r[3]["sha256"], single["sha256"], "warm cuts capture must equal a cold single photo");
}
