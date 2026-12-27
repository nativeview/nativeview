//! Portable structured async key-value / object store API (`AsyncObjectStore`), backed by
//! browser `IndexedDB` on `wasm32` (`nativeview-storage-web`) and crash-safe single-WAL
//! (`DurableObjectStore`) or deterministic in-memory storage (`MemoryObjectStore`) natively.

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::HashMap;
use std::future::Future;
use std::ops::Bound;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
use std::pin::Pin;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{OnceLock, Weak};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use crate::backend::StorageBackend;
use crate::engine::KvStore;
use crate::{
    validate_batch, validate_key, validate_namespace, validate_value, StorageEntry, StorageError,
    StorageWriteOp, MAX_BATCH_OPS, MAX_KEY_LEN,
};

enum StorageFutureInner<'a, T> {
    Ready(Option<T>),
    Pending(Pin<Box<dyn Future<Output = T> + 'a>>),
}

/// Zero-overhead future returned by [`AsyncObjectStore`] operations.
///
/// Synchronous native WAL and in-memory implementations return [`StorageFuture::ready`] with
/// zero heap allocations, while asynchronous drivers (browser `IndexedDB`) return
/// [`StorageFuture::pending`].
pub struct StorageFuture<'a, T>(StorageFutureInner<'a, T>);

impl<T> Unpin for StorageFuture<'_, T> {}

impl<'a, T> StorageFuture<'a, T> {
    /// Creates an already-resolved future with zero heap allocation.
    #[inline]
    pub fn ready(value: T) -> Self { Self(StorageFutureInner::Ready(Some(value))) }

    /// Wraps an asynchronous future (e.g. a browser `IndexedDB` transaction promise).
    #[inline]
    pub fn pending<F: Future<Output = T> + 'a>(fut: F) -> Self {
        Self(StorageFutureInner::Pending(Box::pin(fut)))
    }

    /// Polls this future once with a no-op waker, returning `Some(output)` if already ready.
    pub fn poll_now(mut self) -> Option<T> {
        let waker = noop_waker();
        let mut cx = Context::from_waker(&waker);
        match Pin::new(&mut self).poll(&mut cx) {
            Poll::Ready(val) => Some(val),
            Poll::Pending => None,
        }
    }
}

impl<T> Future for StorageFuture<'_, T> {
    type Output = T;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match &mut self.get_mut().0 {
            StorageFutureInner::Ready(opt) => match opt.take() {
                Some(val) => Poll::Ready(val),
                None => Poll::Pending,
            },
            StorageFutureInner::Pending(fut) => fut.as_mut().poll(cx),
        }
    }
}

fn noop_waker() -> Waker {
    const VTABLE: RawWakerVTable = RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
    // SAFETY: No-op vtable never dereferences the null data pointer.
    unsafe { Waker::from_raw(RawWaker::new(core::ptr::null(), &VTABLE)) }
}

/// Single write operation inside an atomic multi-store [`AsyncObjectStore::commit_multi_batch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreWriteOp {
    Put { store: String, key: Vec<u8>, value: Vec<u8> },
    Delete { store: String, key: Vec<u8> },
}

/// Validates every operation in a multi-store batch prior to execution.
pub fn validate_multi_batch(ops: &[StoreWriteOp]) -> Result<(), StorageError> {
    if ops.len() > MAX_BATCH_OPS {
        return Err(StorageError::InvalidArg(format!("multi-store batch length {} exceeds limit {MAX_BATCH_OPS}", ops.len())));
    }
    for op in ops {
        match op {
            StoreWriteOp::Put { store, key, value } => {
                validate_namespace(store)?;
                validate_key(key)?;
                validate_value(value)?;
            }
            StoreWriteOp::Delete { store, key } => {
                validate_namespace(store)?;
                validate_key(key)?;
            }
        }
    }
    Ok(())
}

/// Computes the exclusive lexicographical upper bound for a binary prefix scan.
#[must_use]
pub fn prefix_upper_bound(prefix: &[u8]) -> Option<Vec<u8>> {
    let pos = prefix.iter().rposition(|&b| b < 0xFF)?;
    let mut upper = prefix[..=pos].to_vec();
    upper[pos] = upper[pos].wrapping_add(1);
    Some(upper)
}

