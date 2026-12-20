//! The watchdog only sees immutable, successfully projected snapshots. No Bevy access or
//! UI-thread filesystem work is needed to write the checkpoint while the frame loop is stuck.
use super::CHECKPOINT;
use crate::viewport::LiveScene;
use bevy::prelude::*;
use bevy_egui::egui;
use ragatta_core::{AppState, OperationKind};
use ragatta_sysmon::{
    Monitor,
    checkpoint::write_atomic,
    watchdog::{DEFAULT_STALL, Heartbeat, Watchdog},
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

const BUSY_FRAME: Duration = Duration::from_secs(10);

#[derive(Resource)]
pub struct Recovery {
    _watchdog: Watchdog,
    monitor: Monitor,
    heartbeat: Heartbeat,
    good: Arc<Mutex<Option<Arc<AppState>>>>,
    revision: u64,
    rx: Mutex<mpsc::Receiver<String>>,
    notice: Option<String>,
}

impl Default for Recovery {
    fn default() -> Self {
        Self::spawn(CHECKPOINT.into(), DEFAULT_STALL)
    }
}

impl Recovery {
    pub(crate) fn spawn(path: PathBuf, timeout: Duration) -> Self {
        let monitor = Monitor::spawn_default();
        let heartbeat = Heartbeat::new();
        heartbeat.beat_with_grace(BUSY_FRAME - DEFAULT_STALL);
        let good: Arc<Mutex<Option<Arc<AppState>>>> = Arc::default();
        let latest = good.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let watchdog = Watchdog::spawn(heartbeat.clone(), timeout, move |elapsed| {
            let state = latest.lock().unwrap().clone();
            let result = match state {
                None => "No settled projection yet. Checkpoint unchanged.".into(),
                Some(state) => {
                    let write = || -> std::io::Result<()> {
                        let bytes = serde_json::to_vec(&*state)?;
                        if let Some(dir) = path.parent() {
                            std::fs::create_dir_all(dir)?;
                        }
                        write_atomic(&path, &bytes)
                    };
                    match write() {
                        Ok(()) => format!("Checkpoint saved to {}", path.display()),
                        Err(e) => format!("Checkpoint failed: {e}"),
                    }
                }
            };
            let _ = tx.try_send(format!("UI stalled for at least {:.1} s. {result}", elapsed.as_secs_f32()));
        });
        Self { _watchdog: watchdog, monitor, heartbeat, good, revision: 0, rx: Mutex::new(rx), notice: None }
    }

    pub(crate) fn beat(&self, live: &LiveScene) {
        if live.statuses.is_active(OperationKind::Capture) || live.is_loading() || live.settling() {
            self.heartbeat.beat_with_grace(BUSY_FRAME - DEFAULT_STALL);
        } else {
            self.heartbeat.beat();
        }
    }

    #[cfg(test)]
    pub(crate) fn stalled(&mut self) -> bool {
        self.rx.get_mut().unwrap().try_recv().is_ok()
    }

    pub fn overlay(&mut self, ctx: &egui::Context, live: &LiveScene) {
        self.beat(live);
        if let Ok(message) = self.rx.get_mut().unwrap().try_recv() {
            self.notice = Some(message);
        }
        if let Some(message) = &self.notice {
            let mut open = true;
            egui::Window::new("UI stall detected").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0., 0.]).show(ctx, |ui| {
                ui.label(message);
                ui.label("Use the Recovery menu to restart, reload or restore.");
                open = !ui.button("Dismiss").clicked();
            });
            if !open {
                self.notice = None;
            }
        }
    }
}

pub fn prepare(recovery: Res<Recovery>, mut live: ResMut<LiveScene>) {
    live.resources = recovery.monitor.latest();
    use ragatta_core::SideEffect::{LoadAsset, RebuildProjection, SyncPlacement};
    if live.events.effects.iter().any(|effect| matches!(effect, LoadAsset { .. } | RebuildProjection | SyncPlacement { .. })) {
        recovery.heartbeat.beat_with_grace(BUSY_FRAME - DEFAULT_STALL);
    }
}

pub fn publish(mut recovery: ResMut<Recovery>, live: Res<LiveScene>) {
    if !live.settling() && live.error.is_none() && recovery.revision != live.events.revision {
        let snapshot = Arc::new(live.state.clone());
        *recovery.good.lock().unwrap() = Some(snapshot);
        recovery.revision = live.events.revision;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use egui_kittest::{Harness, kittest::Queryable};
    use ragatta_core::{Diff, RenderPassMode};

    #[test]
    fn stall_saves_only_settled_state_and_overlay_dismisses() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/checkpoint.json");
        let mut world = World::new();
        world.insert_resource(LiveScene::new(AppState::default()));
        world.insert_resource(Recovery::spawn(path.clone(), Duration::from_millis(50)));
        for _ in 0..16 {
            crate::viewport::sync(&mut world);
        }
        world.run_system_once(publish).unwrap();
        let mut live = world.resource_mut::<LiveScene>();
        live.dispatch(Diff::SetRenderPass { pass: RenderPassMode::Depth }).unwrap();
        live.events.drain();
        live.error = Some("bad projection".into());
        world.run_system_once(publish).unwrap();
        let mut recovery = world.remove_resource::<Recovery>().unwrap();
        let live = world.remove_resource::<LiveScene>().unwrap();
        recovery.heartbeat.beat();
        let message = recovery.rx.get_mut().unwrap().recv_timeout(Duration::from_secs(2)).unwrap();
        recovery.notice = Some(message);
        let saved: AppState = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved, AppState::default());
        let mut h = Harness::builder().build_ui_state(|ui, r: &mut Recovery| r.overlay(ui.ctx(), &live), recovery);
        h.run();
        h.get_by_label_contains("Checkpoint saved");
        h.get_by_label("Dismiss").click();
        h.run();
        assert!(h.query_by_label("Dismiss").is_none());
    }

    #[test]
    fn checkpoint_io_failure_reaches_the_ui() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "old").unwrap();
        let mut r = Recovery::spawn(file.join("checkpoint.json"), Duration::from_millis(30));
        *r.good.lock().unwrap() = Some(Arc::default());
        r.heartbeat.beat();
        let message = r.rx.get_mut().unwrap().recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(message.contains("Checkpoint failed"), "{message}");
        assert_eq!(std::fs::read_to_string(file).unwrap(), "old");
    }
}
