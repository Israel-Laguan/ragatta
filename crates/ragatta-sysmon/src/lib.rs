//! Linux-native resource governance: a dedicated OS thread samples `/proc/meminfo`,
//! `/proc/self/statm`, PSI (`/proc/pressure/*`) and DRM sysfs VRAM at 2 Hz.
//! Missing sources (PSI disabled, iGPU without VRAM counters) degrade to 0 / `None`.

pub mod checkpoint;
pub mod watchdog;

use ragatta_core::ResourceSnapshot;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// `(MemTotal, MemAvailable)` in kB.
pub fn parse_meminfo(text: &str) -> Option<(u64, u64)> {
    let field = |name: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(name)?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok())
    };
    Some((field("MemTotal:")?, field("MemAvailable:")?))
}

/// Resident set size in bytes from `/proc/self/statm` (2nd field, in pages).
// shortcut: assumes 4 KiB pages (true on x86_64); read AT_PAGESZ via libc if we target 16K/64K-page arm64.
pub fn parse_statm_rss(text: &str) -> Option<u64> {
    Some(text.split_whitespace().nth(1)?.parse::<u64>().ok()? * 4096)
}

/// `(some avg10, full avg10)` from a `/proc/pressure/<res>` file. `cpu` may lack a `full` line.
pub fn parse_psi(text: &str) -> (f32, f32) {
    let avg10 = |kind: &str| {
        text.lines()
            .find(|l| l.starts_with(kind))
            .and_then(|l| l.split_whitespace().find_map(|kv| kv.strip_prefix("avg10=")?.parse().ok()))
            .unwrap_or(0.0)
    };
    (avg10("some"), avg10("full"))
}

/// Sum of `mem_info_vram_used` / `mem_info_vram_total` (bytes) across DRM cards, if any driver exposes them.
pub fn read_vram(drm_root: &Path) -> (Option<u64>, Option<u64>) {
    let (mut used, mut total) = (None::<u64>, None::<u64>);
    let Ok(entries) = fs::read_dir(drm_root) else { return (None, None) };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let read = |f: &str| fs::read_to_string(e.path().join("device").join(f)).ok()?.trim().parse::<u64>().ok();
        if let (Some(u), Some(t)) = (read("mem_info_vram_used"), read("mem_info_vram_total")) {
            used = Some(used.unwrap_or(0) + u);
            total = Some(total.unwrap_or(0) + t);
        }
    }
    (used, total)
}

/// One synchronous sample of the live system.
pub fn sample() -> ResourceSnapshot {
    let read = |p: &str| fs::read_to_string(p).unwrap_or_default();
    let (total_kb, avail_kb) = parse_meminfo(&read("/proc/meminfo")).unwrap_or((0, 0));
    let (mem_some, mem_full) = parse_psi(&read("/proc/pressure/memory"));
    let (cpu_some, _) = parse_psi(&read("/proc/pressure/cpu"));
    let (vram_used, vram_total) = read_vram(Path::new("/sys/class/drm"));
    let mb = |b: u64| b / (1024 * 1024);
    let mut s = ResourceSnapshot {
        ram_total_mb: total_kb / 1024,
        ram_available_mb: avail_kb / 1024,
        rss_mb: parse_statm_rss(&read("/proc/self/statm")).map(mb).unwrap_or(0),
        psi_memory_some_avg10: mem_some,
        psi_memory_full_avg10: mem_full,
        psi_cpu_some_avg10: cpu_some,
        vram_used_mb: vram_used.map(mb),
        vram_total_mb: vram_total.map(mb),
        ..Default::default()
    };
    s.pressure_level = s.classify();
    s
}

/// Background sampler thread. Stops when dropped.
pub struct Monitor {
    latest: Arc<Mutex<ResourceSnapshot>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Monitor {
    pub fn spawn(interval: Duration) -> Self {
        let latest = Arc::new(Mutex::new(sample()));
        let stop = Arc::new(AtomicBool::new(false));
        let (l, s) = (latest.clone(), stop.clone());
        let handle = std::thread::Builder::new()
            .name("ragatta-sysmon".into())
            .spawn(move || {
                while !s.load(Ordering::Relaxed) {
                    std::thread::park_timeout(interval);
                    *l.lock().unwrap() = sample();
                }
            })
            .expect("spawn sysmon thread");
        Self { latest, stop, handle: Some(handle) }
    }

    /// 2 Hz, per docs/architecture.md §5.
    pub fn spawn_default() -> Self {
        Self::spawn(Duration::from_millis(500))
    }

    pub fn latest(&self) -> ResourceSnapshot {
        self.latest.lock().unwrap().clone()
    }
}

impl Drop for Monitor {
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
    use ragatta_core::PressureLevel;

    #[test]
    fn parses_meminfo() {
        let t = "MemTotal:       16000000 kB\nMemFree:  100 kB\nMemAvailable:    4000000 kB\n";
        assert_eq!(parse_meminfo(t), Some((16_000_000, 4_000_000)));
        assert_eq!(parse_meminfo("garbage"), None);
    }

    #[test]
    fn parses_statm() {
        assert_eq!(parse_statm_rss("12345 2000 300 1 0 500 0\n"), Some(2000 * 4096));
        assert_eq!(parse_statm_rss(""), None);
    }

    #[test]
    fn parses_psi() {
        let t = "some avg10=12.50 avg60=3.00 avg300=1.00 total=100\nfull avg10=4.25 avg60=0.00 avg300=0.00 total=5\n";
        assert_eq!(parse_psi(t), (12.5, 4.25));
        assert_eq!(parse_psi("some avg10=1.00 avg60=0 avg300=0 total=1\n"), (1.0, 0.0));
        assert_eq!(parse_psi(""), (0.0, 0.0));
    }

    #[test]
    fn reads_vram_from_fake_sysfs() {
        let d = tempfile::tempdir().unwrap();
        let dev = d.path().join("card1/device");
        fs::create_dir_all(&dev).unwrap();
        fs::create_dir_all(d.path().join("card1-DP-1")).unwrap();
        fs::write(dev.join("mem_info_vram_used"), "1048576\n").unwrap();
        fs::write(dev.join("mem_info_vram_total"), "8388608\n").unwrap();
        assert_eq!(read_vram(d.path()), (Some(1_048_576), Some(8_388_608)));
        assert_eq!(read_vram(&d.path().join("missing")), (None, None));
    }

    #[test]
    fn live_sample_is_sane() {
        let s = sample();
        assert!(s.ram_total_mb > 0 && s.ram_available_mb <= s.ram_total_mb);
        assert!(s.rss_mb > 0);
        assert_eq!(s.pressure_level, s.classify());
    }

    #[test]
    fn monitor_publishes_and_stops() {
        let m = Monitor::spawn(Duration::from_millis(10));
        std::thread::sleep(Duration::from_millis(30));
        assert!(m.latest().ram_total_mb > 0);
        assert!(m.latest().pressure_level <= PressureLevel::Emergency);
        drop(m); // must join promptly
    }
}
