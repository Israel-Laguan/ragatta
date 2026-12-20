//! Photo tab: optics (focal length, roll), render pass, output size, and captures through the headless `CaptureEngine`
//! (photo of the current view, a cut's frame sequence, a contact sheet of every cut). Captures run on a worker thread;
//! the engine is spawned on first use and shut down when the app closes.

use crate::viewport::LiveScene;
use bevy::prelude::*;
use bevy_egui::egui;
use ragatta_core::{AppState, CutAnchorMode, CutDef, Diff, OperationKind, OperationStatus, RenderPassMode, state_at, state_at_anchor};
use ragatta_runtime::{CaptureEngine, CaptureRequest};
use std::path::PathBuf;
use std::sync::{Mutex, mpsc};

const PASSES: [RenderPassMode; 4] = [RenderPassMode::PbrLit, RenderPassMode::CelOutline, RenderPassMode::Depth, RenderPassMode::SemanticMask];
const FOCAL_PRESETS_MM: [f32; 5] = [24.0, 35.0, 50.0, 85.0, 135.0];

/// Ids become file names: refuse separators and dot names (the CLI applies the same rule).
fn file_safe(id: &str) -> Result<&str, String> {
    if id.is_empty() || id == "." || id == ".." || id.contains(['/', '\\']) { Err(format!("`{id}` cannot be used in a file name")) } else { Ok(id) }
}

/// One shot: the state to render and where; an error stops the job.
type Shot = Result<(AppState, CaptureRequest), String>;

/// One capture job: the shots, made lazily on the worker (a long sequence never holds every frame's state at once),
/// then optionally a contact sheet over the written files.
struct Job {
    dir: PathBuf,
    total: usize,
    shots: Box<dyn Iterator<Item = Shot> + Send>,
    sheet: Option<(PathBuf, Vec<String>, &'static str)>,
}

enum Progress {
    Shot,
    Done(Result<String, String>),
}

struct Running {
    /// In a Mutex only because a resource must be `Sync`; the UI system is its only reader.
    rx: Mutex<mpsc::Receiver<Progress>>,
    done: usize,
    total: usize,
}

#[derive(Default)]
pub struct PhotoPanel {
    engine: Option<CaptureEngine>,
    size: Option<(u32, u32)>,
    out_dir: String,
    sequence_cut: String,
    revision: u64,
    running: Option<Running>,
    status: String,
    bookmarks: crate::bookmarks::CameraBookmarks,
}

impl Drop for PhotoPanel {
    // The render thread must be joined before process exit (Vulkan teardown), as the CLI and API do.
    fn drop(&mut self) {
        if let Some(e) = &self.engine {
            e.shutdown();
        }
    }
}

impl PhotoPanel {
    fn start(&mut self, fps: u32, job: Job) {
        let engine = self.engine.get_or_insert_with(|| CaptureEngine::spawn(fps)).clone();
        let (tx, rx) = mpsc::channel();
        let total = job.total;
        std::thread::spawn(move || {
            let mut last = None;
            for shot in job.shots {
                let (state, req) = match shot {
                    Ok(s) => s,
                    Err(e) => return drop(tx.send(Progress::Done(Err(e)))),
                };
                match engine.capture(state, req) {
                    Ok(r) => {
                        last = Some(r.path);
                        let _ = tx.send(Progress::Shot);
                    }
                    Err(e) => return drop(tx.send(Progress::Done(Err(e.to_string())))),
                }
            }
            let result = match job.sheet {
                Some((dir, ids, pass)) => ragatta_capture::sheet::write(&dir, &ids, pass).map(|()| format!("contact sheet in {}", dir.display())),
                None => Ok(last.map_or_else(String::new, |p| format!("saved {}", p.display()))),
            };
            let _ = tx.send(Progress::Done(result));
        });
        self.running = Some(Running { rx: Mutex::new(rx), done: 0, total });
        self.status.clear();
    }

