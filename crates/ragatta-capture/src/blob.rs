//! Content-addressed SHA-256 blob store for imported glTF/GLB files.
//! Adapted from Create3D `c3d-asset-db` `BlobStore`/`ContentHash` (MIT OR Apache-2.0,
//! Create3D Contributors): BLAKE3 swapped for SHA-256, layout `<root>/<hh>/<hash>` kept.

use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Clone)]
pub struct BlobStore {
    root: PathBuf,
}

impl BlobStore {
    pub fn open(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root)?;
        Ok(Self { root: root.canonicalize()? })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Store bytes when absent; returns `(hash, path)`.
    pub fn put_bytes(&self, bytes: &[u8], ext: &str) -> io::Result<(String, PathBuf)> {
        let hash = sha256_hex(bytes);
        let path = self.path_for(&hash, ext);
        if !fs::read(&path).is_ok_and(|old| old == bytes) {
            fs::create_dir_all(path.parent().expect("blob path has a parent"))?;
            let tmp = path.with_extension("tmp");
            fs::write(&tmp, bytes)?;
            fs::rename(&tmp, &path)?;
        }
        Ok((hash, path))
    }

    pub fn path_for(&self, hash: &str, ext: &str) -> PathBuf {
        self.root.join(&hash[..2]).join(format!("{hash}.{ext}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_is_content_addressed_and_idempotent() {
        let d = tempfile::tempdir().unwrap();
        let store = BlobStore::open(d.path()).unwrap();
        let (h1, p1) = store.put_bytes(b"mesh-data", "glb").unwrap();
        let (h2, p2) = store.put_bytes(b"mesh-data", "glb").unwrap();
        assert_eq!((&h1, &p1), (&h2, &p2));
        assert_eq!(h1, sha256_hex(b"mesh-data"));
        assert_eq!(fs::read(p1).unwrap(), b"mesh-data");
    }
}
