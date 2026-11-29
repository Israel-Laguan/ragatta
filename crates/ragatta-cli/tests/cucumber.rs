//! Gherkin (cucumber-rs) end-to-end tests for ragatta-cli; features live in tests/features.
//! Needs a Vulkan adapter (llvmpipe is forced with --software), so they fail loudly without one.

use cucumber::{World, given, then, when};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const EXAMPLE: &str = "docs/schemas/scene-manifest.example.json";

#[derive(Debug, Default, World)]
struct CliWorld {
    dir: Option<tempfile::TempDir>,
    scene: String,
    results: Vec<Value>,
    last: Option<Output>,
}

impl CliWorld {
    fn dir(&mut self) -> PathBuf {
        self.dir.get_or_insert_with(|| tempfile::tempdir().unwrap()).path().to_path_buf()
    }
    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ragatta-cli")).current_dir(ROOT).args(args).arg("--software").output().unwrap()
    }
    /// A cold single photo at 320x180; panics with stderr when it fails.
    fn photo(&mut self, name: &str, extra: &[&str]) -> Value {
        let out = self.dir().join(name);
        let o = self.cli(&[&["photo", "--scene", &self.scene, "--width", "320", "--height", "180"], extra, &["--out", out.to_str().unwrap()]].concat());
        assert!(o.status.success(), "photo failed: {}", String::from_utf8_lossy(&o.stderr));
        serde_json::from_slice(&o.stdout).unwrap()
    }
    fn write_scene(&mut self, cut2_id: &str, distinct_end: bool) {
        let mut m: Value = serde_json::from_slice(&std::fs::read(format!("{ROOT}/{EXAMPLE}")).unwrap()).unwrap();
        m["cuts"][1]["id"] = cut2_id.into();
        if distinct_end {
            m["cuts"][1]["end"]["camera"]["pos"] = json!([-1.0, 1.6, 2.5]);
        }
        let p = self.dir().join("scene.json");
        std::fs::write(&p, m.to_string()).unwrap();
        self.scene = p.display().to_string();
    }
    fn sha(&self, i: usize) -> &Value {
        &self.results[i]["sha256"]
    }
}

#[given("the example scene")]
fn example_scene(w: &mut CliWorld) {
    w.scene = EXAMPLE.into();
}

#[given("the example scene where CUT-02 ends on a different camera than it starts")]
fn distinct_end(w: &mut CliWorld) {
    w.write_scene("CUT-02", true);
}

#[given(expr = "the example scene where CUT-02 is named {string}")]
fn renamed_cut(w: &mut CliWorld, id: String) {
    w.write_scene(&id, false);
}

#[when("I take a pbr photo of CUT-02 at 85mm twice")]
fn photo_twice(w: &mut CliWorld) {
    let cam = ["--cut", "CUT-02", "--pos=-2.0,1.3,2.5", "--focal", "85", "--pass", "pbr"];
    let (a, b) = (w.photo("a.png", &cam), w.photo("b.png", &cam));
    w.results = vec![a, b];
}

#[then("both photos have the same sha256")]
fn same_sha(w: &mut CliWorld) {
    assert_eq!(w.sha(0), w.sha(1));
}

#[then("moving the camera gives a different sha256")]
fn moved_differs(w: &mut CliWorld) {
    let moved = w.photo("c.png", &["--cut", "CUT-02", "--pos=-1.0,1.6,2.5", "--focal", "85", "--pass", "pbr"]);
    assert_ne!(w.sha(0), &moved["sha256"]);
}

#[when("I run cuts for the pbr pass at 320x180")]
fn run_cuts(w: &mut CliWorld) {
    let out = w.dir().join("out");
    let o = w.cli(&["cuts", "--scene", &w.scene, "--pass", "pbr", "--width", "320", "--height", "180", "--out-dir", out.to_str().unwrap()]);
    w.results = serde_json::from_slice(&o.stdout).unwrap_or_default();
    w.last = Some(o);
}

#[then(expr = "{int} images are written: CUT-01 and CUT-02, each start and end")]
fn four_images(w: &mut CliWorld, n: usize) {
    let o = w.last.as_ref().unwrap();
    assert!(o.status.success(), "cuts failed: {}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(w.results.len(), n);
    let out = w.dir().join("out");
    for f in ["CUT-01-start", "CUT-01-end", "CUT-02-start", "CUT-02-end"] {
        assert!(out.join(format!("{f}-pbr.png")).exists(), "{f}");
    }
}

// Result order: CUT-01 start, CUT-01 end, CUT-02 start, CUT-02 end.
#[then("the CUT-02 start and end images differ")]
fn anchors_differ(w: &mut CliWorld) {
    assert_ne!(w.sha(2), w.sha(3), "identical anchors would hide a wrong-anchor bug");
}

#[then("each CUT-02 image equals a cold single photo of the same anchor")]
fn equals_cold(w: &mut CliWorld) {
    for (i, anchor) in [(2, "start"), (3, "end")] {
        let cold = w.photo("cold.png", &["--cut", "CUT-02", "--anchor", anchor, "--pass", "pbr"]);
        assert_eq!(w.sha(i), &cold["sha256"], "CUT-02 {anchor}");
    }
}

#[when("I run a batch of a pbr photo and a mask photo of CUT-02")]
fn run_batch(w: &mut CliWorld) {
    let d = w.dir();
    let job =
        |pass: &str| format!("--scene {} --width 320 --height 180 --cut CUT-02 --pass {pass} --out {}\n", w.scene, d.join(format!("{pass}.png")).display());
    let jobs = d.join("jobs.txt");
    std::fs::write(&jobs, job("pbr") + &job("mask")).unwrap();
    let o = w.cli(&["batch", jobs.to_str().unwrap()]);
    assert!(o.status.success(), "batch failed: {}", String::from_utf8_lossy(&o.stderr));
    w.results = serde_json::from_slice(&o.stdout).unwrap();
}

#[then(expr = "the batch prints {int} results")]
fn batch_count(w: &mut CliWorld, n: usize) {
    assert_eq!(w.results.len(), n);
}

#[then("the pbr result equals a cold single photo")]
fn batch_equals_cold(w: &mut CliWorld) {
    let cold = w.photo("cold.png", &["--cut", "CUT-02", "--pass", "pbr"]);
    assert_eq!(w.sha(0), &cold["sha256"]);
}

#[then(expr = "the command fails with {string}")]
fn fails_with(w: &mut CliWorld, needle: String) {
    let o = w.last.as_ref().unwrap();
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains(&needle));
}

#[then("nothing is written outside the output directory")]
fn no_escape(w: &mut CliWorld) {
    let d = w.dir();
    assert!(!Path::new(&d).join("escaped-start-pbr.png").exists());
}

#[tokio::main]
async fn main() {
    if !Path::new(ROOT).join("input/source/HumanModels.glb").exists() {
        return eprintln!("SKIP: input/source/HumanModels.glb is not present");
    }
    CliWorld::run(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features")).await;
}