    pub(crate) fn poll(&mut self, live: &mut LiveScene) {
        let Some(run) = self.running.as_mut() else { return };
        let rx = run.rx.get_mut().unwrap_or_else(|e| e.into_inner());
        loop {
            let p = match rx.try_recv() {
                Ok(p) => p,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => Progress::Done(Err("capture worker disconnected".into())),
            };
            match p {
                Progress::Shot => {
                    run.done += 1;
                    live.set_status(OperationKind::Capture, OperationStatus::InProgress { progress: run.done as f32 / run.total.max(1) as f32 });
                }
                Progress::Done(r) => {
                    live.set_status(
                        OperationKind::Capture,
                        match &r {
                            Ok(_) => OperationStatus::Completed,
                            Err(message) => OperationStatus::Failed { message: message.clone() },
                        },
                    );
                    self.status = r.unwrap_or_else(|e| format!("Error: {e}"));
                    self.running = None;
                    return;
                }
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        let revision = live.events.drain();
        if self.revision != revision {
            self.revision = revision;
            if !live.state.active_scene().is_some_and(|s| s.cuts.iter().any(|c| c.id == self.sequence_cut)) {
                self.sequence_cut.clear();
            }
        }
        let Some(scene) = live.state.active_scene().cloned() else {
            ui.weak("Open a scene to shoot it.");
            return;
        };
        if self.out_dir.is_empty() {
            self.out_dir = "renders".into();
        }
        let (mut w, mut h) = self.size.unwrap_or((scene.render_width, scene.render_height));
        let busy = !live.can_capture();

        // State edits wait while a scene loads, as in the other panels.
        ui.add_enabled_ui(live.can_edit(), |ui| {
            let cam = &mut live.state.active_camera;
            ui.horizontal(|ui| {
                // Optics edit the live camera like navigation does: committed with the next edit, reverted by Undo.
                ui.label("Focal");
                ui.add(egui::DragValue::new(&mut cam.focal_length_mm).range(8.0..=600.0).speed(0.5).suffix(" mm"));
                for mm in FOCAL_PRESETS_MM {
                    if ui.small_button(format!("{mm:.0}")).clicked() {
                        cam.focal_length_mm = mm;
                    }
                }
                ui.separator();
                ui.label("Roll");
                ui.add(egui::DragValue::new(&mut cam.roll_deg).range(-180.0..=180.0).speed(0.5).suffix("°"));
            });
            ui.horizontal(|ui| {
                ui.label("Pass");
                let mut pass = live.state.render_pass;
                egui::ComboBox::from_id_salt("pass").selected_text(pass.tag()).show_ui(ui, |ui| {
                    for p in PASSES {
                        ui.selectable_value(&mut pass, p, p.tag());
                    }
                });
                if pass != live.state.render_pass
                    && let Err(e) = live.dispatch(Diff::SetRenderPass { pass })
                {
                    self.status = format!("Error: {e}");
                }
                ui.separator();
                ui.label("Size");
                ui.add(egui::DragValue::new(&mut w).range(16..=8192));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut h).range(16..=8192));
                ui.separator();
                ui.label("Into");
                ui.add(egui::TextEdit::singleline(&mut self.out_dir).desired_width(140.0));
            });
        });
        self.size = Some((w, h));

        let dir = PathBuf::from(self.out_dir.trim());
        let out = Out { dir, size: (w, h), pass: live.state.render_pass };
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Capture photo").on_hover_text("the current view, in the selected pass").clicked() {
                    self.submit(scene.fps, out.photo(&live.state, &scene.id), live);
                }
                ui.separator();
                let label = if self.sequence_cut.is_empty() { "cut…" } else { self.sequence_cut.as_str() };
                egui::ComboBox::from_id_salt("seq_cut").selected_text(label).show_ui(ui, |ui| {
                    for c in &scene.cuts {
                        ui.selectable_value(&mut self.sequence_cut, c.id.clone(), format!("{}  ({} f)", c.id, c.duration_frames));
                    }
                });
                let cut = scene.cuts.iter().find(|c| c.id == self.sequence_cut);
                if ui.add_enabled(cut.is_some(), egui::Button::new("Export sequence")).clicked() {
                    self.submit(scene.fps, out.sequence(&live.state, cut.expect("checked")), live);
                }
                ui.separator();
                if ui.add_enabled(!scene.cuts.is_empty(), egui::Button::new("Contact sheet")).on_hover_text("start and end of every cut").clicked() {
                    self.submit(scene.fps, out.sheet(&live.state, &scene.cuts), live);
                }
                let cam = live.state.active_camera.clone();
                for diff in self.bookmarks.ui(ui, &live.state, &cam) {
                    if let Err(e) = live.dispatch(diff) {
                        self.status = format!("Error: {e}");
                    }
                }
            });
        });
        if let Some(run) = &self.running {
            ui.add(egui::ProgressBar::new(run.done as f32 / run.total.max(1) as f32).text(format!("{}/{} images", run.done, run.total)).animate(true));
        } else if !self.status.is_empty() {
            let color = if self.status.starts_with("Error") { egui::Color32::LIGHT_RED } else { ui.visuals().weak_text_color() };
            ui.colored_label(color, &self.status);
        }
    }

    fn submit(&mut self, fps: u32, job: Result<Job, String>, live: &mut LiveScene) {
        match job.and_then(|j| std::fs::create_dir_all(&j.dir).map(|()| j).map_err(|e| e.to_string())) {
            Ok(job) => {
                live.set_status(OperationKind::Capture, OperationStatus::Pending);
                self.start(fps, job);
            }
            Err(e) => {
                self.status = format!("Error: {e}");
                live.set_status(OperationKind::Capture, OperationStatus::Failed { message: e });
            }
        }
    }
}

