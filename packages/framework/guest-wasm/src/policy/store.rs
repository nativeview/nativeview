//! Persistent per-origin [`PermissionStore`] backed by `nativeview-storage` (`KvStoreManager`),
//! plus tracked `secure-store` key index and deterministic `clear_origin_data`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::RwLock;
use std::thread::{self, JoinHandle};

use nativeview_abi::ReprEnum;
use nativeview_storage::KvStoreManager;

use super::OriginId;

const NS_PERMISSIONS: &str = "nv_guest_permissions";
const NS_SECURE_INDEX: &str = "nv_guest_secure_keys";

/// Capabilities gated by explicit per-origin user consent in [`PermissionStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// Camera device capture (`0x0019`).
    Camera,
    /// Microphone audio capture (`0x0019` with `enable_audio`).
    Microphone,
    /// Local OS notifications (`0x0015`).
    Notifications,
    /// Embedded WebView (`0x001B`).
    WebView,
    /// Clipboard read access (`0x0010`).
    ClipboardRead,
    /// Cross-origin HTTP (`0x0023`).
    HttpCrossOrigin,
}

impl Capability {
    /// Stable ASCII storage key for this capability.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Notifications => "notifications",
            Self::WebView => "webview",
            Self::ClipboardRead => "clipboard_read",
            Self::HttpCrossOrigin => "http_cross_origin",
        }
    }

    /// Parses a capability from its stable ASCII key.
    #[must_use]
    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.as_str() == s)
    }

    /// All defined consent-gated capabilities.
    pub const ALL: &'static [Self] = &[
        Self::Camera,
        Self::Microphone,
        Self::Notifications,
        Self::WebView,
        Self::ClipboardRead,
        Self::HttpCrossOrigin,
    ];
}

/// Stored per-(origin, capability) authorization decision.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, ReprEnum)]
pub enum PermissionDecision {
    /// No decision recorded yet (host must prompt before granting).
    Prompt = 0,
    /// Explicitly granted for this origin.
    Granted = 1,
    /// Explicitly denied for this origin.
    Denied = 2,
}

impl PermissionDecision {
    const fn to_byte(self) -> u8 {
        self as u8
    }

    const fn from_byte(b: u8) -> Self {
        match Self::try_from_u8(b) {
            Some(d) => d,
            None => Self::Prompt,
        }
    }
}

/// Report returned by [`PermissionStore::clear_origin_data`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClearOriginReport {
    /// Number of capability decisions cleared.
    pub permissions_cleared: usize,
    /// Number of tracked `secure-store` `(prefixed_service, account)` entries deleted.
    pub secure_keys_deleted: usize,
    /// Whether the origin's `storage` directory existed and was removed.
    pub storage_dir_removed: bool,
    /// Whether the origin's `tmp` directory existed and was removed.
    pub tmp_dir_removed: bool,
}

#[derive(Default)]
struct PermissionCache {
    decisions: HashMap<String, BTreeMap<Capability, PermissionDecision>>,
    secure_keys: HashMap<String, BTreeSet<(String, String)>>,
}

enum KvWriteOp {
    Put {
        namespace: &'static str,
        key: Vec<u8>,
        val: Vec<u8>,
    },
    Delete {
        namespace: &'static str,
        key: Vec<u8>,
    },
}

/// Persisted per-origin permission and `secure-store` key registry backed by `nativeview-storage`.
/// Reads serve from an in-memory [`RwLock`] mirror with zero disk I/O; disk writes flush
/// asynchronously on a single background thread (`nv-perm-kv`) and drain cleanly on [`Drop`].
pub struct PermissionStore {
    cache: RwLock<PermissionCache>,
    writer_tx: Option<Sender<KvWriteOp>>,
    writer_thread: Option<JoinHandle<()>>,
    data_root: Option<PathBuf>,
}

impl Drop for PermissionStore {
    fn drop(&mut self) {
        self.writer_tx.take();
        if let Some(handle) = self.writer_thread.take() {
            let _ = handle.join();
        }
    }
}

/// Callback invoked during [`PermissionStore::clear_origin_data`] to delete each tracked
/// `(service, account)` entry from the host secure store.
pub type SecureStoreDeleter<'a> = &'a dyn Fn(&str, &str);