/// Encodes `(store, key)` as `<store>\0<key>` for single-WAL atomic multi-store storage.
/// Validated store names never contain `\0`, so encoding is injective and order-preserving.
fn encode_composite_key(store: &str, key: &[u8]) -> Result<Vec<u8>, StorageError> {
    validate_namespace(store)?;
    validate_key(key)?;
    let total = store.len().saturating_add(1).saturating_add(key.len());
    if total > MAX_KEY_LEN {
        return Err(StorageError::InvalidArg(format!("composite object store key exceeds MAX_KEY_LEN ({MAX_KEY_LEN})")));
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(store.as_bytes());
    out.push(0);
    out.extend_from_slice(key);
    Ok(out)
}

fn encode_composite_prefix(store: &str, prefix: &[u8]) -> Result<Vec<u8>, StorageError> {
    validate_namespace(store)?;
    let total = store.len().saturating_add(1).saturating_add(prefix.len());
    if total > MAX_KEY_LEN {
        return Err(StorageError::InvalidArg(format!("composite prefix exceeds MAX_KEY_LEN ({MAX_KEY_LEN})")));
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(store.as_bytes());
    out.push(0);
    out.extend_from_slice(prefix);
    Ok(out)
}

fn store_exclusive_upper(store: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(store.len() + 1);
    out.extend_from_slice(store.as_bytes());
    out.push(1);
    out
}

fn strip_store_prefix(store_prefix_len: usize, entry: StorageEntry) -> StorageEntry {
    StorageEntry {
        key: entry.key.get(store_prefix_len..).unwrap_or_default().to_vec(),
        value: entry.value,
    }
}

fn encode_store_batch(store: &str, ops: &[StorageWriteOp]) -> Result<Vec<StorageWriteOp>, StorageError> {
    validate_namespace(store)?;
    validate_batch(ops)?;
    ops.iter()
        .map(|op| match op {
            StorageWriteOp::Put { key, value } => Ok(StorageWriteOp::Put { key: encode_composite_key(store, key)?, value: value.clone() }),
            StorageWriteOp::Delete { key } => Ok(StorageWriteOp::Delete { key: encode_composite_key(store, key)? }),
        })
        .collect()
}

fn encode_multi_batch(ops: &[StoreWriteOp]) -> Result<Vec<StorageWriteOp>, StorageError> {
    validate_multi_batch(ops)?;
    ops.iter()
        .map(|op| match op {
            StoreWriteOp::Put { store, key, value } => Ok(StorageWriteOp::Put { key: encode_composite_key(store, key)?, value: value.clone() }),
            StoreWriteOp::Delete { store, key } => Ok(StorageWriteOp::Delete { key: encode_composite_key(store, key)? }),
        })
        .collect()
}

/// Portable asynchronous structured object store trait backed by browser `IndexedDB` on Web and
/// durable single-WAL (`DurableObjectStore`) or in-memory (`MemoryObjectStore`) natively.
pub trait AsyncObjectStore {
    fn db_name(&self) -> &str;
    fn get<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<Option<Vec<u8>>, StorageError>>;
    fn put<'a>(&'a self, store: &'a str, key: &'a [u8], value: &'a [u8]) -> StorageFuture<'a, Result<(), StorageError>>;
    fn delete<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<bool, StorageError>>;
    fn clear<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<(), StorageError>>;
    fn count<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<u64, StorageError>>;
    fn scan_prefix<'a>(&'a self, store: &'a str, prefix: &'a [u8], limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>>;
    fn get_range<'a>(&'a self, store: &'a str, start: Option<&'a [u8]>, end: Option<&'a [u8]>, limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>>;
    fn commit_batch<'a>(&'a self, store: &'a str, ops: &'a [StorageWriteOp]) -> StorageFuture<'a, Result<(), StorageError>>;
    fn commit_multi_batch<'a>(&'a self, ops: &'a [StoreWriteOp]) -> StorageFuture<'a, Result<(), StorageError>>;

    fn get_str<'a>(&'a self, store: &'a str, key: &'a str) -> StorageFuture<'a, Result<Option<String>, StorageError>> {
        let fut = self.get(store, key.as_bytes());
        match fut.0 {
            StorageFutureInner::Ready(Some(res)) => StorageFuture::ready(decode_opt_utf8(res)),
            other => StorageFuture::pending(async move { decode_opt_utf8(StorageFuture(other).await) }),
        }
    }

    fn put_str<'a>(&'a self, store: &'a str, key: &'a str, value: &'a str) -> StorageFuture<'a, Result<(), StorageError>> {
        self.put(store, key.as_bytes(), value.as_bytes())
    }
}