/// Where and how a job's images are written.
#[derive(Clone)]
struct Out {
    dir: PathBuf,
    size: (u32, u32),
    pass: RenderPassMode,
}

impl Out {
    fn req(&self, name: String) -> CaptureRequest {
        CaptureRequest { width: self.size.0, height: self.size.1, pass: self.pass, out_path: self.dir.join(name) }
    }

    /// The current view as `<scene>-photo-NNN-<pass>.png`, numbered past existing files.
    fn photo(&self, state: &AppState, scene_id: &str) -> Result<Job, String> {
        let (id, tag) = (file_safe(scene_id)?, self.pass.tag());
        let n = (1..).find(|n| !self.dir.join(format!("{id}-photo-{n:03}-{tag}.png")).exists()).expect("unbounded");
        Ok(self.job(vec![Ok((state.clone(), self.req(format!("{id}-photo-{n:03}-{tag}.png"))))], None))
    }

    /// Every frame of `cut` as `<cut>-NNNNN-<pass>.png` (the CLI `sequence` naming).
    fn sequence(&self, state: &AppState, cut: &CutDef) -> Result<Job, String> {
        let id = file_safe(&cut.id)?.to_owned();
        let frames = cut.duration_frames.max(1);
        let (state, out) = (state.clone(), self.clone());
        let shots =
            (0..frames).map(move |f| Ok((state_at(&state, &id, f).map_err(|e| e.to_string())?, out.req(format!("{id}-{f:05}-{}.png", out.pass.tag())))));
        Ok(Job { dir: self.dir.clone(), total: frames as usize, shots: Box::new(shots), sheet: None })
    }

