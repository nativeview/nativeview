//! Bounded content-addressed on-disk cache for [`crate::RemoteAssetSource`].
//!
//! Entries are keyed by lowercase 64-char SHA-256 hex digest, written atomically via temp file +
//! rename, re-verified on read, and evicted in least-recently-used order whenever total cached
//! bytes exceed the configured budget (default 64 MiB).

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nativeview_resources::AssetError;

use crate::manifest::{format_sha256_hex, sha256_bytes};

/// Default disk cache byte budget (`64 MiB`).
pub const DEFAULT_ASSET_CACHE_MAX_BYTES: u64 = 64 * 1024 * 1024;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy)]
struct CacheEntryMeta {
    size: u64,
    last_used: u64,
}

#[derive(Debug, Default)]
struct CacheIndex {
    entries: HashMap<String, CacheEntryMeta>,
    total_bytes: u64,
    tick: u64,
    initialized: bool,
}

impl CacheIndex {
    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1).max(1);
        self.tick
    }

    fn ensure_loaded(&mut self, dir: &Path) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        let Ok(read_dir) = fs::read_dir(dir) else {
            return;
        };
        let mut discovered: Vec<(u128, String, u64)> = Vec::new();
        for entry in read_dir.flatten() {
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            if name.starts_with(".tmp.") {
                if should_sweep_tmp(name, &entry) {
                    let _ = fs::remove_file(entry.path());
                }
                continue;
            }
            if !is_valid_sha256_hex(name) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let mtime_nanos = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            discovered.push((mtime_nanos, name.to_owned(), meta.len()));
        }
        discovered.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (_, key, size) in discovered {
            let tick = self.next_tick();
            self.total_bytes = self.total_bytes.saturating_add(size);
            self.entries.insert(key, CacheEntryMeta { size, last_used: tick });
        }
    }

    fn touch(&mut self, key: &str, size: u64) {
        let tick = self.next_tick();
        if let Some(meta) = self.entries.get_mut(key) {
            self.total_bytes = self.total_bytes.saturating_sub(meta.size).saturating_add(size);
            meta.size = size;
            meta.last_used = tick;
        } else {
            self.total_bytes = self.total_bytes.saturating_add(size);
            self.entries.insert(key.to_owned(), CacheEntryMeta { size, last_used: tick });
        }
    }

    fn remove(&mut self, key: &str) {
        if let Some(meta) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(meta.size);
        }
    }
}

/// Content-addressed on-disk LRU cache keyed by SHA-256 hex digest.
#[derive(Debug)]
pub struct AssetDiskCache {
    dir: PathBuf,
    max_bytes: u64,
    index: Mutex<CacheIndex>,
}

impl AssetDiskCache {
    /// Creates a cache rooted at `dir` with the specified byte budget.
    pub fn new(dir: impl Into<PathBuf>, max_bytes: u64) -> Self {
        Self {
            dir: dir.into(),
            max_bytes,
            index: Mutex::new(CacheIndex::default()),
        }
    }

