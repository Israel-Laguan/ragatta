//! Live viewport: incremental projection of applied bus effects in the app's Bevy world.
//! F-013: every edit goes through `ragatta-bus` (resource policy, history, log), as MCP/REST edits do.

use bevy::prelude::*;
use ragatta_bus::DiffBus;
use ragatta_core::{AppState, Diff, OperationKind, OperationStatus, OperationStatusMap};
use ragatta_runtime::live::{Resident, apply_effects, apply_ready_gltfs, face_sprites};
use std::path::Path;

/// Frames the loader stays up after the projection finishes, while Bevy compiles the new meshes' pipelines (they pop in otherwise).
// shortcut: a frame count, not a pipeline-cache check; raise it (or query the render world) if objects still pop in.
const SETTLE_FRAMES: u32 = 15;
/// A glTF placement still not ready after this long (e.g. a `sourceNode` the file does not contain) is reported and
/// stops blocking the UI. The headless capture bounds the same wait by frame count.
const READY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// The app's `AppState` and projection bookkeeping. `state` is the bus state plus any camera navigation not yet committed.
#[derive(Resource)]
pub struct LiveScene {
    pub state: AppState,
    pub resources: ragatta_core::ResourceSnapshot,
    pub(crate) events: crate::events::Events,
    committed_camera: ragatta_core::CameraDef,
    /// glTF placements spawned but not yet posed/materialised.
    pending: bool,
    /// The last projection error, shown in the UI; cleared by the next successful projection.
    pub error: Option<String>,
    /// Operation statuses keyed by `OperationKind` (replaces `loading` bool).
    pub statuses: OperationStatusMap,
    /// Counts explicit scene opens: a reload of the same scene id is still a different scene instance.
    pub loads: u64,
    settle: u32,
    pending_since: Option<std::time::Instant>,
    /// Past READY_TIMEOUT: the UI is unblocked, but pending placements are still polled and applied if they arrive.
    timed_out: bool,
    resident: Resident,
    bus: DiffBus,
}

impl LiveScene {
    pub fn with_blobs(state: AppState, blobs: ragatta_capture::blob::BlobStore) -> Self {
        let mut live = Self::new(state);
        live.bus = live.bus.with_preparer(move |state| ragatta_capture::character::prepare(state, &blobs));
        live
    }
    pub fn new(state: AppState) -> Self {
        let bus = DiffBus::new(state.clone());
        Self {
            events: crate::events::Events::new(bus.subscribe()),
            committed_camera: state.active_camera.clone(),
            bus,
            resources: default(),
            state,
            pending: false,
            error: None,
            statuses: {
                let mut m = OperationStatusMap::new();
                m.set(OperationKind::SceneLoad, OperationStatus::Pending);
                m
            },
            loads: 0,
            settle: SETTLE_FRAMES,
            pending_since: None,
            timed_out: false,
            resident: Resident::default(),
        }
    }

    pub(crate) fn settling(&self) -> bool {
        self.pending || self.settle > 0
    }

    pub(crate) fn restart_projection(&mut self) {
        self.events.effects = vec![ragatta_core::SideEffect::RebuildProjection];
        self.events.rebuild_on_edit = false;
        self.pending = false;
        self.pending_since = None;
        self.timed_out = false;
        self.settle = SETTLE_FRAMES;
        self.set_status(OperationKind::SceneLoad, OperationStatus::Pending);
    }

    pub fn is_loading(&self) -> bool {
        self.statuses.is_active(OperationKind::SceneLoad)
    }

    pub fn can_edit(&self) -> bool {
        ragatta_core::can_edit(&self.state, &self.statuses).is_ok()
    }

    pub fn can_capture(&self) -> bool {
        ragatta_core::can_capture(&self.state, &self.statuses).is_ok()
    }

    pub fn can_reload_session(&self) -> bool {
        ragatta_core::can_reload_session(&self.state, &self.statuses).is_ok()
    }

    pub fn set_status(&mut self, kind: OperationKind, status: OperationStatus) {
        self.statuses.set(kind, status);
    }

    pub fn finish_loading(&mut self) {
        self.settle = 0;
        self.statuses.set(OperationKind::SceneLoad, OperationStatus::Completed);
    }

    /// Applies `diff` through the bus. Camera navigation since the last edit is committed first as one `SetActiveCamera`,
    /// so orbiting never floods the undo history; Undo/Redo skip that and so also revert uncommitted navigation.
    pub fn dispatch(&mut self, diff: Diff) -> Result<(), String> {
        let snapshot = ragatta_sysmon::sample();
        let undo_redo = matches!(diff, Diff::Undo | Diff::Redo);
        let load = matches!(diff, Diff::LoadScene { .. } | Diff::RestoreCheckpoint { .. });
        let camera = self.state.active_camera.clone();
        if !undo_redo && camera != self.committed_camera {
            self.bus.dispatch(Diff::SetActiveCamera { camera: camera.clone() }, &snapshot).map_err(|e| e.to_string())?;
            self.committed_camera = camera;
        }
        let result = self.bus.dispatch_state(diff, &snapshot);
        if let Ok(state) = result.as_ref() {
            self.committed_camera = state.active_camera.clone();
        }
        if load && result.is_ok() {
            self.statuses.set(OperationKind::SceneLoad, OperationStatus::InProgress { progress: 0.0 });
        }
        self.loads += (load && result.is_ok() && !self.statuses.is_active(OperationKind::SessionReload)) as u64;
        result.map(|state| self.state = state).map_err(|e| e.to_string())
    }

