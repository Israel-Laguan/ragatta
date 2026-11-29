//! `ragatta-cli photo`: load a library + scene manifest, frame the Photo-Mode camera, capture a PNG.
//! Every mutation goes through `History`/`reconcile()`, exactly like the GUI and the AI API.

use clap::{Parser, Subcommand};
use ragatta_core::{load_library_file, load_scene_file, AppState, CutAnchorMode, Diff, History, RenderPassMode};
use ragatta_runtime::{CaptureEngine, CaptureRequest};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(version, about = "Ragatta headless photo-mode exporter")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Capture one deterministic photo.
    Photo {
        #[command(flatten)]
        args: PhotoArgs,
        /// Force Mesa llvmpipe (Lavapipe) for byte-identical output across machines.
        #[arg(long)]
        software: bool,
    },
    /// Capture many photos in one process: one `photo` argument line per line of the jobs file,
    /// sharing a single warm renderer (no per-photo Bevy startup).
    Batch {
        /// Text file, one job per line, same flags as `photo` (whitespace-separated, no quoting; `#` starts a comment).
        jobs: PathBuf,
        #[arg(long)]
        software: bool,
    },
}

#[derive(Parser)]
struct PhotoArgs {
    #[arg(long, default_value = "assets/library.json")]
    library: PathBuf,
    #[arg(long)]
    scene: PathBuf,
    /// Jump to a cut before applying camera overrides.
    #[arg(long)]
    cut: Option<String>,
    #[arg(long, value_enum, default_value = "start")]
    anchor: Anchor,
    /// Camera position `x,y,z`.
    #[arg(long, value_parser = vec3, allow_hyphen_values = true)]
    pos: Option<[f32; 3]>,
    /// Camera look-at target `x,y,z`.
    #[arg(long, value_parser = vec3, allow_hyphen_values = true)]
    target: Option<[f32; 3]>,
    #[arg(long)]
    focal: Option<f32>,
    #[arg(long, allow_hyphen_values = true)]
    roll: Option<f32>,
    /// pbr | cel | depth | mask (default: the scene's renderPass)
    #[arg(long)]
    pass: Option<String>,
    /// Default: the scene's renderWidth/renderHeight.
    #[arg(long)]
    width: Option<u32>,
    #[arg(long)]
    height: Option<u32>,
    #[arg(long)]
    out: PathBuf,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Anchor {
    Start,
    End,
}

fn vec3(s: &str) -> Result<[f32; 3], String> {
    let v: Vec<f32> = s.split(',').map(|p| p.trim().parse::<f32>().map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
    v.try_into().map_err(|_| "expected x,y,z".to_string())
}

/// Build the `AppState` and capture request for one photo; every mutation goes through `History`.
fn prepare(a: PhotoArgs) -> Result<(AppState, CaptureRequest, u32), String> {
    let PhotoArgs { library, scene, cut, anchor, pos, target, focal, roll, pass, width, height, out } = a;
    let mut state = AppState::default();
    let mut history = History::default();
    let mut apply = |state: &mut AppState, diff: Diff| -> Result<(), String> {
        *state = history.apply(state, diff).map_err(|e| e.to_string())?.0;
        Ok(())
    };
    for asset in load_library_file(&library).map_err(|e| e.to_string())? {
        apply(&mut state, Diff::ImportAsset { asset })?;
    }
    let doc = load_scene_file(&scene).map_err(|e| e.to_string())?;
    let (fps, w, h) = (doc.fps, doc.render_width, doc.render_height);
    apply(&mut state, Diff::LoadScene { scene: doc })?;
    if let Some(cut_id) = cut {
        let anchor = match anchor {
            Anchor::Start => CutAnchorMode::Start,
            Anchor::End => CutAnchorMode::End,
        };
        apply(&mut state, Diff::SwitchCut { cut_id, anchor, hard_cut: true })?;
    }
    let mut camera = state.active_camera.clone();
    camera.pos = pos.unwrap_or(camera.pos);
    camera.target = target.unwrap_or(camera.target);
    camera.focal_length_mm = focal.unwrap_or(camera.focal_length_mm);
    camera.roll_deg = roll.unwrap_or(camera.roll_deg);
    apply(&mut state, Diff::SetActiveCamera { camera })?;
    let pass = match pass {
        Some(p) => serde_json::from_value::<RenderPassMode>(serde_json::Value::String(p)).map_err(|e| format!("--pass: {e}"))?,
        None => state.render_pass,
    };
    let req = CaptureRequest { width: width.unwrap_or(w), height: height.unwrap_or(h), pass, out_path: out };
    Ok((state, req, fps))
}

fn run(cli: Cli) -> Result<serde_json::Value, String> {
    let is_batch = matches!(cli.cmd, Cmd::Batch { .. });
    let (software, jobs) = match cli.cmd {
        Cmd::Photo { args, software } => (software, vec![args]),
        Cmd::Batch { jobs, software } => {
            let text = std::fs::read_to_string(&jobs).map_err(|e| format!("{}: {e}", jobs.display()))?;
            let mut parsed = Vec::new();
            for (n, line) in text.lines().enumerate() {
                let line = line.split('#').next().unwrap_or("").trim();
                if line.is_empty() {
                    continue;
                }
                let argv = std::iter::once("photo").chain(line.split_whitespace());
                parsed.push(PhotoArgs::try_parse_from(argv).map_err(|e| format!("{}:{}: {e}", jobs.display(), n + 1))?);
            }
            (software, parsed)
        }
    };
    if software {
        // SAFETY: set before any thread (render, sysmon) is spawned.
        unsafe { std::env::set_var("WGPU_ADAPTER_NAME", "llvmpipe") };
    }
    // Prepare everything first so a bad line fails before the GPU starts.
    let prepared = jobs.into_iter().map(prepare).collect::<Result<Vec<_>, _>>()?;
    // shortcut: one engine, fps taken from the first job's scene, upgrade if scenes with different fps are mixed.
    let Some(fps) = prepared.first().map(|p| p.2) else { return Err("no jobs".into()) };
    let engine = CaptureEngine::spawn(fps);
    let results: Vec<_> = prepared.into_iter().map(|(state, req, _)| engine.capture(state, req)).collect();
    engine.shutdown();
    let mut out = Vec::new();
    for r in results {
        out.push(serde_json::to_value(r.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?);
    }
    // `photo` keeps its single-object output; `batch` prints an array.
    Ok(if !is_batch { out.remove(0) } else { serde_json::Value::Array(out) })
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(v) => {
            println!("{v}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
