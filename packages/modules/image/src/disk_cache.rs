//! Bounded, atomic, off-UI disk cache for encoded image bytes (`DiskImageCache`) and
//! [`CachingAssetSource`] wrapper feeding [`nativeview_resources::AssetSource`] pipelines.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use nativeview_abi::xxh64;
use nativeview_resources::{AssetError, AssetPayload, AssetSource, DEFAULT_MAX_ASSET_BYTES};

use crate::policy::{DEFAULT_DISK_CACHE_MAX_BYTES, DEFAULT_DISK_CACHE_MAX_ENTRIES};

const DISK_MAGIC: &[u8; 8] = b"NVIMG001";
const FILE_EXT: &str = "nvimg";
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Snapshot statistics of a [`DiskImageCache`] directory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiskImageCacheStats {
    /// Number of valid cached image files currently on disk.
    pub entries: usize,
    /// Total byte size of cached files currently on disk.
    pub total_bytes: usize,
    /// Successful cache hits served from disk.
    pub hits: u64,
    /// Cache misses (file absent, corrupted, or URI mismatch).
    pub misses: u64,
}

/// Thread-safe, byte- and entry-bounded atomic file-backed cache for encoded image payloads.
///
/// Each entry is stored under `<dir>/<xxh64_uri:016x>.nvimg` with an explicit header carrying the
/// full URI and optional MIME media type so hash collisions never return stale/foreign bytes.
/// Writes go to a sibling `.tmp` file and swap atomically via [`fs::rename`].
#[derive(Debug)]
pub struct DiskImageCache {
    dir: PathBuf,
    max_entries: usize,
    max_bytes: usize,
    max_entry_bytes: usize,
    io_lock: Mutex<()>,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl DiskImageCache {
    /// Opens or creates a bounded [`DiskImageCache`] rooted at `dir`.
    pub fn new(dir: impl Into<PathBuf>, max_entries: usize, max_bytes: usize) -> std::io::Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        let max_bytes = max_bytes.max(64 * 1024);
        Ok(Self {
            dir,
            max_entries: max_entries.max(1),
            max_bytes,
            max_entry_bytes: DEFAULT_MAX_ASSET_BYTES.min(max_bytes),
            io_lock: Mutex::new(()),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        })
    }

    /// Opens or creates a [`DiskImageCache`] with default policy budgets
    /// ([`DEFAULT_DISK_CACHE_MAX_ENTRIES`], [`DEFAULT_DISK_CACHE_MAX_BYTES`]).
    pub fn with_defaults(dir: impl Into<PathBuf>) -> std::io::Result<Self> {
        Self::new(dir, DEFAULT_DISK_CACHE_MAX_ENTRIES, DEFAULT_DISK_CACHE_MAX_BYTES)
    }