impl PermissionStore {
    /// Creates an in-memory [`PermissionStore`] (for unit tests and ephemeral sessions).
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            cache: RwLock::new(PermissionCache::default()),
            writer_tx: None,
            writer_thread: None,
            data_root: None,
        }
    }

    /// Opens or creates a disk-persisted [`PermissionStore`] rooted under `data_root`.
    ///
    /// Permissions WAL lives under `<data_root>/companion_meta`; per-origin sandboxes live under
    /// `<data_root>/origins/<origin_id>/{storage,tmp}`.
    #[must_use]
    pub fn with_data_root(data_root: impl Into<PathBuf>) -> Self {
        let root = data_root.into();
        let meta_dir = root.join("companion_meta");
        let mut kv = KvStoreManager::with_root_dir(meta_dir);
        let initial = load_permission_cache(&mut kv);
        let (tx, rx) = mpsc::channel::<KvWriteOp>();
        let writer_thread = thread::Builder::new()
            .name("nv-perm-kv".into())
            .spawn(move || {
                while let Ok(op) = rx.recv() {
                    match op {
                        KvWriteOp::Put { namespace, key, val } => {
                            if let Ok(store) = kv.get_or_open(namespace) {
                                let _ = store.put(&key, &val);
                            }
                        }
                        KvWriteOp::Delete { namespace, key } => {
                            if let Ok(store) = kv.get_or_open(namespace) {
                                let _ = store.delete(&key);
                            }
                        }
                    }
                }
            })
            .ok();
        Self {
            cache: RwLock::new(initial),
            writer_tx: writer_thread.as_ref().map(|_| tx),
            writer_thread,
            data_root: Some(root),
        }
    }

    #[inline]
    fn enqueue_write(&self, op: KvWriteOp) {
        if let Some(tx) = &self.writer_tx {
            let _ = tx.send(op);
        }
    }

    /// Returns the configured Companion data root, if disk-backed.
    #[must_use]
    pub fn data_root(&self) -> Option<&Path> {
        self.data_root.as_deref()
    }

    /// Returns `<data_root>/origins/<origin_id>/storage`, if disk-backed.
    #[must_use]
    pub fn origin_storage_dir(&self, origin: &OriginId) -> Option<PathBuf> {
        self.data_root
            .as_ref()
            .map(|r| r.join("origins").join(origin.as_hex()).join("storage"))
    }

    /// Returns `<data_root>/origins/<origin_id>/tmp`, if disk-backed.
    #[must_use]
    pub fn origin_tmp_dir(&self, origin: &OriginId) -> Option<PathBuf> {
        self.data_root
            .as_ref()
            .map(|r| r.join("origins").join(origin.as_hex()).join("tmp"))
    }

    /// Queries the persisted [`PermissionDecision`] for `(origin, cap)` without disk I/O.
    #[must_use]
    pub fn decision(&self, origin: &OriginId, cap: Capability) -> PermissionDecision {
        let guard = self.cache.read().unwrap_or_else(|e| e.into_inner());
        guard
            .decisions
            .get(origin.as_hex())
            .and_then(|caps| caps.get(&cap))
            .copied()
            .unwrap_or(PermissionDecision::Prompt)
    }

    /// Sets and asynchronously persists the [`PermissionDecision`] for `(origin, cap)`.
    pub fn set_decision(&self, origin: &OriginId, cap: Capability, decision: PermissionDecision) {
        {
            let mut guard = self.cache.write().unwrap_or_else(|e| e.into_inner());
            if decision == PermissionDecision::Prompt {
                if let Some(caps) = guard.decisions.get_mut(origin.as_hex()) {
                    caps.remove(&cap);
                    if caps.is_empty() {
                        guard.decisions.remove(origin.as_hex());
                    }
                }
            } else {
                guard
                    .decisions
                    .entry(origin.as_hex().to_owned())
                    .or_default()
                    .insert(cap, decision);
            }
        }
        let key = perm_key(origin, cap);
        if decision == PermissionDecision::Prompt {
            self.enqueue_write(KvWriteOp::Delete {
                namespace: NS_PERMISSIONS,
                key,
            });
        } else {
            self.enqueue_write(KvWriteOp::Put {
                namespace: NS_PERMISSIONS,
                key,
                val: vec![decision.to_byte()],
            });
        }
    }

    /// Grants `(origin, cap)`.
    pub fn grant(&self, origin: &OriginId, cap: Capability) {
        self.set_decision(origin, cap, PermissionDecision::Granted);
    }

    /// Denies `(origin, cap)`.
    pub fn deny(&self, origin: &OriginId, cap: Capability) {
        self.set_decision(origin, cap, PermissionDecision::Denied);
    }

    /// Lists all non-`Prompt` decisions recorded for `origin` without disk I/O.
    #[must_use]
    pub fn list_decisions(&self, origin: &OriginId) -> BTreeMap<Capability, PermissionDecision> {
        let guard = self.cache.read().unwrap_or_else(|e| e.into_inner());
        guard
            .decisions
            .get(origin.as_hex())
            .cloned()
            .unwrap_or_default()
    }

    /// Records a rewritten `secure-store` `(prefixed_service, account)` entry owned by `origin`
    /// so [`Self::clear_origin_data`] can deterministically delete every secret.
    pub fn record_secure_key(&self, origin: &OriginId, prefixed_service: &str, account: &str) {
        {
            let mut guard = self.cache.write().unwrap_or_else(|e| e.into_inner());
            guard
                .secure_keys
                .entry(origin.as_hex().to_owned())
                .or_default()
                .insert((prefixed_service.to_owned(), account.to_owned()));
        }
        let key = secure_index_key(origin, prefixed_service, account);
        let mut val = Vec::with_capacity(8 + prefixed_service.len() + account.len());
        val.extend_from_slice(&(prefixed_service.len() as u32).to_le_bytes());
        val.extend_from_slice(prefixed_service.as_bytes());
        val.extend_from_slice(&(account.len() as u32).to_le_bytes());
        val.extend_from_slice(account.as_bytes());
        self.enqueue_write(KvWriteOp::Put {
            namespace: NS_SECURE_INDEX,
            key,
            val,
        });
    }

    /// Removes a tracked `secure-store` key from the origin's index.
    pub fn forget_secure_key(&self, origin: &OriginId, prefixed_service: &str, account: &str) {
        {
            let mut guard = self.cache.write().unwrap_or_else(|e| e.into_inner());
            if let Some(keys) = guard.secure_keys.get_mut(origin.as_hex()) {
                keys.remove(&(prefixed_service.to_owned(), account.to_owned()));
                if keys.is_empty() {
                    guard.secure_keys.remove(origin.as_hex());
                }
            }
        }
        let key = secure_index_key(origin, prefixed_service, account);
        self.enqueue_write(KvWriteOp::Delete {
            namespace: NS_SECURE_INDEX,
            key,
        });
    }

    /// Lists all tracked `secure-store` `(prefixed_service, account)` pairs for `origin` without disk I/O.
    #[must_use]
    pub fn tracked_secure_keys(&self, origin: &OriginId) -> Vec<(String, String)> {
        let guard = self.cache.read().unwrap_or_else(|e| e.into_inner());
        guard
            .secure_keys
            .get(origin.as_hex())
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Removes all in-memory permission decisions and tracked secure keys for `origin` and
    /// enqueues their asynchronous KV deletion. Returns `(permissions_cleared, tracked_keys)`
    /// so callers can offload Keychain IPC and directory deletion to a background thread.
    #[must_use]
    pub fn take_origin_for_clear(&self, origin: &OriginId) -> (usize, Vec<(String, String)>) {
        let (cleared_caps, tracked_keys) = {
            let mut guard = self.cache.write().unwrap_or_else(|e| e.into_inner());
            let caps = guard
                .decisions
                .remove(origin.as_hex())
                .map(|m| m.into_keys().collect::<Vec<_>>())
                .unwrap_or_default();
            let keys = guard
                .secure_keys
                .remove(origin.as_hex())
                .map(|s| s.into_iter().collect::<Vec<_>>())
                .unwrap_or_default();
            (caps, keys)
        };
        for cap in &cleared_caps {
            self.enqueue_write(KvWriteOp::Delete {
                namespace: NS_PERMISSIONS,
                key: perm_key(origin, *cap),
            });
        }
        for (svc, acct) in &tracked_keys {
            self.enqueue_write(KvWriteOp::Delete {
                namespace: NS_SECURE_INDEX,
                key: secure_index_key(origin, svc, acct),
            });
        }
        (cleared_caps.len(), tracked_keys)
    }

    /// Removes per-origin `storage` and `tmp` directories on disk.
    #[must_use]
    pub fn remove_origin_dirs(&self, origin: &OriginId) -> (bool, bool) {
        let storage_removed = self
            .origin_storage_dir(origin)
            .is_some_and(|dir| dir.exists() && fs::remove_dir_all(&dir).is_ok());
        let tmp_removed = self
            .origin_tmp_dir(origin)
            .is_some_and(|dir| dir.exists() && fs::remove_dir_all(&dir).is_ok());
        (storage_removed, tmp_removed)
    }

    /// Deterministically clears all permissions, origin `storage` dir, origin `tmp` dir, and
    /// tracked `secure-store` keys for `origin`.
    pub fn clear_origin_data(
        &self,
        origin: &OriginId,
        secure_deleter: Option<SecureStoreDeleter<'_>>,
    ) -> ClearOriginReport {
        let (permissions_cleared, keys) = self.take_origin_for_clear(origin);
        let mut secure_keys_deleted = 0;
        for (svc, acct) in &keys {
            if let Some(deleter) = secure_deleter {
                deleter(svc, acct);
            }
            secure_keys_deleted += 1;
        }
        let (storage_dir_removed, tmp_dir_removed) = self.remove_origin_dirs(origin);
        ClearOriginReport {
            permissions_cleared,
            secure_keys_deleted,
            storage_dir_removed,
            tmp_dir_removed,
        }
    }
}