fn decode_opt_utf8(res: Result<Option<Vec<u8>>, StorageError>) -> Result<Option<String>, StorageError> {
    match res? {
        Some(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|err| StorageError::Corrupt(format!("invalid UTF-8 string value: {err}"))),
        None => Ok(None),
    }
}

fn validate_range_bounds(start: Option<&[u8]>, end: Option<&[u8]>) -> Result<bool, StorageError> {
    if start.is_some_and(|s| s.len() > MAX_KEY_LEN) {
        return Err(StorageError::InvalidArg("range start key exceeds MAX_KEY_LEN".into()));
    }
    if end.is_some_and(|e| e.len() > MAX_KEY_LEN) {
        return Err(StorageError::InvalidArg("range end key exceeds MAX_KEY_LEN".into()));
    }
    Ok(!matches!((start, end), (Some(s), Some(e)) if s >= e))
}

#[cfg(not(target_arch = "wasm32"))]
fn open_shared_wal_db(path: PathBuf) -> Result<Arc<Mutex<KvStore>>, StorageError> {
    static REGISTRY: OnceLock<Mutex<HashMap<PathBuf, Weak<Mutex<KvStore>>>>> = OnceLock::new();
    let reg = REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let key = path
        .parent()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .map_or_else(|| path.clone(), |canon| canon.join(path.file_name().unwrap_or_default()));
    let mut guard = reg.lock().unwrap_or_else(|e| e.into_inner());
    guard.retain(|_, w| w.strong_count() > 0);
    if let Some(existing) = guard.get(&key).and_then(Weak::upgrade) {
        return Ok(existing);
    }
    let kv = Arc::new(Mutex::new(KvStore::open(&path)?));
    guard.insert(key, Arc::downgrade(&kv));
    Ok(kv)
}

/// Shared single-WAL store backing [`DurableObjectStore`] (coordinates concurrent in-process
/// handles targeting the same on-disk WAL file and commits multi-store transactions in one frame).
pub struct SharedWalDb {
    kv: Arc<Mutex<KvStore>>,
}

impl SharedWalDb {
    fn lock(&self) -> MutexGuard<'_, KvStore> {
        self.kv.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Durable structured [`AsyncObjectStore`] backed by a single crash-safe database WAL
/// ([`SharedWalDb`]) or any custom [`StorageBackend`]. All object stores in a database share one
/// atomic WAL commit boundary via `<store>\0<key>` composite keys.
pub struct DurableObjectStore<B = SharedWalDb> {
    db_name: String,
    backend: B,
}

impl DurableObjectStore<SharedWalDb> {
    /// Opens a crash-safe on-disk object store database at `root_dir/object_stores/<db_name>.nv-odb`.
    /// Separate directory and file extension prevent collisions with `NativeStorage` `.nv-wal`
    /// namespaces under the same `root_dir`, and multiple handles share one synchronized `KvStore`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(root_dir: impl AsRef<Path>, db_name: impl Into<String>) -> Result<Self, StorageError> {
        let db_name = db_name.into();
        validate_namespace(&db_name)?;
        let wal_path = root_dir
            .as_ref()
            .join("object_stores")
            .join(format!("{db_name}.nv-odb"));
        let kv = open_shared_wal_db(wal_path)?;
        Ok(Self { db_name, backend: SharedWalDb { kv } })
    }

    /// Creates an in-memory WAL-backed [`DurableObjectStore`].
    pub fn in_memory(db_name: impl Into<String>) -> Result<Self, StorageError> {
        let db_name = db_name.into();
        validate_namespace(&db_name)?;
        Ok(Self {
            db_name,
            backend: SharedWalDb { kv: Arc::new(Mutex::new(KvStore::in_memory())) },
        })
    }
}

impl<B: StorageBackend> DurableObjectStore<B> {
    /// Wraps any [`StorageBackend`] as an atomic single-namespace [`AsyncObjectStore`].
    pub fn with_backend(db_name: impl Into<String>, backend: B) -> Result<Self, StorageError> {
        let db_name = db_name.into();
        validate_namespace(&db_name)?;
        Ok(Self { db_name, backend })
    }

    #[must_use]
    pub fn backend(&self) -> &B { &self.backend }
}

impl AsyncObjectStore for DurableObjectStore<SharedWalDb> {
    fn db_name(&self) -> &str { &self.db_name }