    /// Session events for bus subscribers. Narrow on purpose: `Applied`/`Rejected` only ever come from `dispatch`, and
    /// `dispatch` here also mirrors the state and commits camera moves, so the bus itself is not exposed.
    pub fn announce_saved(&self, path: String, conflict: Option<String>) {
        self.bus.announce_saved(path, conflict);
    }

    pub fn announce_reloaded(&self, path: String) {
        self.bus.announce_reloaded(path);
    }

    pub fn subscribe(&self) -> ragatta_bus::EventReceiver {
        self.bus.subscribe()
    }

    pub(crate) fn watch_undo(&self) -> Option<ragatta_core::UndoWatch> {
        self.bus.watch_undo()
    }

    /// Writes the active scene as a manifest (the format `load_scene_file` reads).
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let scene = self.state.active_scene().ok_or("no scene loaded")?;
        let json = serde_json::to_string_pretty(scene).map_err(|e| e.to_string())?;
        std::fs::write(path, json + "\n").map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// Exclusive: projection spawns and despawns entities and reads assets directly.
pub fn sync(world: &mut World) {
    world.resource_scope(|world, mut live: Mut<LiveScene>| {
        let live = &mut *live;
        live.events.drain();
        let effects = std::mem::take(&mut live.events.effects);
        if !effects.is_empty() {
            match apply_effects(world, &mut live.resident, &live.state, &effects) {
                Ok(false) => (),
                // Every projection settles again, even one with nothing left to load.
                Ok(true) => {
                    (live.pending, live.error, live.settle) = (true, None, SETTLE_FRAMES);
                    (live.pending_since, live.timed_out) = (Some(std::time::Instant::now()), false);
                }
                Err(e) => {
                    // A failed spawn can leave later roots missing. Wait for an edit before retrying.
                    live.events.rebuild_on_edit = true;
                    live.error = Some(e.to_string());
                }
            }
        }
        if live.pending {
            match apply_ready_gltfs(world) {
                Ok(done) => live.pending = !done,
                // The failed placement stops being pending; keep polling so the others still finish.
                Err(e) => {
                    live.events.rebuild_on_edit = true;
                    live.error = Some(e.to_string());
                }
            }
            if live.pending && !live.timed_out && live.pending_since.is_some_and(|t| t.elapsed() > READY_TIMEOUT) {
                live.timed_out = true;
                live.events.rebuild_on_edit = true;
                // An asset error already reported for this projection is the more useful message.
                live.error.get_or_insert_with(|| format!("some glTF placements were not ready after {} s (missing sourceNode?)", READY_TIMEOUT.as_secs()));
            }
        }
        // T-066: sprites follow the orbit view between projections (cheap: only sprites the camera turned are touched).
        face_sprites(world, &live.state.active_camera);
        // Done (or failed): every placement is posed and materialised; the loader goes after the settle frames.
        let waiting = live.pending && !live.timed_out;
        if waiting {
            live.settle = SETTLE_FRAMES;
        } else {
            live.settle = live.settle.saturating_sub(1);
        }
        if live.is_loading() {
            if waiting || live.settle > 0 {
                let progress = if waiting { 0.0 } else { 1.0 - (live.settle as f32 / SETTLE_FRAMES as f32) };
                live.set_status(OperationKind::SceneLoad, OperationStatus::InProgress { progress });
            } else if let Some(msg) = &live.error {
                live.set_status(OperationKind::SceneLoad, OperationStatus::Failed { message: msg.clone() });
            } else {
                live.finish_loading();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ragatta_core::{RenderPassMode, load_scene_file};

    const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/schemas/scene-manifest.example.json");

    fn loaded() -> LiveScene {
        let mut live = LiveScene::new(AppState::default());
        live.dispatch(Diff::LoadScene { scene: load_scene_file(Path::new(EXAMPLE)).unwrap() }).unwrap();
        live
    }

    #[test]
    fn projection_preserves_roots_and_recovers_from_a_lagged_burst() {
        use ragatta_runtime::live::Placed;
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<StandardMaterial>>();
        let mut live = LiveScene::new(AppState::default());
        let scene = serde_json::from_value(serde_json::json!({"schemaVersion":1,"id":"s","name":"s",
            "placements":{"p":{"id":"p","assetId":"missing"}}}))
        .unwrap();
        live.dispatch(Diff::LoadScene { scene }).unwrap();
        world.insert_resource(live);
        sync(&mut world);
        let root = |world: &mut World| world.query_filtered::<Entity, With<Placed>>().single(world).unwrap();
        let original = root(&mut world);
        let mut live = world.resource_mut::<LiveScene>();
        let state = live.state.clone();
        let mut rx = live.subscribe();
        live.restart_projection();
        sync(&mut world);
        let first = root(&mut world);
        assert_ne!(first, original);
        assert_eq!(world.resource::<LiveScene>().state, state);
        assert!(rx.try_recv().is_err());
        let mut live = world.resource_mut::<LiveScene>();
        live.dispatch(Diff::SetRenderPass { pass: RenderPassMode::Depth }).unwrap();
        assert!(live.dispatch(Diff::Batch { diffs: vec![] }).is_err());
        sync(&mut world);
        assert_eq!(root(&mut world), first);
        let mut live = world.resource_mut::<LiveScene>();
        live.dispatch(Diff::SetVisible { scene_id: "s".into(), placement_id: "p".into(), visible: false }).unwrap();
        for _ in 0..260 {
            live.announce_saved("s".into(), None);
        }
        sync(&mut world);
        assert_eq!(world.query::<&Placed>().iter(&world).count(), 0);
    }

    #[test]
    fn fixing_one_bad_box_restores_later_roots_after_either_projection_fails() {
        use serde_json::json;
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<StandardMaterial>>();
        let mut live = LiveScene::new(AppState::default());
        let asset = serde_json::from_value(json!({"id":"box","name":"box","sourceUri":"builtin:box"})).unwrap();
        live.dispatch(Diff::ImportAsset { asset }).unwrap();
        let scene = serde_json::from_value(json!({"schemaVersion":1,"id":"s","name":"s","placements":{
            "a":{"id":"a","assetId":"box"},"b":{"id":"b","assetId":"box"}
        }}))
        .unwrap();
        live.dispatch(Diff::LoadScene { scene }).unwrap();
        world.insert_resource(live);
        let tint =
            |id: &str, value: &str| Diff::SetMaterialOverride { scene_id: "s".into(), placement_id: id.into(), slot: "color".into(), value: value.into() };
        for color in ["#112233", "#334455"] {
            world.resource_mut::<LiveScene>().dispatch(Diff::Batch { diffs: vec![tint("a", "texture.png"), tint("b", color)] }).unwrap();
            sync(&mut world);
            assert!(world.resource::<LiveScene>().error.is_some());
            sync(&mut world);
            assert!(world.resource::<LiveScene>().events.rebuild_on_edit);
            world.resource_mut::<LiveScene>().dispatch(tint("a", "#ffffff")).unwrap();
            sync(&mut world);
            assert!(world.resource::<LiveScene>().error.is_none());
            assert_eq!(world.query::<&ragatta_runtime::live::Placed>().iter(&world).count(), 2);
        }
    }

    #[test]
    fn navigation_is_committed_once_before_the_next_edit_and_undo_walks_back() {
        let mut live = loaded();
        let start = live.state.active_camera.clone();
        live.state.active_camera.pos[0] += 1.0; // two frames of navigation, no dispatch
        live.state.active_camera.pos[0] += 1.0;
        let moved = live.state.active_camera.clone();
        live.dispatch(Diff::SetRenderPass { pass: RenderPassMode::Depth }).unwrap();
        assert_eq!((live.state.render_pass, &live.state.active_camera), (RenderPassMode::Depth, &moved));
        live.dispatch(Diff::Undo).unwrap();
        assert_eq!((live.state.render_pass, &live.state.active_camera), (RenderPassMode::CelOutline, &moved), "undo the edit first");
        live.dispatch(Diff::Undo).unwrap();
        assert_eq!(live.state.active_camera, start, "then the navigation, as one step");
        live.dispatch(Diff::Redo).unwrap();
        assert_eq!(live.state.active_camera, moved);
    }

    #[test]
    fn only_scene_loads_raise_the_loader() {
        let mut live = loaded();
        assert!(live.is_loading(), "a load shows the loader until sync finishes it");
        live.finish_loading(); // as sync does once the projection is done
        live.dispatch(Diff::SetRenderPass { pass: RenderPassMode::Depth }).unwrap();
        assert!(!live.is_loading(), "ordinary edits re-project without the loader");
        let mut bad = load_scene_file(Path::new(EXAMPLE)).unwrap();
        bad.cuts[0].start.camera.focal_length_mm = -1.0;
        assert!(live.dispatch(Diff::LoadScene { scene: bad }).is_err());
        assert!(!live.is_loading(), "a rejected load does not block the UI");
    }

    #[test]
    fn a_rejected_edit_reports_and_keeps_the_state() {
        let mut live = loaded();
        let before = live.state.clone();
        let mut bad = live.state.active_camera.clone();
        bad.focal_length_mm = -1.0;
        assert!(live.dispatch(Diff::SetActiveCamera { camera: bad }).is_err());
        assert_eq!(live.state, before);
    }

    #[test]
    fn save_writes_a_manifest_that_loads_back_identical() {
        let live = loaded();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        live.save(&path).unwrap();
        assert_eq!(&load_scene_file(&path).unwrap(), live.state.active_scene().unwrap());
        assert!(LiveScene::new(AppState::default()).save(&path).is_err(), "nothing to save without a scene");
    }
}
