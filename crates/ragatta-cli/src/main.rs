//! `ragatta-cli photo`: load a library + scene manifest, frame the Photo-Mode camera, capture a PNG.
//! Every mutation goes through `History`/`reconcile()`, exactly like the GUI and the AI API.

mod sheet;

use clap::{Parser, Subcommand};
use ragatta_core::{AppState, CutAnchorMode, Diff, History, RenderPassMode, load_library_file, load_scene_file};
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
    /// Print the NOTICE "Third-party assets" credit lines generated from the library's attribution fields.
    Notice {
        #[arg(long, default_value = "assets/library.json")]
        library: PathBuf,
    },
    /// Capture many photos in one process: one `photo` argument line per line of the jobs file,
    /// sharing a single warm renderer (no per-photo Bevy startup).
    Batch {
        /// Text file, one job per line, same flags as `photo` (whitespace-separated, no quoting; `#` starts a comment).
        jobs: PathBuf,
        #[arg(long)]
        software: bool,
    },
    /// Capture every cut (start and end anchors) of a scene in one process, one warm renderer.
    /// Files: `<out-dir>/<CUT>-<start|end>-<pass>.png`.
    Cuts {
        #[arg(long, default_value = "assets/library.json")]
        library: PathBuf,
        #[arg(long)]
        scene: PathBuf,
        /// One or more of pbr | mask (repeat the flag); default: the scene's renderPass.
        #[arg(long = "pass")]
        passes: Vec<String>,
        #[arg(long)]
        out_dir: PathBuf,
        /// Default: the scene's renderWidth/renderHeight.
        #[arg(long)]
        width: Option<u32>,
        #[arg(long)]
        height: Option<u32>,
        #[arg(long)]
        software: bool,
        /// Also write `contact-sheet.png` + `contact-sheet.html` (first --pass, every cut, start | end).
        #[arg(long)]
        sheet: bool,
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

/// Short pass name used in output file names; also accepted by `--pass`.
fn pass_tag(p: RenderPassMode) -> &'static str {
    match p {
        RenderPassMode::PbrLit => "pbr",
        RenderPassMode::CelOutline => "cel",
        RenderPassMode::Depth => "depth",
        RenderPassMode::SemanticMask => "mask",
    }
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
    let is_batch = !matches!(cli.cmd, Cmd::Photo { .. });
    if let Cmd::Notice { library } = &cli.cmd {
        let assets = load_library_file(library).map_err(|e| e.to_string())?;
        return Ok(serde_json::Value::String(ragatta_core::attribution_notice(&assets)));
    }
    let mut sheet_job = None;
    let (software, jobs) = match cli.cmd {
        Cmd::Photo { args, software } => (software, vec![args]),
        Cmd::Cuts { library, scene, passes, out_dir, width, height, software, sheet } => {
            let doc = load_scene_file(&scene).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
            // No --pass: use the scene's own pass, named like an explicit one (never a "default" file name).
            let passes = if passes.is_empty() { vec![pass_tag(doc.render_pass).to_string()] } else { passes };
            if sheet {
                sheet_job = Some((out_dir.clone(), doc.cuts.iter().map(|c| c.id.clone()).collect::<Vec<_>>(), passes[0].clone()));
            }
            let mut parsed = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for cut in &doc.cuts {
                // The id becomes part of a file name: it must not escape --out-dir.
                let mut parts = std::path::Path::new(&cut.id).components();
                if !matches!((parts.next(), parts.next()), (Some(std::path::Component::Normal(_)), None)) {
                    return Err(format!("cut id `{}` must be a single file name component", cut.id));
                }
                // Two cuts with one id would select the same cut and overwrite the same files.
                if !seen.insert(cut.id.as_str()) {
                    return Err(format!("cut id `{}` is used by more than one cut", cut.id));
                }
                for anchor in ["start", "end"] {
                    for pass in &passes {
                        let out = out_dir.join(format!("{}-{anchor}-{pass}.png", cut.id));
                        let mut argv: Vec<std::ffi::OsString> = vec![
                            "photo".into(),
                            "--library".into(),
                            library.clone().into(),
                            "--scene".into(),
                            scene.clone().into(),
                            // `--cut=<id>` keeps ids that start with `-` from being parsed as flags.
                            format!("--cut={}", cut.id).into(),
                            "--anchor".into(),
                            anchor.into(),
                            "--out".into(),
                            out.into(),
                        ];
                        for (flag, v) in [("--width", width), ("--height", height)] {
                            if let Some(v) = v {
                                argv.extend([flag.into(), v.to_string().into()]);
                            }
                        }
                        argv.extend(["--pass".into(), pass.into()]);
                        parsed.push(PhotoArgs::try_parse_from(argv).map_err(|e| e.to_string())?);
                    }
                }
            }
            (software, parsed)
        }
        Cmd::Notice { .. } => unreachable!("handled above"),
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
    if let Some((dir, ids, pass)) = sheet_job {
        sheet::write(&dir, &ids, &pass)?;
    }
    // `photo` keeps its single-object output; `batch` prints an array.
    Ok(if !is_batch { out.remove(0) } else { serde_json::Value::Array(out) })
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(serde_json::Value::String(text)) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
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