    /// Returns the root cache directory on disk.
    #[inline]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Looks up a previously persisted payload for `uri`. Returns `None` on miss or corrupt data.
    pub fn get(&self, uri: &str) -> Option<AssetPayload> {
        if uri.is_empty() {
            return None;
        }
        let path = self.entry_path(uri);
        let raw = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                return None;
            }
        };
        match decode_entry(&raw, uri, self.max_entry_bytes) {
            Some(payload) => {
                self.hits.fetch_add(1, Ordering::Relaxed);
                Some(payload)
            }
            None => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    /// Persists `bytes` (with optional `media_type`) for `uri` atomically and enforces budgets.
    ///
    /// Returns `Ok(true)` if persisted, `Ok(false)` if skipped (empty URI or payload exceeds budget).
    pub fn put(&self, uri: &str, bytes: &[u8], media_type: Option<&str>) -> std::io::Result<bool> {
        if uri.is_empty() || bytes.is_empty() || bytes.len() > self.max_entry_bytes {
            return Ok(false);
        }
        let encoded = encode_entry(uri, media_type, bytes);
        if encoded.len() > self.max_bytes {
            return Ok(false);
        }
        let _guard = self.io_lock.lock().unwrap_or_else(|e| e.into_inner());
        fs::create_dir_all(&self.dir)?;
        let dst = self.entry_path(uri);
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = self.dir.join(format!(
            "{:016x}.{}.{}.tmp",
            xxh64(uri.as_bytes(), 0),
            std::process::id(),
            seq,
        ));
        let write_res = (|| -> std::io::Result<()> {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&encoded)?;
            f.flush()?;
            drop(f);
            fs::rename(&tmp, &dst)?;
            Ok(())
        })();
        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        self.evict_over_budget_locked();
        Ok(true)
    }

    /// Removes the cached entry for `uri`, if present.
    pub fn remove(&self, uri: &str) -> std::io::Result<bool> {
        let _guard = self.io_lock.lock().unwrap_or_else(|e| e.into_inner());
        match fs::remove_file(self.entry_path(uri)) {
            Ok(()) => Ok(true),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Deletes every cached `.nvimg` file in this cache directory.
    pub fn clear(&self) -> std::io::Result<usize> {
        let _guard = self.io_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut removed = 0usize;
        for entry in self.list_entries_locked() {
            if fs::remove_file(&entry.path).is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Scans the cache directory and returns current disk entry count, total bytes, and hit/miss stats.
    pub fn stats(&self) -> DiskImageCacheStats {
        let _guard = self.io_lock.lock().unwrap_or_else(|e| e.into_inner());
        let entries = self.list_entries_locked();
        let total_bytes = entries.iter().fold(0usize, |acc, e| acc.saturating_add(e.len));
        DiskImageCacheStats {
            entries: entries.len(),
            total_bytes,
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
        }
    }

    fn entry_path(&self, uri: &str) -> PathBuf {
        self.dir.join(format!("{:016x}.{FILE_EXT}", xxh64(uri.as_bytes(), 0)))
    }

    fn list_entries_locked(&self) -> Vec<DiskEntryMeta> {
        let Ok(read_dir) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in read_dir.flatten() {
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some(FILE_EXT) {
                continue;
            }
            if let Ok(meta) = item.metadata()
                && meta.is_file()
            {
                out.push(DiskEntryMeta {
                    path,
                    len: meta.len() as usize,
                    modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                });
            }
        }
        out
    }

    fn evict_over_budget_locked(&self) {
        let mut entries = self.list_entries_locked();
        let mut total_bytes: usize = entries.iter().fold(0, |acc, e| acc.saturating_add(e.len));
        let mut count = entries.len();
        if count <= self.max_entries && total_bytes <= self.max_bytes {
            return;
        }
        entries.sort_by_key(|e| e.modified);
        for entry in entries {
            if count <= self.max_entries && total_bytes <= self.max_bytes {
                break;
            }
            if fs::remove_file(&entry.path).is_ok() {
                count = count.saturating_sub(1);
                total_bytes = total_bytes.saturating_sub(entry.len);
            }
        }
    }
}

struct DiskEntryMeta {
    path: PathBuf,
    len: usize,
    modified: SystemTime,
}

fn encode_entry(uri: &str, media_type: Option<&str>, bytes: &[u8]) -> Vec<u8> {
    let uri_b = uri.as_bytes();
    let mime_b = media_type.unwrap_or("").as_bytes();
    let mut out = Vec::with_capacity(DISK_MAGIC.len() + 8 + uri_b.len() + mime_b.len() + bytes.len());
    out.extend_from_slice(DISK_MAGIC);
    out.extend_from_slice(&(uri_b.len() as u32).to_le_bytes());
    out.extend_from_slice(&(mime_b.len() as u32).to_le_bytes());
    out.extend_from_slice(uri_b);
    out.extend_from_slice(mime_b);
    out.extend_from_slice(bytes);
    out
}

fn decode_entry(raw: &[u8], expected_uri: &str, max_payload_bytes: usize) -> Option<AssetPayload> {
    let header_len = DISK_MAGIC.len() + 8;
    if raw.len() < header_len || &raw[..DISK_MAGIC.len()] != DISK_MAGIC {
        return None;
    }
    let uri_len = u32::from_le_bytes(raw[8..12].try_into().ok()?) as usize;
    let mime_len = u32::from_le_bytes(raw[12..16].try_into().ok()?) as usize;
    let payload_start = header_len.checked_add(uri_len)?.checked_add(mime_len)?;
    if payload_start >= raw.len() {
        return None;
    }
    let uri_slice = &raw[header_len..header_len + uri_len];
    if uri_slice != expected_uri.as_bytes() {
        return None;
    }
    let payload = &raw[payload_start..];
    if payload.len() > max_payload_bytes {
        return None;
    }
    let mime = if mime_len > 0 {
        std::str::from_utf8(&raw[header_len + uri_len..payload_start]).ok()
    } else {
        None
    };
    Some(match mime {
        Some(m) => AssetPayload::with_media_type(payload.to_vec(), m),
        None => AssetPayload::new(payload.to_vec()),
    })
}

/// [`AssetSource`] decorator that checks a [`DiskImageCache`] before delegating to `inner` and
/// atomically persists successful upstream payloads back to disk.
pub struct CachingAssetSource {
    name: &'static str,
    cache: Arc<DiskImageCache>,
    inner: Arc<dyn AssetSource>,
}

impl std::fmt::Debug for CachingAssetSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachingAssetSource")
            .field("name", &self.name)
            .field("dir", &self.cache.dir())
            .field("inner", &self.inner.name())
            .finish()
    }
}

impl CachingAssetSource {
    /// Wraps `inner` with an off-UI [`DiskImageCache`] lookup/write-through layer.
    pub fn new(cache: Arc<DiskImageCache>, inner: Arc<dyn AssetSource>) -> Self {
        Self { name: "disk-cached-image", cache, inner }
    }

    /// Returns a shared handle to the underlying [`DiskImageCache`].
    #[inline]
    pub fn cache(&self) -> &Arc<DiskImageCache> {
        &self.cache
    }
}

impl AssetSource for CachingAssetSource {
    fn name(&self) -> &'static str {
        self.name
    }

    #[inline]
    fn can_load(&self, uri: &str) -> bool {
        self.inner.can_load(uri)
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        if !self.inner.can_load(uri) {
            return None;
        }
        if let Some(hit) = self.cache.get(uri) {
            return Some(Ok(hit));
        }
        let result = self.inner.load(uri)?;
        if let Ok(ref payload) = result {
            let _ = self.cache.put(uri, &payload.bytes, payload.media_type.as_deref());
        }
        Some(result)
    }
}