    fn get<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<Option<Vec<u8>>, StorageError>> {
        StorageFuture::ready(encode_composite_key(store, key).and_then(|ck| self.backend.lock().get(&ck)))
    }
    fn put<'a>(&'a self, store: &'a str, key: &'a [u8], value: &'a [u8]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready(encode_composite_key(store, key).and_then(|ck| self.backend.lock().put(&ck, value)))
    }
    fn delete<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<bool, StorageError>> {
        StorageFuture::ready(encode_composite_key(store, key).and_then(|ck| self.backend.lock().delete(&ck)))
    }

    fn clear<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            let pfx = encode_composite_prefix(store, b"")?;
            let mut kv = self.backend.lock();
            loop {
                let keys = kv.keys_with_prefix(&pfx, MAX_BATCH_OPS as u32);
                if keys.is_empty() { break; }
                let deletes: Vec<StorageWriteOp> = keys.into_iter().map(|key| StorageWriteOp::Delete { key }).collect();
                kv.commit_batch(&deletes)?;
            }
            Ok(())
        })())
    }

    fn count<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<u64, StorageError>> {
        StorageFuture::ready((|| {
            let pfx = encode_composite_prefix(store, b"")?;
            Ok(self.backend.lock().count_prefix(&pfx))
        })())
    }

    fn scan_prefix<'a>(&'a self, store: &'a str, prefix: &'a [u8], limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        StorageFuture::ready((|| {
            let pfx = encode_composite_prefix(store, prefix)?;
            let strip_len = store.len() + 1;
            let hits = self.backend.lock().scan_prefix(&pfx, limit);
            Ok(hits.into_iter().map(|e| strip_store_prefix(strip_len, e)).collect())
        })())
    }

    fn get_range<'a>(&'a self, store: &'a str, start: Option<&'a [u8]>, end: Option<&'a [u8]>, limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            let non_empty = validate_range_bounds(start, end)?;
            if !non_empty || limit == 0 { return Ok(Vec::new()); }
            let lo = encode_composite_prefix(store, start.unwrap_or(b""))?;
            let hi = match end {
                Some(e) => encode_composite_prefix(store, e)?,
                None => store_exclusive_upper(store),
            };
            let strip_len = store.len() + 1;
            let hits = self.backend.lock().scan_range(Some(&lo), Some(&hi), limit);
            Ok(hits.into_iter().map(|e| strip_store_prefix(strip_len, e)).collect())
        })())
    }

    fn commit_batch<'a>(&'a self, store: &'a str, ops: &'a [StorageWriteOp]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            let c = encode_store_batch(store, ops)?;
            if c.is_empty() { Ok(()) } else { self.backend.lock().commit_batch(&c) }
        })())
    }

    fn commit_multi_batch<'a>(&'a self, ops: &'a [StoreWriteOp]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            let c = encode_multi_batch(ops)?;
            if c.is_empty() { Ok(()) } else { self.backend.lock().commit_batch(&c) }
        })())
    }
}

impl<B: StorageBackend> AsyncObjectStore for DurableObjectStore<B> {
    fn db_name(&self) -> &str { &self.db_name }

    fn get<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<Option<Vec<u8>>, StorageError>> {
        StorageFuture::ready((|| self.backend.get(&self.db_name, &encode_composite_key(store, key)?))())
    }

    fn put<'a>(&'a self, store: &'a str, key: &'a [u8], value: &'a [u8]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| self.backend.put(&self.db_name, &encode_composite_key(store, key)?, value))())
    }

    fn delete<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<bool, StorageError>> {
        StorageFuture::ready((|| self.backend.delete(&self.db_name, &encode_composite_key(store, key)?))())
    }

    fn clear<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            let pfx = encode_composite_prefix(store, b"")?;
            loop {
                let entries = self.backend.scan_prefix(&self.db_name, &pfx, MAX_BATCH_OPS as u32)?;
                if entries.is_empty() { break; }
                let deletes: Vec<StorageWriteOp> = entries.into_iter().map(|e| StorageWriteOp::Delete { key: e.key }).collect();
                self.backend.commit_batch(&self.db_name, &deletes)?;
            }
            Ok(())
        })())
    }

    fn count<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<u64, StorageError>> {
        StorageFuture::ready(encode_composite_prefix(store, b"").and_then(|pfx| self.backend.count_prefix(&self.db_name, &pfx)))
    }

    fn scan_prefix<'a>(&'a self, store: &'a str, prefix: &'a [u8], limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        StorageFuture::ready((|| {
            let pfx = encode_composite_prefix(store, prefix)?;
            let strip_len = store.len() + 1;
            let entries = self.backend.scan_prefix(&self.db_name, &pfx, limit)?;
            Ok(entries.into_iter().map(|e| strip_store_prefix(strip_len, e)).collect())
        })())
    }

    fn get_range<'a>(&'a self, store: &'a str, start: Option<&'a [u8]>, end: Option<&'a [u8]>, limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            let non_empty = validate_range_bounds(start, end)?;
            if !non_empty || limit == 0 { return Ok(Vec::new()); }
            let lo = encode_composite_prefix(store, start.unwrap_or(b""))?;
            let hi = match end {
                Some(e) => encode_composite_prefix(store, e)?,
                None => store_exclusive_upper(store),
            };
            let strip_len = store.len() + 1;
            let hits = self.backend.scan_range(&self.db_name, Some(&lo), Some(&hi), limit)?;
            Ok(hits.into_iter().map(|e| strip_store_prefix(strip_len, e)).collect())
        })())
    }

    fn commit_batch<'a>(&'a self, store: &'a str, ops: &'a [StorageWriteOp]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            let c = encode_store_batch(store, ops)?;
            if c.is_empty() { Ok(()) } else { self.backend.commit_batch(&self.db_name, &c) }
        })())
    }

    fn commit_multi_batch<'a>(&'a self, ops: &'a [StoreWriteOp]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            let c = encode_multi_batch(ops)?;
            if c.is_empty() { Ok(()) } else { self.backend.commit_batch(&self.db_name, &c) }
        })())
    }
}

