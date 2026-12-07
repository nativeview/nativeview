//! Atomic filesystem-backed [`QueryPersister`] for native targets (zero external dependencies).

use core::sync::atomic::{AtomicU64, Ordering};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use nativeview_hash::xxh64;

use super::{PersistError, QueryPersister};

const FILE_KEY_SEED: u64 = 0x4E56_5150_4649_4C45; // "NVQPFILE"

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(1);

/// Atomic file-backed [`QueryPersister`] for native applications.
///
/// Each logical cache key is hashed via `xxh64` into `<hex>.nvqp` under `root_dir` (eliminating
/// path-traversal or platform filename issues) and written atomically via temp-file + `rename`.
#[derive(Debug, Clone)]
pub struct FilePersister {
    root_dir: PathBuf,
}

impl FilePersister {
    /// Creates a file persister storing snapshots under `root_dir`.
    pub fn new(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: root_dir.into(),
        }
    }

    /// Returns the directory where persisted snapshot files are stored.
    #[inline]
    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    /// Returns the resolved file path for `key`.
    pub fn path_for_key(&self, key: &str) -> PathBuf {
        let hash = xxh64(key.as_bytes(), FILE_KEY_SEED);
        self.root_dir.join(format!("{hash:016x}.nvqp"))
    }
}

impl QueryPersister for FilePersister {
    fn save(&self, key: &str, bytes: &[u8]) -> Result<(), PersistError> {
        fs::create_dir_all(&self.root_dir)
            .map_err(|e| PersistError::Storage(format!("create_dir_all failed: {e}")))?;

        let hash = xxh64(key.as_bytes(), FILE_KEY_SEED);
        let target = self.root_dir.join(format!("{hash:016x}.nvqp"));
        let pid = std::process::id();
        let seq = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .root_dir
            .join(format!("{hash:016x}.{pid}.{seq}.nvqp.tmp"));

        let write_result = (|| -> std::io::Result<()> {
            let mut file = File::create(&tmp)?;
            file.write_all(bytes)?;
            file.flush()?;
            Ok(())
        })();

        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(PersistError::Storage(format!("write temp file failed: {err}")));
        }

        if let Err(err) = fs::rename(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(PersistError::Storage(format!("atomic rename failed: {err}")));
        }
        Ok(())
    }

    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, PersistError> {
        let path = self.path_for_key(key);
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(PersistError::Storage(format!("read snapshot failed: {err}"))),
        }
    }

    fn remove(&self, key: &str) -> Result<(), PersistError> {
        let path = self.path_for_key(key);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(PersistError::Storage(format!("remove snapshot failed: {err}"))),
        }
    }
}
