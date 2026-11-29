//! Ragatta runtime: a derived Bevy ECS projection on a dedicated render thread.
//! `CaptureEngine` is the only entry point; it never mutates `AppState`.

mod studio;

use ragatta_core::AppState;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

pub use bevy;
// The contract lives in the Bevy-free `ragatta-capture`; re-exported so existing paths keep working.
pub use ragatta_capture::{CaptureRequest, CaptureResult, Capturer, RuntimeError, blob};

type Job = (AppState, CaptureRequest, mpsc::Sender<Result<CaptureResult, RuntimeError>>);

/// Owns the headless Bevy app on its own OS thread; captures are serialized through a channel.
#[derive(Clone)]
pub struct CaptureEngine {
    tx: mpsc::Sender<Option<Job>>,
    thread: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl CaptureEngine {
    pub fn spawn(fps: u32) -> Self {
        // `None` is the stop message, so any clone can shut the thread down.
        let (tx, rx) = mpsc::channel::<Option<Job>>();
        let thread = std::thread::Builder::new()
            .name("ragatta-render".into())
            .spawn(move || {
                // No GPU adapter makes Bevy panic during init; report it to every caller instead.
                let mut studio = std::panic::catch_unwind(|| studio::Studio::new(fps)).map_err(|e| {
                    e.downcast_ref::<String>()
                        .cloned()
                        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "render init panicked".into())
                });
                while let Ok(Some((state, req, reply))) = rx.recv() {
                    let result = match &mut studio {
                        Ok(s) => s.seek_and_settle(&state, &req),
                        Err(msg) => Err(RuntimeError::EngineUnavailable(msg.clone())),
                    };
                    let _ = reply.send(result);
                }
            })
            .expect("spawn render thread");
        Self { tx, thread: Arc::new(Mutex::new(Some(thread))) }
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
        if !(16..=8192).contains(&req.width) || !(16..=8192).contains(&req.height) {
            return Err(RuntimeError::InvalidSize(req.width, req.height));
        }
        let died = || RuntimeError::EngineDied("the render thread is gone".into());
        let (rtx, rrx) = mpsc::channel();
        self.tx.send(Some((state, req, rtx))).map_err(|_| died())?;
        rrx.recv().map_err(|_| died())?
    }
}

impl Capturer for CaptureEngine {
    fn capture(&self, state: AppState, req: CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        CaptureEngine::capture(self, state, req)
    }
    fn shutdown(&self) {
        CaptureEngine::shutdown(self)
    }
}
