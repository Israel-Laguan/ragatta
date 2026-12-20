//! Lock-free `AtomicU64` heartbeat + OS-thread watchdog (> 2.5 s stall triggers recovery).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const DEFAULT_STALL: Duration = Duration::from_millis(2500);

/// Cheap clonable handle the frame loop beats every tick.
#[derive(Clone)]
pub struct Heartbeat {
    epoch: Instant,
    last_ms: Arc<AtomicU64>,
    grace_ms: Arc<AtomicU64>,
}

impl Heartbeat {
    pub fn new() -> Self {
        Self { epoch: Instant::now(), last_ms: Arc::default(), grace_ms: Arc::default() }
    }

    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    pub fn beat(&self) {
        self.beat_with_grace(Duration::ZERO);
    }

    /// Extend only this frame. A normal beat immediately restores the standard timeout.
    pub fn beat_with_grace(&self, extra: Duration) {
        self.last_ms.store(self.now_ms(), Ordering::Release);
        self.grace_ms.store(extra.as_millis() as u64, Ordering::Release);
    }

    pub fn since_last(&self) -> Duration {
        Duration::from_millis(self.now_ms().saturating_sub(self.last_ms.load(Ordering::Acquire)))
    }
}

impl Default for Heartbeat {
    fn default() -> Self {
        Self::new()
    }
}

/// Calls `on_stall` once per stall (re-arms after the next beat). Stops when dropped.
pub struct Watchdog {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Watchdog {
    pub fn spawn(hb: Heartbeat, timeout: Duration, mut on_stall: impl FnMut(Duration) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let poll = (timeout / 10).max(Duration::from_millis(1));
        let handle = std::thread::Builder::new()
            .name("ragatta-watchdog".into())
            .spawn(move || {
                let mut fired = None;
                while !s.load(Ordering::Relaxed) {
                    std::thread::park_timeout(poll);
                    if s.load(Ordering::Relaxed) {
                        break;
                    }
                    let grace = Duration::from_millis(hb.grace_ms.load(Ordering::Acquire));
                    let beat = hb.last_ms.load(Ordering::Acquire);
                    let since = Duration::from_millis(hb.now_ms().saturating_sub(beat));
                    if since > timeout.saturating_add(grace) && fired != Some(beat) {
                        fired = Some(beat);
                        on_stall(since);
                    }
                }
            })
            .expect("spawn watchdog thread");
        Self { stop, handle: Some(handle) }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn counting(hb: &Heartbeat, timeout_ms: u64) -> (Watchdog, Arc<AtomicUsize>) {
        let n = Arc::new(AtomicUsize::new(0));
        let c = n.clone();
        let w = Watchdog::spawn(hb.clone(), Duration::from_millis(timeout_ms), move |_| {
            c.fetch_add(1, Ordering::SeqCst);
        });
        (w, n)
    }

    #[test]
    fn quiet_while_beating() {
        let hb = Heartbeat::new();
        hb.beat();
        let (_w, n) = counting(&hb, 50);
        for _ in 0..20 {
            hb.beat();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(n.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn fires_once_per_stall_and_rearms() {
        let hb = Heartbeat::new();
        hb.beat();
        let (_w, n) = counting(&hb, 20);
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(n.load(Ordering::SeqCst), 1, "one call per stall");
        hb.beat();
        std::thread::sleep(Duration::from_millis(10));
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(n.load(Ordering::SeqCst), 2, "re-armed after a beat");
    }
}