struct MemoryObjectStoreState {
    stores: BTreeMap<String, BTreeMap<Vec<u8>, Vec<u8>>>,
    max_bytes: Option<usize>,
    unavailable: Option<String>,
}

impl MemoryObjectStoreState {
    fn total_bytes(&self) -> usize {
        self.stores.values().flat_map(|m| m.iter()).map(|(k, v)| k.len() + v.len()).sum()
    }
    fn check_available(&self) -> Result<(), StorageError> {
        if let Some(reason) = &self.unavailable { return Err(StorageError::Unavailable(reason.clone())); }
        Ok(())
    }
}

/// Deterministic thread-safe in-memory [`AsyncObjectStore`] with optional byte-quota enforcement
/// and availability fault injection for tests and non-`wasm32` hosts.
pub struct MemoryObjectStore {
    db_name: String,
    state: Mutex<MemoryObjectStoreState>,
}

impl MemoryObjectStore {
    pub fn new(db_name: impl Into<String>) -> Result<Self, StorageError> {
        let db_name = db_name.into();
        validate_namespace(&db_name)?;
        Ok(Self { db_name, state: Mutex::new(MemoryObjectStoreState { stores: BTreeMap::new(), max_bytes: None, unavailable: None }) })
    }

    pub fn with_quota_bytes(db_name: impl Into<String>, max_bytes: usize) -> Result<Self, StorageError> {
        let store = Self::new(db_name)?;
        store.set_quota_bytes(Some(max_bytes));
        Ok(store)
    }

    pub fn set_quota_bytes(&self, max_bytes: Option<usize>) { self.lock().max_bytes = max_bytes; }
    pub fn set_unavailable(&self, reason: Option<String>) { self.lock().unavailable = reason; }
    fn lock(&self) -> MutexGuard<'_, MemoryObjectStoreState> { self.state.lock().unwrap_or_else(|e| e.into_inner()) }

    fn scan_range_sync(&self, store: &str, start: Option<&[u8]>, end: Option<&[u8]>, limit: u32) -> Result<Vec<StorageEntry>, StorageError> {
        let non_empty = validate_range_bounds(start, end)?;
        let guard = self.lock();
        guard.check_available()?;
        let cap = (limit as usize).min(MAX_BATCH_OPS);
        if !non_empty || cap == 0 { return Ok(Vec::new()); }
        let Some(map) = guard.stores.get(store) else { return Ok(Vec::new()) };
        let lo = start.map_or(Bound::Unbounded, Bound::Included);
        let hi = end.map_or(Bound::Unbounded, Bound::Excluded);
        let mut out = Vec::new();
        for (k, v) in map.range::<[u8], _>((lo, hi)) {
            out.push(StorageEntry { key: k.clone(), value: v.clone() });
            if out.len() >= cap { break; }
        }
        Ok(out)
    }

