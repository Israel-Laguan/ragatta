//! Live viewport: the runtime's `AppState` projection, re-run in the app's own world whenever the state changes.

use bevy::prelude::*;
use ragatta_core::AppState;
use ragatta_runtime::live::{Resident, apply_ready_gltfs, project};

/// The app's `AppState` and projection bookkeeping. Setting `dirty` re-projects on the next frame.
#[derive(Resource, Default)]
pub struct LiveScene {
    pub state: AppState,
    pub dirty: bool,
    /// glTF placements spawned but not yet posed/materialised.
    pending: bool,
    /// The last projection error, shown in the UI; cleared by the next successful projection.
    pub error: Option<String>,
    resident: Resident,
}

impl LiveScene {
    pub fn new(state: AppState) -> Self {
        Self { state, dirty: true, ..default() }
    }
}

/// Exclusive: projection spawns and despawns entities and reads assets directly.
pub fn sync(world: &mut World) {
    world.resource_scope(|world, mut live: Mut<LiveScene>| {
        let live = &mut *live;
        if live.dirty {
            live.dirty = false;
            match project(world, &mut live.resident, &live.state) {
                Ok(()) => (live.pending, live.error) = (true, None),
                Err(e) => live.error = Some(e.to_string()),
            }
        }
        if live.pending {
            match apply_ready_gltfs(world) {
                Ok(done) => live.pending = !done,
                Err(e) => (live.pending, live.error) = (false, Some(e.to_string())),
            }
        }
    });
}