fn load_permission_cache(kv: &mut KvStoreManager) -> PermissionCache {
    let mut cache = PermissionCache::default();
    if let Ok(store) = kv.get_or_open(NS_PERMISSIONS) {
        for entry in store.scan_prefix(b"", u32::MAX) {
            if entry.value.is_empty() {
                continue;
            }
            let Ok(key_str) = core::str::from_utf8(&entry.key) else {
                continue;
            };
            let Some((origin_hex, cap_key)) = key_str.split_once(':') else {
                continue;
            };
            let Some(cap) = Capability::from_key(cap_key) else {
                continue;
            };
            let decision = PermissionDecision::from_byte(entry.value[0]);
            if decision != PermissionDecision::Prompt {
                cache
                    .decisions
                    .entry(origin_hex.to_owned())
                    .or_default()
                    .insert(cap, decision);
            }
        }
    }
    if let Ok(store) = kv.get_or_open(NS_SECURE_INDEX) {
        for entry in store.scan_prefix(b"", u32::MAX) {
            let Ok(key_str) = core::str::from_utf8(&entry.key) else {
                continue;
            };
            let Some((origin_hex, _)) = key_str.split_once(':') else {
                continue;
            };
            if let Some(pair) = decode_secure_index_val(&entry.value) {
                cache
                    .secure_keys
                    .entry(origin_hex.to_owned())
                    .or_default()
                    .insert(pair);
            }
        }
    }
    cache
}

fn perm_key(origin: &OriginId, cap: Capability) -> Vec<u8> {
    format!("{}:{}", origin.as_hex(), cap.as_str()).into_bytes()
}

fn secure_index_key(origin: &OriginId, prefixed_service: &str, account: &str) -> Vec<u8> {
    format!("{}:{}\0{}", origin.as_hex(), prefixed_service, account).into_bytes()
}

fn decode_secure_index_val(bytes: &[u8]) -> Option<(String, String)> {
    if bytes.len() < 8 {
        return None;
    }
    let s_len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let rest = bytes.get(4..)?;
    let svc = core::str::from_utf8(rest.get(..s_len)?).ok()?;
    let after_svc = rest.get(s_len..)?;
    if after_svc.len() < 4 {
        return None;
    }
    let a_len = u32::from_le_bytes([after_svc[0], after_svc[1], after_svc[2], after_svc[3]]) as usize;
    let acct = core::str::from_utf8(after_svc.get(4..4 + a_len)?).ok()?;
    Some((svc.to_owned(), acct.to_owned()))
}
