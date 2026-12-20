//! The single pipe every frontend (GUI, CLI, MCP/REST) uses to mutate `AppState`:
//! `ResourcePolicy::can_accept_diff()` -> `History`/`reconcile()` -> broadcast `BusEvent`.

use ragatta_core::{AppState, Diff, History, ReconcileError, ResourceBlockReason, ResourcePolicy, ResourceSnapshot, SideEffect, UndoWatch};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::Mutex;
use tokio::sync::broadcast;

pub type EventReceiver = broadcast::Receiver<BusEvent>;
pub use broadcast::error::TryRecvError as EventRecvError;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum BusEvent {
    Applied {
        op: String,
        effects: Vec<SideEffect>,
    },
    Rejected {
        op: String,
        error: DispatchError,
    },
    /// A session file changed outside and was applied as one `LoadScene` (that Diff has its own `Applied`).
    SessionReloaded {
        path: String,
    },
    /// The active scene was written to its session file (autosave or explicit save). `conflict` is where the outside
    /// version it replaced was kept.
    SavedTo {
        path: String,
        conflict: Option<String>,
    },
}

#[derive(Debug, Clone, thiserror::Error, Serialize, PartialEq)]
#[serde(tag = "kind", content = "detail", rename_all = "camelCase")]
pub enum DispatchError {
    #[error("blocked by resource policy: {0}")]
    Blocked(ResourceBlockReason),
    #[error(transparent)]
    Rejected(#[from] ReconcileError),
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LogEntry {
    pub seq: u64,
    pub level: &'static str,
    pub message: String,
    pub fields: serde_json::Value,
}

/// Bounded structured log; oldest entries are dropped first.
pub struct RingLog {
    cap: usize,
    inner: Mutex<(u64, VecDeque<LogEntry>)>,
}

impl RingLog {
    pub fn new(cap: usize) -> Self {
        Self { cap: cap.max(1), inner: Mutex::new((0, VecDeque::new())) }
    }

    pub fn push(&self, level: &'static str, message: impl Into<String>, fields: serde_json::Value) {
        let mut g = self.inner.lock().unwrap();
        g.0 += 1;
        let seq = g.0;
        if g.1.len() == self.cap {
            g.1.pop_front();
        }
        g.1.push_back(LogEntry { seq, level, message: message.into(), fields });
    }

    pub fn snapshot(&self) -> Vec<LogEntry> {
        self.inner.lock().unwrap().1.iter().cloned().collect()
    }
}

fn op_name(diff: &Diff) -> String {
    serde_json::to_value(diff).ok().and_then(|v| v["op"].as_str().map(str::to_owned)).unwrap_or_default()
}

type Prepare = Box<dyn Fn(&mut AppState) -> Result<(), ReconcileError> + Send + Sync>;

pub struct DiffBus {
    prepare: Option<Prepare>,
    inner: Mutex<(AppState, History)>,
    events: broadcast::Sender<BusEvent>,
    pub log: RingLog,
}

impl DiffBus {
    pub fn new(state: AppState) -> Self {
        Self { prepare: None, inner: Mutex::new((state, History::default())), events: broadcast::channel(256).0, log: RingLog::new(1024) }
    }

    pub fn with_preparer(mut self, prepare: impl Fn(&mut AppState) -> Result<(), ReconcileError> + Send + Sync + 'static) -> Self {
        self.prepare = Some(Box::new(prepare));
        self
    }

    pub fn state(&self) -> AppState {
        self.inner.lock().unwrap().0.clone()
    }

    pub fn subscribe(&self) -> EventReceiver {
        self.events.subscribe()
    }

    /// Watches undo of the latest change. Call while holding exclusive access to scene mutations.
    pub fn watch_undo(&self) -> Option<UndoWatch> {
        self.inner.lock().unwrap().1.watch_undo()
    }

    /// The active scene was written to its session file. Only the session layer calls this; `Applied` and `Rejected` come
    /// from `dispatch` alone, so a subscriber can trust them to mean a Diff ran.
    pub fn announce_saved(&self, path: String, conflict: Option<String>) {
        self.send(BusEvent::SavedTo { path, conflict });
    }

    /// A session file changed outside and was applied (that `LoadScene` has its own `Applied`).
    pub fn announce_reloaded(&self, path: String) {
        self.send(BusEvent::SessionReloaded { path });
    }

    fn send(&self, event: BusEvent) {
        let _ = self.events.send(event); // no subscribers is fine
    }

    /// Guarded, synchronous, serialized mutation. Returns the side effects for projections.
    pub fn dispatch(&self, diff: Diff, snapshot: &ResourceSnapshot) -> Result<Vec<SideEffect>, DispatchError> {
        self.dispatch_with(|_| Ok(diff), snapshot)
    }

    /// Like `dispatch`, but builds the Diff from the current state under the same lock,
    /// so a read-modify-write (for example a full member list) cannot interleave with another writer.
    pub fn dispatch_with(
        &self,
        build: impl FnOnce(&AppState) -> Result<Diff, ReconcileError>,
        snapshot: &ResourceSnapshot,
    ) -> Result<Vec<SideEffect>, DispatchError> {
        self.run(build, snapshot, |_, effects| effects)
    }

    /// Snapshot of exactly this commit, without a second read racing another writer.
    pub fn dispatch_state(&self, diff: Diff, snapshot: &ResourceSnapshot) -> Result<AppState, DispatchError> {
        self.run(|_| Ok(diff), snapshot, |state, _| state.clone())
    }

    fn run<T>(
        &self,
        build: impl FnOnce(&AppState) -> Result<Diff, ReconcileError>,
        snapshot: &ResourceSnapshot,
        reply: impl FnOnce(&AppState, Vec<SideEffect>) -> T,
    ) -> Result<T, DispatchError> {
        let mut g = self.inner.lock().unwrap();
        let built = build(&g.0);
        let op = built.as_ref().map_or_else(|_| "build".to_owned(), op_name);
        // A builder failure takes the same log + Rejected path as any other rejection.
        let result = built.map_err(DispatchError::Rejected).and_then(|diff| {
            ResourcePolicy::can_accept_diff(&g.0, &diff, snapshot).map_err(DispatchError::Blocked)?;
            let (state, history) = &mut *g;
            let refresh = diff.changes_character_geometry();
            history.apply_checked(state, diff, |next| {
                if refresh && let Some(prepare) = &self.prepare {
                    prepare(next)?;
                    ResourcePolicy::check_compiled(state, next, snapshot).map_err(DispatchError::Blocked)?;
                }
                Ok(())
            })
        });
        let (event, reply) = match result {
            Ok((next, effects)) => {
                g.0 = next;
                self.log.push("info", "diff applied", serde_json::json!({ "op": op, "effects": effects.len() }));
                (BusEvent::Applied { op, effects: effects.clone() }, Ok(reply(&g.0, effects)))
            }
            Err(error) => {
                self.log.push("warn", "diff rejected", serde_json::json!({ "op": op, "error": error.to_string() }));
                (BusEvent::Rejected { op, error: error.clone() }, Err(error))
            }
        };
        drop(g);
        self.send(event);
        reply
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ragatta_core::{CameraDef, PressureLevel, RenderPassMode};

    #[test]
    fn dispatch_applies_logs_and_broadcasts() {
        let bus = DiffBus::new(AppState::default());
        let mut rx = bus.subscribe();
        let snap = ResourceSnapshot::default();
        bus.dispatch(Diff::SetRenderPass { pass: RenderPassMode::SemanticMask }, &snap).unwrap();
        assert_eq!(bus.state().render_pass, RenderPassMode::SemanticMask);
        assert!(matches!(rx.try_recv().unwrap(), BusEvent::Applied { op, .. } if op == "setRenderPass"));
        bus.dispatch(Diff::Undo, &snap).unwrap();
        assert_eq!(bus.state().render_pass, RenderPassMode::PbrLit);

        let bad = CameraDef { focal_length_mm: -1.0, ..Default::default() };
        assert!(matches!(bus.dispatch(Diff::SetActiveCamera { camera: bad }, &snap), Err(DispatchError::Rejected(_))));
        assert!(matches!(rx.try_recv().unwrap(), BusEvent::Applied { .. }));
        assert!(matches!(rx.try_recv().unwrap(), BusEvent::Rejected { .. }));
        assert_eq!(bus.log.snapshot().len(), 3);
    }

    #[test]
    fn session_events_are_broadcast_and_serialize_camel_case() {
        let bus = DiffBus::new(AppState::default());
        let mut rx = bus.subscribe();
        bus.announce_saved("s/a.json".into(), None);
        bus.announce_reloaded("s/a.json".into());
        let saved = rx.try_recv().unwrap();
        assert_eq!(serde_json::to_value(&saved).unwrap(), serde_json::json!({ "event": "savedTo", "path": "s/a.json", "conflict": null }));
        assert_eq!(serde_json::to_value(rx.try_recv().unwrap()).unwrap()["event"], "sessionReloaded");
        assert!(bus.log.snapshot().is_empty(), "events are not Diffs: nothing in the diff log");
    }

    #[test]
    fn policy_blocks_before_reconcile() {
        let bus = DiffBus::new(AppState::default());
        let snap = ResourceSnapshot { pressure_level: PressureLevel::Emergency, ..Default::default() };
        let asset = serde_json::from_value(serde_json::json!({ "id": "A", "name": "a", "sourceUri": "builtin:room" })).unwrap();
        let err = bus.dispatch(Diff::ImportAsset { asset }, &snap).unwrap_err();
        assert_eq!(err, DispatchError::Blocked(ResourceBlockReason::EmergencyFreeze));
        assert!(bus.state().library.is_empty());
    }

    #[test]
    fn policy_sees_inside_a_batch() {
        let bus = DiffBus::new(AppState::default());
        let snap = ResourceSnapshot { pressure_level: PressureLevel::Emergency, ..Default::default() };
        let asset = serde_json::from_value(serde_json::json!({ "id": "A", "name": "a", "sourceUri": "builtin:room" })).unwrap();
        let err = bus.dispatch(Diff::Batch { diffs: vec![Diff::ImportAsset { asset }] }, &snap).unwrap_err();
        assert_eq!(err, DispatchError::Blocked(ResourceBlockReason::EmergencyFreeze));
        assert!(bus.state().library.is_empty());
    }

    #[test]
    fn ring_log_is_bounded() {
        let log = RingLog::new(2);
        for i in 0..5 {
            log.push("info", format!("m{i}"), serde_json::Value::Null);
        }
        let s = log.snapshot();
        assert_eq!(s.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![4, 5]);
    }

    #[test]
    fn builder_errors_are_logged_and_broadcast_as_rejections() {
        let bus = DiffBus::new(AppState::default());
        let mut rx = bus.subscribe();
        let r = bus.dispatch_with(|_| Err(ragatta_core::ReconcileError::NoActiveScene), &ResourceSnapshot::default());
        assert!(matches!(r, Err(DispatchError::Rejected(_))));
        assert!(matches!(rx.try_recv().unwrap(), BusEvent::Rejected { .. }));
        assert_eq!(bus.log.snapshot().len(), 1);
    }
}
