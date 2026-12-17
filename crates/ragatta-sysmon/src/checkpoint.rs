//! Crash-safe checkpoint writes: tmp file -> fsync -> rename -> fsync(dir).

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_stamped(path, bytes).map(|_| ())
}

/// Like `write_atomic`, and returns the mtime of the file it wrote, read from the temp file before the rename (a rename
/// keeps it), so the caller never stats a file another writer may already have replaced.
pub fn write_atomic_stamped(path: &Path, bytes: &[u8]) -> io::Result<SystemTime> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    // Unique per write, so two threads writing the same path never share (or delete) a temp file.
    let tmp = dir.join(format!(".{}.tmp-{}-{}", name.to_string_lossy(), std::process::id(), WRITES.fetch_add(1, Ordering::Relaxed)));
    let result = (|| {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        let stamp = f.metadata()?.modified()?;
        fs::rename(&tmp, path)?;
        File::open(dir)?.sync_all()?;
        Ok(stamp)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_atomically_without_leftovers() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("checkpoint.json");
        write_atomic(&p, b"{\"v\":1}").unwrap();
        write_atomic(&p, b"{\"v\":2}").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"{\"v\":2}");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1, "no tmp files left");
    }

    #[test]
    fn stamped_write_returns_the_mtime_of_the_file_it_wrote() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c.json");
        let stamp = write_atomic_stamped(&p, b"{}").unwrap();
        assert_eq!(fs::metadata(&p).unwrap().modified().unwrap(), stamp);
    }

    #[test]
    fn concurrent_writers_to_one_path_do_not_collide() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c.json");
        std::thread::scope(|t| {
            for i in 0..8 {
                let p = &p;
                t.spawn(move || {
                    for _ in 0..20 {
                        write_atomic(p, format!("{{\"v\":{i}}}").as_bytes()).unwrap();
                    }
                });
            }
        });
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1, "no temp files left");
    }

    #[test]
    fn missing_dir_errors_and_cleans_up() {
        let d = tempfile::tempdir().unwrap();
        assert!(write_atomic(&d.path().join("nope/x.json"), b"x").is_err());
    }
}