    /// Cache root directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Configured maximum total byte budget.
    #[must_use]
    pub const fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// Returns the total cached byte count tracked in the index.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        let mut idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        idx.ensure_loaded(&self.dir);
        idx.total_bytes
    }

    /// Returns the number of cached entries currently tracked in the index.
    #[must_use]
    pub fn len(&self) -> usize {
        let mut idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        idx.ensure_loaded(&self.dir);
        idx.entries.len()
    }

    /// Returns `true` when the cache contains zero entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reads and verifies a cached asset by its SHA-256 digest.
    ///
    /// Returns `Ok(None)` on cache miss or if the on-disk file is corrupted (the corrupt file is
    /// evicted so the caller can re-fetch cleanly).
    pub fn get(&self, sha256: &[u8; 32], max_asset_bytes: usize) -> Result<Option<Vec<u8>>, AssetError> {
        let key = format_sha256_hex(sha256);
        let path = self.dir.join(&key);
        let meta = match fs::metadata(&path) {
            Ok(m) if m.is_file() => m,
            Ok(_) => {
                let mut idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
                idx.ensure_loaded(&self.dir);
                if fs::metadata(&path).ok().is_some_and(|m| !m.is_file()) {
                    let _ = fs::remove_file(&path);
                    idx.remove(&key);
                }
                return Ok(None);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(AssetError::Io(format!("cache stat failed: {e}"))),
        };
        let file_len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
        if file_len > max_asset_bytes {
            return Err(AssetError::TooLarge { size: file_len, limit: max_asset_bytes });
        }
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(AssetError::Io(format!("cache read failed: {e}"))),
        };
        if bytes.len() > max_asset_bytes {
            return Err(AssetError::TooLarge { size: bytes.len(), limit: max_asset_bytes });
        }
        if sha256_bytes(&bytes) != *sha256 {
            let mut idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
            idx.ensure_loaded(&self.dir);
            // Re-verify under the index mutex so a concurrent `put` that just atomically
            // replaced `path` with valid bytes is never unlinked.
            let still_corrupt = fs::read(&path).ok().is_some_and(|fresh| {
                fresh.len() > max_asset_bytes || sha256_bytes(&fresh) != *sha256
            });
            if still_corrupt {
                let _ = fs::remove_file(&path);
                idx.remove(&key);
            }
            return Ok(None);
        }
        let mut idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        idx.ensure_loaded(&self.dir);
        idx.touch(&key, bytes.len() as u64);
        Ok(Some(bytes))
    }

    /// Atomically stores SHA-256-verified `bytes` in the cache and evicts least-recently-used
    /// entries until total cached bytes are within [`Self::max_bytes`].
    pub fn put(&self, sha256: &[u8; 32], bytes: &[u8]) -> Result<(), AssetError> {
        if sha256_bytes(bytes) != *sha256 {
            return Err(AssetError::Io(
                "refusing to cache asset: sha256 digest mismatch".to_owned(),
            ));
        }
        self.put_verified(sha256, bytes)
    }

    /// Stores `bytes` whose SHA-256 digest has already been verified by the caller against
    /// `sha256`, avoiding redundant hashing on the [`crate::RemoteAssetSource`] hot path.
    pub(crate) fn put_verified(&self, sha256: &[u8; 32], bytes: &[u8]) -> Result<(), AssetError> {
        let len = bytes.len() as u64;
        if self.max_bytes == 0 || len > self.max_bytes {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)
            .map_err(|e| AssetError::Io(format!("cache mkdir failed: {e}")))?;

        let key = format_sha256_hex(sha256);
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = self.dir.join(format!(".tmp.{key}.{}.{seq}", std::process::id()));
        let final_path = self.dir.join(&key);

        let write_result = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(bytes)?;
            file.sync_data()?;
            // Close handle before renaming (required on Windows to avoid ERROR_SHARING_VIOLATION).
            drop(file);
            Ok(())
        })();
        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(AssetError::Io(format!("cache write failed: {err}")));
        }

        let mut idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        idx.ensure_loaded(&self.dir);
        if let Err(err) = fs::rename(&tmp_path, &final_path) {
            // On Windows, renaming over an existing destination (or concurrent put of the same
            // content-addressed key) can fail with AlreadyExists / PermissionDenied /
            // ERROR_SHARING_VIOLATION. Tolerate cleanly if `final_path` already holds valid bytes.
            let already_valid = fs::read(&final_path).ok().is_some_and(|existing| {
                existing.len() == bytes.len() && sha256_bytes(&existing) == *sha256
            });
            let _ = fs::remove_file(&tmp_path);
            if !already_valid {
                return Err(AssetError::Io(format!("cache write failed: {err}")));
            }
        }
        idx.touch(&key, len);
        while idx.total_bytes > self.max_bytes {
            let oldest = idx
                .entries
                .iter()
                .filter(|(k, _)| k.as_str() != key.as_str())
                .min_by(|(ka, ma), (kb, mb)| {
                    ma.last_used.cmp(&mb.last_used).then_with(|| ka.cmp(kb))
                })
                .map(|(k, _)| k.clone());
            let Some(victim) = oldest else {
                break;
            };
            idx.remove(&victim);
            let _ = fs::remove_file(self.dir.join(&victim));
        }
        Ok(())
    }
}

fn should_sweep_tmp(name: &str, entry: &fs::DirEntry) -> bool {
    // Format: `.tmp.<key>.<pid>.<seq>`
    let mut parts = name.split('.');
    let _empty = parts.next();
    let _tmp = parts.next();
    let _key = parts.next();
    let pid_matches = parts
        .next()
        .and_then(|p| p.parse::<u32>().ok())
        .is_some_and(|pid| pid == std::process::id());
    if !pid_matches {
        return true;
    }
    entry
        .metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age >= Duration::from_secs(60))
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
