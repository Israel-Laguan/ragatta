//! The capture contract shared by the renderer and its callers. No Bevy or GPU dependencies,
//! so `ragatta-api` and tests can compile and run without building the renderer.

pub mod blob;
pub mod canonical;
pub mod character;
pub mod frame;
pub mod ingest;
pub mod rebake;
pub mod sheet;

use ragatta_core::{AppState, RenderPassMode};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
    #[error("render pass {0:?} is not supported by this renderer")]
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
    /// The render engine could not start (no GPU adapter, init panic).
    #[error("render engine unavailable: {0}")]
    EngineUnavailable(String),
    /// The render thread stopped after it started (panic during a capture, or after `shutdown`).
    #[error("render thread exited: {0}")]
    EngineDied(String),
    /// Two visible placements hash to the same semantic-mask colour, so their pixels cannot be told apart.
    #[error("placements {0:?} and {1:?} share a semantic-mask colour; rename one of them")]
    MaskCollision(String, String),
}

/// Something that can render `state` through its active Photo-Mode camera.
/// Implemented by `ragatta-runtime`'s Bevy engine; tests use fakes.
pub trait Capturer: Send + Sync {
    /// Blocking capture.
    fn capture(&self, state: AppState, req: CaptureRequest) -> Result<CaptureResult, RuntimeError>;
    /// T-060: what the renderer sees of `state` through its active camera at `width` x `height`: one entry per visible placement.
    /// Never writes a file.
    fn observe(&self, _state: AppState, _width: u32, _height: u32) -> Result<Vec<frame::PlacementObservation>, RuntimeError> {
        Err(RuntimeError::EngineUnavailable("this renderer cannot observe frames".into()))
    }
    /// Release the renderer before process exit (Vulkan teardown). Idempotent.
    fn shutdown(&self);
    /// GPU memory `(used_mb, budget_mb)` as last seen by the renderer; `None` when it cannot tell (no Vulkan memory budget).
    fn gpu_memory_mb(&self) -> Option<(u64, u64)> {
        None
    }
}