    fn commit_multi_sync(&self, ops: &[StoreWriteOp]) -> Result<(), StorageError> {
        let mut guard = self.lock();
        guard.check_available()?;
        if ops.is_empty() { return Ok(()); }
        let mut coalesced: BTreeMap<(&str, &[u8]), Option<&[u8]>> = BTreeMap::new();
        for op in ops {
            match op {
                StoreWriteOp::Put { store, key, value } => { coalesced.insert((store.as_str(), key.as_slice()), Some(value.as_slice())); }
                StoreWriteOp::Delete { store, key } => { coalesced.insert((store.as_str(), key.as_slice()), None); }
            }
        }
        if let Some(cap) = guard.max_bytes {
            let mut projected = guard.total_bytes();
            for (&(store, key), target) in &coalesced {
                let old_bytes = guard.stores.get(store).and_then(|m| m.get(key)).map_or(0, |v| key.len() + v.len());
                projected = projected.saturating_sub(old_bytes);
                if let Some(val) = target { projected = projected.saturating_add(key.len() + val.len()); }
            }
            if projected > cap {
                return Err(StorageError::QuotaExceeded(format!("object store transaction quota exceeded ({projected} > {cap} bytes)")));
            }
        }
        for ((store, key), target) in coalesced {
            match target {
                Some(val) => { guard.stores.entry(store.to_owned()).or_default().insert(key.to_vec(), val.to_vec()); }
                None => { if let Some(map) = guard.stores.get_mut(store) { map.remove(key); } }
            }
        }
        Ok(())
    }
}

impl AsyncObjectStore for MemoryObjectStore {
    fn db_name(&self) -> &str { &self.db_name }

    fn get<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<Option<Vec<u8>>, StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            validate_key(key)?;
            let guard = self.lock();
            guard.check_available()?;
            Ok(guard.stores.get(store).and_then(|m| m.get(key).cloned()))
        })())
    }

    fn put<'a>(&'a self, store: &'a str, key: &'a [u8], value: &'a [u8]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            validate_key(key)?;
            validate_value(value)?;
            let mut guard = self.lock();
            guard.check_available()?;
            if let Some(cap) = guard.max_bytes {
                let old_bytes = guard.stores.get(store).and_then(|m| m.get(key)).map_or(0, |v| key.len() + v.len());
                let projected = guard.total_bytes().saturating_sub(old_bytes).saturating_add(key.len() + value.len());
                if projected > cap {
                    return Err(StorageError::QuotaExceeded(format!("object store quota exceeded ({projected} > {cap} bytes)")));
                }
            }
            guard.stores.entry(store.to_owned()).or_default().insert(key.to_vec(), value.to_vec());
            Ok(())
        })())
    }

    fn delete<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<bool, StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            validate_key(key)?;
            let mut guard = self.lock();
            guard.check_available()?;
            Ok(guard.stores.get_mut(store).and_then(|m| m.remove(key)).is_some())
        })())
    }

    fn clear<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            let mut guard = self.lock();
            guard.check_available()?;
            if let Some(map) = guard.stores.get_mut(store) { map.clear(); }
            Ok(())
        })())
    }

    fn count<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<u64, StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            let guard = self.lock();
            guard.check_available()?;
            Ok(guard.stores.get(store).map_or(0, |m| m.len() as u64))
        })())
    }

    fn scan_prefix<'a>(&'a self, store: &'a str, prefix: &'a [u8], limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        let upper = prefix_upper_bound(prefix);
        let start = (!prefix.is_empty()).then_some(prefix);
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            if prefix.len() > MAX_KEY_LEN { return Err(StorageError::InvalidArg("storage prefix exceeds MAX_KEY_LEN".into())); }
            self.scan_range_sync(store, start, upper.as_deref(), limit)
        })())
    }

    fn get_range<'a>(&'a self, store: &'a str, start: Option<&'a [u8]>, end: Option<&'a [u8]>, limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            self.scan_range_sync(store, start, end, limit)
        })())
    }

    fn commit_batch<'a>(&'a self, store: &'a str, ops: &'a [StorageWriteOp]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            validate_batch(ops)?;
            let multi: Vec<StoreWriteOp> = ops.iter().map(|op| match op {
                StorageWriteOp::Put { key, value } => StoreWriteOp::Put { store: store.to_owned(), key: key.clone(), value: value.clone() },
                StorageWriteOp::Delete { key } => StoreWriteOp::Delete { store: store.to_owned(), key: key.clone() },
            }).collect();
            self.commit_multi_sync(&multi)
        })())
    }

    fn commit_multi_batch<'a>(&'a self, ops: &'a [StoreWriteOp]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            validate_multi_batch(ops)?;
            self.commit_multi_sync(ops)
        })())
    }
}