    /// Start and end of every cut as `<cut>-<anchor>-<pass>.png`, then the contact sheet (the CLI `cuts --sheet` naming).
    fn sheet(&self, state: &AppState, cuts: &[CutDef]) -> Result<Job, String> {
        let shots = cuts
            .iter()
            .flat_map(|c| [(c, CutAnchorMode::Start, "start"), (c, CutAnchorMode::End, "end")])
            .map(|(c, anchor, name)| {
                let id = file_safe(&c.id)?;
                let at = state_at_anchor(state, id, anchor).map_err(|e| e.to_string())?;
                Ok((at, self.req(format!("{id}-{name}-{}.png", self.pass.tag()))))
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(self.job(shots.into_iter().map(Ok).collect(), Some((self.dir.clone(), cuts.iter().map(|c| c.id.clone()).collect(), self.pass.tag()))))
    }

    fn job(&self, shots: Vec<Shot>, sheet: Option<(PathBuf, Vec<String>, &'static str)>) -> Job {
        Job { dir: self.dir.clone(), total: shots.len(), shots: Box::new(shots.into_iter()), sheet }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ragatta_core::reconcile;
    use std::path::Path;

    /// The fixture scene's contact sheet through the worker thread and a real headless engine (skips without a GPU adapter).
    #[test]
    fn progress_and_disconnection_are_visible_even_with_the_tab_closed() {
        let (tx, rx) = mpsc::channel();
        let mut panel = PhotoPanel::default();
        panel.running = Some(Running { rx: Mutex::new(rx), done: 0, total: 2 });
        let mut live = LiveScene::new(AppState::default());
        tx.send(Progress::Shot).unwrap();
        panel.poll(&mut live);
        assert_eq!(live.statuses.get(OperationKind::Capture), OperationStatus::InProgress { progress: 0.5 });
        drop(tx);
        panel.poll(&mut live);
        assert!(matches!(live.statuses.get(OperationKind::Capture), OperationStatus::Failed { .. }));
        assert!(panel.running.is_none());
    }

    #[test]
    fn contact_sheet_job_writes_every_anchor_and_the_sheet() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let mut state = AppState::default();
        for asset in ragatta_core::load_library_file(&root.join("assets/test/test-library.json")).unwrap() {
            state = reconcile(&state, Diff::ImportAsset { asset }).unwrap().0;
        }
        let scene = ragatta_core::load_scene_file(&root.join("assets/test/scene.json")).unwrap();
        state = reconcile(&state, Diff::LoadScene { scene }).unwrap().0;
        let d = tempfile::tempdir().unwrap();
        let out = Out { dir: d.path().to_path_buf(), size: (160, 90), pass: RenderPassMode::PbrLit };
        let cuts = state.active_scene().unwrap().cuts.clone();
        let mut panel = PhotoPanel::default();
        let mut live = LiveScene::new(state.clone());
        live.finish_loading();
        panel.submit(24, out.sheet(&state, &cuts), &mut live);
        // Poll more slowly than the ordinary test timeout to exercise the capture grace period.
        let mut recovery = crate::recovery::Recovery::spawn(d.path().join("checkpoint.json"), std::time::Duration::from_millis(20));
        recovery.beat(&live);
        assert!(live.statuses.is_active(OperationKind::Capture));
        let start = std::time::Instant::now();
        while panel.running.is_some() {
            assert!(start.elapsed().as_secs() < 120, "capture job did not finish");
            std::thread::sleep(std::time::Duration::from_millis(50));
            recovery.beat(&live);
            panel.poll(&mut live);
        }
        assert!(!recovery.stalled());
        if panel.status.contains("render engine unavailable") {
            return eprintln!("SKIP: {}", panel.status);
        }
        assert_eq!(live.statuses.get(OperationKind::Capture), OperationStatus::Completed);
        assert!(panel.status.starts_with("contact sheet"), "{}", panel.status);
        for c in &cuts {
            for anchor in ["start", "end"] {
                assert!(d.path().join(format!("{}-{anchor}-pbr.png", c.id)).exists());
            }
        }
        assert!(d.path().join("contact-sheet.png").exists() && d.path().join("contact-sheet.html").exists());
        let n = out.photo(&state, "test_fixture").unwrap().shots.next().unwrap().unwrap().1.out_path;
        assert!(n.ends_with("test_fixture-photo-001-pbr.png"), "{n:?}");
        assert!(out.photo(&state, "../up").is_err());
    }

    #[test]
    fn ids_with_separators_or_dot_names_are_not_file_safe() {
        assert!(file_safe("CUT-01").is_ok());
        for bad in ["", ".", "..", "a/b", "..\\x"] {
            assert!(file_safe(bad).is_err(), "{bad}");
        }
    }
}
