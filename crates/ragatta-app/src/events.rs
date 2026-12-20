//! One broadcast subscription shared by viewport, shell and dock. Each reader tracks its last refresh.
use ragatta_bus::{BusEvent, EventReceiver, EventRecvError};
use ragatta_core::SideEffect;

pub(crate) struct Events {
    rx: EventReceiver,
    pub revision: u64,
    pub camera: u64,
    pub notice: Option<String>,
    pub rebuild_on_edit: bool,
    pub effects: Vec<SideEffect>,
}

impl Events {
    pub fn new(rx: EventReceiver) -> Self {
        Self { rx, revision: 1, camera: 1, notice: None, rebuild_on_edit: false, effects: vec![SideEffect::RebuildProjection] }
    }

    pub fn drain(&mut self) -> u64 {
        let mut changed = false;
        let mut camera = false;
        loop {
            match self.rx.try_recv() {
                Ok(BusEvent::Applied { effects, .. }) => {
                    changed = true;
                    camera |= effects.contains(&SideEffect::SyncCamera) || effects.contains(&SideEffect::RebuildProjection);
                    self.effects.extend(effects);
                }
                Ok(BusEvent::Rejected { error, .. }) => self.notice = Some(format!("Error: {error}")),
                Ok(BusEvent::SavedTo { path, conflict }) => {
                    let kept = conflict.map(|p| format!(", outside version kept at {p}")).unwrap_or_default();
                    self.notice = Some(format!("Saved {path}{kept}"));
                }
                Ok(BusEvent::SessionReloaded { path }) => self.notice = Some(format!("Reloaded {path}")),
                Err(EventRecvError::Lagged(_)) => {
                    changed = true;
                    camera = true;
                    self.effects = vec![SideEffect::RebuildProjection];
                }
                Err(EventRecvError::Empty | EventRecvError::Closed) => break,
            }
        }
        if changed && std::mem::take(&mut self.rebuild_on_edit) {
            self.effects = vec![SideEffect::RebuildProjection];
        }
        self.revision += u64::from(changed);
        self.camera += u64::from(camera);
        self.revision
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ragatta_bus::DiffBus;
    use ragatta_core::{Diff, RenderPassMode};

    #[test]
    fn burst_refreshes_once_and_lag_requests_a_rebuild() {
        let bus = DiffBus::new(Default::default());
        let mut events = Events::new(bus.subscribe());
        for count in [16, 300] {
            events.effects.clear();
            let before = events.revision;
            for _ in 0..count {
                bus.dispatch(Diff::SetRenderPass { pass: RenderPassMode::Depth }, &Default::default()).unwrap();
            }
            assert_eq!(events.drain(), before + 1);
            assert_eq!(events.drain(), before + 1);
            assert_eq!(events.effects.contains(&SideEffect::RebuildProjection), count > 256);
        }
        events.effects.clear();
        let before = events.revision;
        assert!(bus.dispatch(Diff::Batch { diffs: vec![] }, &Default::default()).is_err());
        assert_eq!(events.drain(), before);
        assert!(events.effects.is_empty());
        assert!(events.notice.take().unwrap().contains("Error"));
        bus.announce_saved("file".into(), Some("copy".into()));
        events.drain();
        assert!(events.notice.take().unwrap().contains("copy"));
        bus.announce_reloaded("file".into());
        events.drain();
        assert_eq!(events.notice.as_deref(), Some("Reloaded file"));
    }
}
