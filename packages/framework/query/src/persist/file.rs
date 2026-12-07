//! Atomic filesystem-backed [`QueryPersister`] for native targets (zero external dependencies).

use core::sync::atomic::{AtomicU64, Ordering};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use nativeview_hash::xxh64;

use super::{PersistError, QueryPersister, MAX_PERSIST_ENVELOPE_BYTES};

const FILE_KEY_SEED: u64 = 0x4E56_5150_4649_4C45; // "NVQPFILE"

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(1);

/// Atomic file-backed [`QueryPersister`] for native applications.
///
/// Each logical cache key is hashed via `xxh64` into `<hex>.nvqp` under `root_dir` (eliminating
/// path-traversal or platform filename issues), written to a uniquely created `create_new` temp
/// file, durably synced via `sync_all`, and atomically renamed into place. Reads are bounded by
/// [`MAX_PERSIST_ENVELOPE_BYTES`] so corrupt or hostile files cannot trigger unbounded allocation.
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
        if bytes.len() > MAX_PERSIST_ENVELOPE_BYTES {
            return Err(PersistError::TooLarge(bytes.len()));
        }
        fs::create_dir_all(&self.root_dir)
            .map_err(|e| PersistError::Storage(format!("create_dir_all failed: {e}")))?;

        let hash = xxh64(key.as_bytes(), FILE_KEY_SEED);
        let target = self.root_dir.join(format!("{hash:016x}.nvqp"));
        let pid = std::process::id();

        let mut tmp = PathBuf::new();
        let mut created = None;
        for _ in 0..32 {
            let seq = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
            let candidate = self
                .root_dir
                .join(format!("{hash:016x}.{pid}.{seq}.nvqp.tmp"));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    tmp = candidate;
                    created = Some(file);
                    break;
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => {
                    return Err(PersistError::Storage(format!(
                        "create temp file failed: {err}"
                    )));
                }
            }
        }
        let mut file = created.ok_or_else(|| {
            PersistError::Storage("failed to allocate unique temp file".to_owned())
        })?;

        let write_result = (|| -> std::io::Result<()> {
            file.write_all(bytes)?;
            file.sync_all()?;
            Ok(())
        })();
        drop(file);

        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(PersistError::Storage(format!("write temp file failed: {err}")));
        }

        if let Err(err) = fs::rename(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(PersistError::Storage(format!("atomic rename failed: {err}")));
        }

        #[cfg(unix)]
        if let Ok(dir) = File::open(&self.root_dir) {
            let _ = dir.sync_all();
        }
        Ok(())
    }

    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, PersistError> {
        let path = self.path_for_key(key);
        let file = match File::open(&path) {
            Ok(f) => f,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(PersistError::Storage(format!("open snapshot failed: {err}")));
            }
        };

        let max_u64 = MAX_PERSIST_ENVELOPE_BYTES as u64;
        if let Ok(meta) = file.metadata()
            && meta.len() > max_u64
        {
            return Err(PersistError::TooLarge(
                meta.len().min(usize::MAX as u64) as usize
            ));
        }

        let mut buf = Vec::new();
        file.take(max_u64.saturating_add(1))
            .read_to_end(&mut buf)
            .map_err(|err| PersistError::Storage(format!("read snapshot failed: {err}")))?;
        if buf.len() > MAX_PERSIST_ENVELOPE_BYTES {
            return Err(PersistError::TooLarge(buf.len()));
        }
        Ok(Some(buf))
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
