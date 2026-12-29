//! Cold-restart [`PathStorage`] backends (`MemoryPathStorage`, `wasm32` `WebPathStorage`),
//! [`PathPersistence`] config, hex framing helpers, and router restoration utilities.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::route::Routable;

use super::path::{NavigationPath, PathLimits, DEFAULT_MAX_PATH_BYTES};
use super::RouteEntry;

/// Pluggable persistence backend for cold-restart [`NavigationPath`] storage.
pub trait PathStorage {
    /// Loads previously persisted bytes under `key`, if present.
    fn load(&self, key: &str) -> Option<Vec<u8>>;
    /// Saves `bytes` under `key`, returning whether persistence succeeded.
    fn save(&self, key: &str, bytes: &[u8]) -> bool;
    /// Deletes any persisted entry stored under `key`.
    fn remove(&self, key: &str);
}

/// Deterministic in-memory [`PathStorage`] usable on all targets and in tests.
#[derive(Debug, Clone, Default)]
pub struct MemoryPathStorage(Rc<RefCell<BTreeMap<String, Vec<u8>>>>);

impl MemoryPathStorage {
    /// Creates an empty in-memory persistence store.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns whether `key` currently holds persisted bytes.
    pub fn contains_key(&self, key: &str) -> bool {
        self.0.borrow().contains_key(key)
    }

    /// Clears all stored entries.
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

impl PathStorage for MemoryPathStorage {
    fn load(&self, key: &str) -> Option<Vec<u8>> {
        self.0.borrow().get(key).cloned()
    }

    fn save(&self, key: &str, bytes: &[u8]) -> bool {
        self.0.borrow_mut().insert(key.to_owned(), bytes.to_vec());
        true
    }

    fn remove(&self, key: &str) {
        self.0.borrow_mut().remove(key);
    }
}

/// Encodes binary bytes as compact lowercase ASCII hex for text-only storage APIs (`Storage`).
pub fn encode_path_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Decodes ASCII hex text produced by [`encode_path_hex`]; returns `None` on malformed input or
/// when decoded byte length exceeds `max_bytes`.
pub fn decode_path_hex(raw: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let bytes = raw.as_bytes();
    if !bytes.len().is_multiple_of(2) || bytes.len() / 2 > max_bytes {
        return None;
    }
    let hex_val = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = hex_val(pair[0])?;
        let lo = hex_val(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

/// Browser `localStorage` / `sessionStorage` [`PathStorage`] helper on `wasm32`.
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
#[derive(Clone)]
pub struct WebPathStorage {
    storage: web_sys::Storage,
    max_bytes: usize,
}

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
impl WebPathStorage {
    /// Wraps `window.localStorage` with [`DEFAULT_MAX_PATH_BYTES`] cap.
    pub fn local_storage() -> Option<Self> {
        let storage = web_sys::window()?.local_storage().ok()??;
        Some(Self {
            storage,
            max_bytes: DEFAULT_MAX_PATH_BYTES,
        })
    }

    /// Wraps `window.sessionStorage` with [`DEFAULT_MAX_PATH_BYTES`] cap.
    pub fn session_storage() -> Option<Self> {
        let storage = web_sys::window()?.session_storage().ok()??;
        Some(Self {
            storage,
            max_bytes: DEFAULT_MAX_PATH_BYTES,
        })
    }

    /// Overrides the maximum decoded payload size cap.
    #[inline]
    pub fn with_max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes;
        self
    }
}

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
impl PathStorage for WebPathStorage {
    fn load(&self, key: &str) -> Option<Vec<u8>> {
        let raw = self.storage.get_item(key).ok()??;
        decode_path_hex(&raw, self.max_bytes)
    }

    fn save(&self, key: &str, bytes: &[u8]) -> bool {
        if bytes.len() > self.max_bytes {
            return false;
        }
        self.storage.set_item(key, &encode_path_hex(bytes)).is_ok()
    }

    fn remove(&self, key: &str) {
        let _ = self.storage.remove_item(key);
    }
}

/// Persistence configuration attaching a [`PathStorage`] to a router provider.
#[derive(Clone)]
pub struct PathPersistence {
    /// Storage key used to load and save the serialized [`NavigationPath`].
    pub key: String,
    /// Expected application schema version; mismatches fall back cleanly to the initial route.
    pub schema_version: u32,
    /// Size and depth limits enforced on save and restore.
    pub limits: PathLimits,
    /// Pluggable persistence backend.
    pub storage: Rc<dyn PathStorage>,
}

impl PathPersistence {
    /// Creates a [`PathPersistence`] with default [`PathLimits`].
    pub fn new(
        key: impl Into<String>,
        schema_version: u32,
        storage: impl PathStorage + 'static,
    ) -> Self {
        let _ = DEFAULT_MAX_PATH_BYTES;
        Self {
            key: key.into(),
            schema_version,
            limits: PathLimits::default(),
            storage: Rc::new(storage),
        }
    }

    /// Overrides size and depth limits.
    #[inline]
    pub fn with_limits(mut self, limits: PathLimits) -> Self {
        self.limits = limits;
        self
    }
}

/// Reconstructed `(entries, cursor, modals, next_entry_id)` tuple returned by
/// [`build_entries_from_path`].
pub(super) type RestoredPathEntries<R> = (Vec<RouteEntry<R>>, usize, Vec<RouteEntry<R>>, u64);

/// Builds [`RouteEntry`] slices from a decoded [`NavigationPath`], preserving instance IDs, shared
/// nested parent frame views, and modals.
pub(super) fn build_entries_from_path<R: Routable>(
    path: NavigationPath<R>,
    start_id: u64,
) -> Option<RestoredPathEntries<R>> {
    if path.entries.is_empty() || path.cursor >= path.entries.len() {
        return None;
    }
    let mut next_id = start_id;
    let mut entries = Vec::with_capacity(path.entries.len());
    for item in path.entries {
        let entry =
            RouteEntry::following_with_id(next_id, item.route, item.instance_id, entries.last());
        next_id = next_id.saturating_add(1);
        entries.push(entry);
    }
    let mut modals = Vec::with_capacity(path.modals.len());
    for item in path.modals {
        let entry = RouteEntry::following_with_id(next_id, item.route, item.instance_id, None);
        next_id = next_id.saturating_add(1);
        modals.push(entry);
    }
    Some((entries, path.cursor, modals, next_id))
}
