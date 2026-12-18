//! Ragatta runtime: a derived Bevy ECS projection on a dedicated render thread.
//! `CaptureEngine` is the only entry point; it never mutates `AppState`.

mod gpu_budget;
mod studio;

use ragatta_capture::frame::PlacementObservation;
use ragatta_core::AppState;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

pub use bevy;

/// F-012: the capture engine's `AppState` projection for a caller-owned Bevy world (ragatta-app's live viewport).
/// The caller's app needs `AssetPlugin { file_path: "/" }`: library source paths are absolute.
pub mod live {
    pub use crate::studio::{Resident, apply_ready_gltfs, project};
}
// The contract lives in the Bevy-free `ragatta-capture`; re-exported so existing paths keep working.
pub use ragatta_capture::{CaptureRequest, CaptureResult, Capturer, RuntimeError, blob};

type Reply<T> = mpsc::Sender<Result<T, RuntimeError>>;
enum Job {
    Capture(AppState, CaptureRequest, Reply<CaptureResult>),
    Observe(AppState, u32, u32, Reply<Vec<PlacementObservation>>),
}

/// Serialises Vulkan device creation and teardown across the engines of one process. Mesa's software driver (CI's
/// llvmpipe) has segfaulted when several engines start or stop at once, as parallel tests do; rendering stays concurrent.
fn device_lifecycle() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    // Init panics are caught before the guard drops, so a poisoned lock only means an earlier engine failed to start.
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Owns the headless Bevy app on its own OS thread; captures are serialized through a channel.
#[derive(Clone)]
pub struct CaptureEngine {
    tx: mpsc::Sender<Option<Job>>,
    thread: Arc<Mutex<Option<JoinHandle<()>>>>,
    /// `(used, budget)` bytes as one value (no torn pair), written by the render thread after init and after every capture.
    gpu: Arc<Mutex<Option<(u64, u64)>>>,
}

impl CaptureEngine {
    pub fn spawn(fps: u32) -> Self {
        // `None` is the stop message, so any clone can shut the thread down.
        let (tx, rx) = mpsc::channel::<Option<Job>>();
        let gpu: Arc<Mutex<Option<(u64, u64)>>> = Arc::default();
        let gpu_w = gpu.clone();
        let thread = std::thread::Builder::new()
            .name("ragatta-render".into())
            .spawn(move || {
                // No GPU adapter makes Bevy panic during init; report it to every caller instead.
                let lifecycle = device_lifecycle();
                let mut studio = std::panic::catch_unwind(|| studio::Studio::new(fps)).map_err(|e| {
                    e.downcast_ref::<String>()
                        .cloned()
                        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "render init panicked".into())
                });
                drop(lifecycle);
                let publish = |s: &mut studio::Studio| *gpu_w.lock().unwrap() = s.gpu_memory();
                if let Ok(s) = &mut studio {
                    publish(s);
                }
                while let Ok(Some(job)) = rx.recv() {
                    let unavailable = |msg: &String| RuntimeError::EngineUnavailable(msg.clone());
                    match job {
                        Job::Capture(state, req, reply) => {
                            let _ = reply.send(match &mut studio {
                                Ok(s) => s.seek_and_settle(&state, &req),
                                Err(msg) => Err(unavailable(msg)),
                            });
                        }
                        Job::Observe(state, w, h, reply) => {
                            let _ = reply.send(match &mut studio {
                                Ok(s) => s.observe(&state, w, h),
                                Err(msg) => Err(unavailable(msg)),
                            });
                        }
                    }
                    if let Ok(s) = &mut studio {
                        publish(s);
                    }
                }
                let _teardown = device_lifecycle();
                drop(studio);
            })
            .expect("spawn render thread");
        Self { tx, thread: Arc::new(Mutex::new(Some(thread))), gpu }
    }

    /// Stop the render thread and wait for the GPU device to be torn down.
    /// Call before process exit: exiting while Vulkan is live can segfault in the driver.
    /// Idempotent; later captures return `EngineDied`. A failed start surfaces as `EngineUnavailable`.
    pub fn shutdown(&self) {
        let _ = self.tx.send(None);
        if let Some(h) = self.thread.lock().unwrap().take() {
            let _ = h.join();
        }
    }

    /// Blocking capture of `state` as seen through its active Photo-Mode camera.
    pub fn capture(&self, state: AppState, req: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        let (width, height) = (req.width, req.height);
        self.request(width, height, |reply| Job::Capture(state, req, reply))
    }

    /// Blocking T-060 observation: per-placement mask pixel counts and evaluated bone positions. Writes nothing.
    pub fn observe(&self, state: AppState, width: u32, height: u32) -> Result<Vec<PlacementObservation>, RuntimeError> {
        self.request(width, height, |reply| Job::Observe(state, width, height, reply))
    }

    fn request<T>(&self, width: u32, height: u32, job: impl FnOnce(Reply<T>) -> Job) -> Result<T, RuntimeError> {
        if !(16..=8192).contains(&width) || !(16..=8192).contains(&height) {
            return Err(RuntimeError::InvalidSize(width, height));
        }
        let died = || RuntimeError::EngineDied("the render thread is gone".into());
        let (rtx, rrx) = mpsc::channel();
        self.tx.send(Some(job(rtx))).map_err(|_| died())?;
        rrx.recv().map_err(|_| died())?
    }
}

impl Capturer for CaptureEngine {
    fn capture(&self, state: AppState, req: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        CaptureEngine::capture(self, state, req)
    }
    fn observe(&self, state: AppState, width: u32, height: u32) -> Result<Vec<PlacementObservation>, RuntimeError> {
        CaptureEngine::observe(self, state, width, height)
    }
    fn shutdown(&self) {
        CaptureEngine::shutdown(self)
    }
    fn gpu_memory_mb(&self) -> Option<(u64, u64)> {
        (*self.gpu.lock().unwrap()).map(|(used, total)| (used >> 20, total >> 20))
    }
}
