//! Ragatta runtime: a derived Bevy ECS projection on a dedicated render thread.
//! `CaptureEngine` is the only entry point; it never mutates `AppState`.

pub mod blob;
mod studio;

use ragatta_core::{AppState, RenderPassMode};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

pub use bevy;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CaptureRequest {
    pub width: u32,
    pub height: u32,
    pub pass: RenderPassMode,
    pub out_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CaptureResult {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub pass: RenderPassMode,
    pub sha256: String,
}

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("render pass {0:?} is not implemented yet (milestone 1 supports PbrLit and SemanticMask)")]
    UnsupportedPass(RenderPassMode),
    #[error("no active scene")]
    NoActiveScene,
    #[error("invalid capture size {0}x{1} (allowed 16..=8192)")]
    InvalidSize(u32, u32),
    #[error("asset failed to load: {0}")]
    Asset(String),
    #[error("timed out waiting for {0}")]
    Timeout(String),
    #[error("PNG encode failed: {0}")]
    Encode(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("render engine unavailable: {0}")]
    EngineDied(String),
}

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
                        Err(msg) => Err(RuntimeError::EngineDied(msg.clone())),
                    };
                    let _ = reply.send(result);
                }
            })
            .expect("spawn render thread");
        Self { tx, thread: Arc::new(Mutex::new(Some(thread))) }
    }

    /// Stop the render thread and wait for the GPU device to be torn down.
    /// Call before process exit: exiting while Vulkan is live can segfault in the driver.
    /// Idempotent; later captures return `EngineDied`.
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
        let died = || RuntimeError::EngineDied("render thread exited".into());
        let (rtx, rrx) = mpsc::channel();
        self.tx.send(Some((state, req, rtx))).map_err(|_| died())?;
        rrx.recv().map_err(|_| died())?
    }
}
