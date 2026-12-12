//! Persistent per-origin [`PermissionStore`] backed by `nativeview-storage` (`KvStoreManager`),
//! plus tracked `secure-store` key index and deterministic `clear_origin_data`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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

/// Persisted per-origin permission and `secure-store` key registry backed by `nativeview-storage`.
pub struct PermissionStore {
    kv: Mutex<KvStoreManager>,
    data_root: Option<PathBuf>,
}

/// Callback invoked during [`PermissionStore::clear_origin_data`] to delete each tracked
/// `(service, account)` entry from the host secure store.
pub type SecureStoreDeleter<'a> = &'a dyn Fn(&str, &str);

impl PermissionStore {
    /// Creates an in-memory [`PermissionStore`] (for unit tests and ephemeral sessions).
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            kv: Mutex::new(KvStoreManager::in_memory()),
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
        Self {
            kv: Mutex::new(KvStoreManager::with_root_dir(meta_dir)),
            data_root: Some(root),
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

    /// Queries the persisted [`PermissionDecision`] for `(origin, cap)`.
    #[must_use]
    pub fn decision(&self, origin: &OriginId, cap: Capability) -> PermissionDecision {
        let key = perm_key(origin, cap);
        let mut guard = self.kv.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(store) = guard.get_or_open(NS_PERMISSIONS) else {
            return PermissionDecision::Prompt;
        };
        match store.get_ref(&key) {
            Ok(Some(bytes)) if !bytes.is_empty() => PermissionDecision::from_byte(bytes[0]),
            _ => PermissionDecision::Prompt,
        }
    }

    /// Sets and persists the [`PermissionDecision`] for `(origin, cap)`.
    pub fn set_decision(&self, origin: &OriginId, cap: Capability, decision: PermissionDecision) {
        let key = perm_key(origin, cap);
        let mut guard = self.kv.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(store) = guard.get_or_open(NS_PERMISSIONS) {
            if decision == PermissionDecision::Prompt {
                let _ = store.delete(&key);
            } else {
                let _ = store.put(&key, &[decision.to_byte()]);
            }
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

    /// Lists all non-`Prompt` decisions recorded for `origin`.
    #[must_use]
    pub fn list_decisions(&self, origin: &OriginId) -> BTreeMap<Capability, PermissionDecision> {
        let mut out = BTreeMap::new();
        for &cap in Capability::ALL {
            let d = self.decision(origin, cap);
            if d != PermissionDecision::Prompt {
                out.insert(cap, d);
            }
        }
        out
    }

    /// Records a rewritten `secure-store` `(prefixed_service, account)` entry owned by `origin`
    /// so [`Self::clear_origin_data`] can deterministically delete every secret.
    pub fn record_secure_key(&self, origin: &OriginId, prefixed_service: &str, account: &str) {
        let key = secure_index_key(origin, prefixed_service, account);
        let mut val = Vec::with_capacity(8 + prefixed_service.len() + account.len());
        val.extend_from_slice(&(prefixed_service.len() as u32).to_le_bytes());
        val.extend_from_slice(prefixed_service.as_bytes());
        val.extend_from_slice(&(account.len() as u32).to_le_bytes());
        val.extend_from_slice(account.as_bytes());
        let mut guard = self.kv.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(store) = guard.get_or_open(NS_SECURE_INDEX) {
            let _ = store.put(&key, &val);
        }
    }

    /// Removes a tracked `secure-store` key from the origin's index.
    pub fn forget_secure_key(&self, origin: &OriginId, prefixed_service: &str, account: &str) {
        let key = secure_index_key(origin, prefixed_service, account);
        let mut guard = self.kv.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(store) = guard.get_or_open(NS_SECURE_INDEX) {
            let _ = store.delete(&key);
        }
    }

    /// Lists all tracked `secure-store` `(prefixed_service, account)` pairs for `origin`.
    #[must_use]
    pub fn tracked_secure_keys(&self, origin: &OriginId) -> Vec<(String, String)> {
        let prefix = format!("{}:", origin.as_hex());
        let mut guard = self.kv.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(store) = guard.get_or_open(NS_SECURE_INDEX) else {
            return Vec::new();
        };
        let entries = store.scan_prefix(prefix.as_bytes(), u32::MAX);
        let mut out = Vec::with_capacity(entries.len());
        for entry in entries {
            if let Some(pair) = decode_secure_index_val(&entry.value) {
                out.push(pair);
            }
        }
        out
    }

    /// Deterministically clears all permissions, origin `storage` dir, origin `tmp` dir, and
    /// tracked `secure-store` keys for `origin`.
    pub fn clear_origin_data(
        &self,
        origin: &OriginId,
        secure_deleter: Option<SecureStoreDeleter<'_>>,
    ) -> ClearOriginReport {
        let mut report = ClearOriginReport::default();

        // 1. Clear all capability permissions.
        {
            let mut guard = self.kv.lock().unwrap_or_else(|e| e.into_inner());
            if let Ok(store) = guard.get_or_open(NS_PERMISSIONS) {
                for &cap in Capability::ALL {
                    if store.delete(&perm_key(origin, cap)).unwrap_or(false) {
                        report.permissions_cleared += 1;
                    }
                }
            }
        }

        // 2. Delete all tracked secure-store keys and clear index.
        let keys = self.tracked_secure_keys(origin);
        for (svc, acct) in &keys {
            if let Some(deleter) = secure_deleter {
                deleter(svc, acct);
            }
            self.forget_secure_key(origin, svc, acct);
            report.secure_keys_deleted += 1;
        }

        // 3. Remove per-origin storage and tmp directories on disk.
        if let Some(storage_dir) = self.origin_storage_dir(origin)
            && storage_dir.exists()
            && fs::remove_dir_all(&storage_dir).is_ok()
        {
            report.storage_dir_removed = true;
        }
        if let Some(tmp_dir) = self.origin_tmp_dir(origin)
            && tmp_dir.exists()
            && fs::remove_dir_all(&tmp_dir).is_ok()
        {
            report.tmp_dir_removed = true;
        }

        report
    }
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
