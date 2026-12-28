//! Binary automatic form draft persistence (`NV_FORM_DRAFT_V02`), pluggable
//! [`FormDraftStorage`] backends (shared-registry crash-atomic [`NativeFileFormDraftStorage`] over
//! [`nativeview_engine::StateFile`], Web [`StringKeyValueFormDraftStorage`] / `localStorage`, and
//! deterministic [`MemoryFormDraftStorage`]), and [`FormController`].

mod backends;
pub(crate) mod codec;
pub mod scope;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use nativeview_codec::CodecError;

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub use self::backends::BrowserLocalStorageFormDraftStorage;
pub use self::backends::NativeFileFormDraftStorage;
pub use crate::form::draft_scope::{
    DEFAULT_FORM_DRAFT_TTL_MS, DraftMetadata, DraftPolicy, DraftScope, DraftSyncEvent,
    DraftSyncSubscription, FORM_DRAFT_V2_MAGIC, FORM_DRAFT_V2_SCHEMA_VERSION, FormDraftSyncHub,
    TypedFormDraft, current_epoch_ms, decode_typed_form_draft, encode_typed_form_draft,
    filter_draft_fields, load_typed_draft_with_ttl,
};
pub use crate::form_controller::FormController;

/// Self-documenting binary envelope header for persisted unsaved form drafts (`NV_FORM_DRAFT_V02`).
pub const FORM_DRAFT_MAGIC: &[u8; 17] = FORM_DRAFT_V2_MAGIC;

/// Binary envelope schema version (`2`).
pub const FORM_DRAFT_SCHEMA_VERSION: u32 = FORM_DRAFT_V2_SCHEMA_VERSION;

/// Storage key prefix used by string key-value backends (`localStorage`, `WebSnapshotStore`).
pub const FORM_DRAFT_KEY_PREFIX: &str = "nv:form-draft:";

/// Text framing prefix used when storing binary `NV_FORM_DRAFT_V02` inside string KV stores.
const FORM_DRAFT_TEXT_PREFIX: &str = "NV_FORM_DRAFT_V2|";

const B64_ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64_into(bytes: &[u8], out: &mut String) {
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(B64_ALPHA[((n >> 18) & 0x3f) as usize] as char);
        out.push(B64_ALPHA[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64_ALPHA[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64_ALPHA[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let raw = input.as_bytes();
    if raw.len() > MAX_FORM_DRAFT_BASE64_LEN || !raw.len().is_multiple_of(4) {
        return None;
    }
    let val = |b: u8| match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut out = Vec::with_capacity((raw.len() / 4) * 3);
    let mut chunks = raw.as_chunks::<4>().0.iter().peekable();
    while let Some(c) = chunks.next() {
        let is_last = chunks.peek().is_none();
        let (a, b) = (val(c[0])?, val(c[1])?);
        match (c[2], c[3]) {
            (b'=', b'=') if is_last && (b & 0x0f) == 0 => out.push((a << 2) | (b >> 4)),
            (c2, b'=') if is_last => {
                let v2 = val(c2)?;
                if (v2 & 0x03) != 0 {
                    return None;
                }
                out.push((a << 2) | (b >> 4));
                out.push((b << 4) | (v2 >> 2));
            }
            (c2, c3) => {
                let (v2, v3) = (val(c2)?, val(c3)?);
                out.push((a << 2) | (b >> 4));
                out.push((b << 4) | (v2 >> 2));
                out.push((v2 << 6) | v3);
            }
        }
    }
    Some(out)
}

/// Default maximum size (128 KiB) for one serialized form draft payload.
pub const DEFAULT_MAX_FORM_DRAFT_BYTES: usize = 128 * 1024;

/// Longest base64 text that can decode to a [`DEFAULT_MAX_FORM_DRAFT_BYTES`] envelope.
const MAX_FORM_DRAFT_BASE64_LEN: usize = DEFAULT_MAX_FORM_DRAFT_BYTES.div_ceil(3) * 4;

/// Errors returned by [`FormDraftStorage`] and [`FormDraftStore`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormDraftError {
    /// Serialized draft payload exceeded the configured byte ceiling.
    SizeLimitExceeded {
        /// Actual encoded byte length.
        bytes: usize,
        /// Configured maximum byte limit.
        limit: usize,
    },
    /// Backing storage rejected the write due to quota exhaustion.
    StorageQuotaExceeded,
    /// Backing storage is unavailable in the current environment.
    StorageUnavailable,
    /// Underlying I/O or codec persistence failure.
    Persistence(String),
}

impl fmt::Display for FormDraftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SizeLimitExceeded { bytes, limit } => {
                write!(f, "form draft size {bytes} exceeds limit {limit}")
            }
            Self::StorageQuotaExceeded => write!(f, "form draft storage quota exceeded"),
            Self::StorageUnavailable => write!(f, "form draft storage unavailable"),
            Self::Persistence(msg) => write!(f, "form draft persistence error: {msg}"),
        }
    }
}

impl std::error::Error for FormDraftError {}

/// Encodes flat string `fields` into the canonical XXH64-checksummed `NV_FORM_DRAFT_V02` binary
/// blob (zero legacy V01 duplication).
pub fn encode_form_draft(fields: &BTreeMap<String, String>) -> Result<Vec<u8>, CodecError> {
    let policy = DraftPolicy::default()
        .with_ttl_ms(None)
        .with_strip_secrets(false);
    crate::form::draft_scope::encode_string_entries_v2(fields, DraftMetadata::default(), &policy)
}

/// Strictly decodes and verifies an `NV_FORM_DRAFT_V02` binary draft blob into a flat string map.
pub fn decode_form_draft(bytes: &[u8]) -> Option<BTreeMap<String, String>> {
    let typed = decode_typed_form_draft(bytes)?;
    Some(
        typed
            .fields
            .into_iter()
            .map(|(k, v)| (k, v.to_wire_string()))
            .collect(),
    )
}

/// Concurrency atomicity guarantee advertised by a [`FormDraftStorage`] backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftStorageAtomicity {
    /// Backend executes [`FormDraftStorage::compare_and_save_draft`] and
    /// [`FormDraftStorage::compare_and_clear_draft`] under one serialized lock/transaction.
    Atomic,
    /// Backend has no cross-tab OS/browser mutex (e.g. synchronous Web `localStorage`) and uses
    /// best-effort pre-check + post-write read-back conflict detection instead.
    BestEffort,
}

/// Pluggable persistence backend for [`FormDraftStore`] and [`FormController`].
pub trait FormDraftStorage {
    /// Loads raw persisted draft bytes for `key`, if present.
    fn load_draft(&self, key: &str) -> Option<Vec<u8>>;
    /// Persists raw draft `bytes` under `key`.
    fn save_draft(&mut self, key: &str, bytes: &[u8]) -> Result<(), FormDraftError>;
    /// Deletes any persisted draft stored under `key`.
    fn clear_draft(&mut self, key: &str);
    /// Advertises whether compare-and-save / compare-and-clear execute atomically under a lock.
    fn atomicity(&self) -> DraftStorageAtomicity {
        DraftStorageAtomicity::BestEffort
    }
    /// Evaluates `should_write(existing_bytes)` and writes `bytes` (under the backend's lock when
    /// [`DraftStorageAtomicity::Atomic`]). Returns `Ok(true)` if written, `Ok(false)` if declined.
    fn compare_and_save_draft(
        &mut self,
        key: &str,
        bytes: &[u8],
        should_write: &mut dyn FnMut(Option<&[u8]>) -> bool,
    ) -> Result<bool, FormDraftError> {
        let existing = self.load_draft(key);
        if !should_write(existing.as_deref()) {
            return Ok(false);
        }
        self.save_draft(key, bytes)?;
        Ok(true)
    }
    /// Conditionally clears `key` ONLY when the backend is [`DraftStorageAtomicity::Atomic`] and
    /// `should_clear(existing_bytes)` returns `true` under the storage lock. [`DraftStorageAtomicity::BestEffort`]
    /// backends return `false` without performing a destructive unserialized delete.
    fn compare_and_clear_draft(
        &mut self,
        key: &str,
        should_clear: &mut dyn FnMut(Option<&[u8]>) -> bool,
    ) -> bool {
        if self.atomicity() != DraftStorageAtomicity::Atomic {
            return false;
        }
        let existing = self.load_draft(key);
        if !should_clear(existing.as_deref()) {
            return false;
        }
        self.clear_draft(key);
        true
    }
}

/// Deterministic in-memory [`FormDraftStorage`] for tests and ephemeral forms.
#[derive(Debug, Clone, Default)]
pub struct MemoryFormDraftStorage {
    entries: BTreeMap<String, Vec<u8>>,
}

impl MemoryFormDraftStorage {
    /// Creates an empty in-memory draft storage.
    pub fn new() -> Self {
        Self::default()
    }
    /// Returns the number of stored draft entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    /// Returns `true` when no drafts are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl FormDraftStorage for MemoryFormDraftStorage {
    fn load_draft(&self, key: &str) -> Option<Vec<u8>> {
        self.entries.get(key).cloned()
    }
    fn save_draft(&mut self, key: &str, bytes: &[u8]) -> Result<(), FormDraftError> {
        self.entries.insert(key.to_owned(), bytes.to_vec());
        Ok(())
    }
    fn clear_draft(&mut self, key: &str) {
        self.entries.remove(key);
    }
    fn atomicity(&self) -> DraftStorageAtomicity {
        DraftStorageAtomicity::Atomic
    }
    fn compare_and_save_draft(
        &mut self,
        key: &str,
        bytes: &[u8],
        should_write: &mut dyn FnMut(Option<&[u8]>) -> bool,
    ) -> Result<bool, FormDraftError> {
        if !should_write(self.entries.get(key).map(Vec::as_slice)) {
            return Ok(false);
        }
        self.entries.insert(key.to_owned(), bytes.to_vec());
        Ok(true)
    }
    fn compare_and_clear_draft(
        &mut self,
        key: &str,
        should_clear: &mut dyn FnMut(Option<&[u8]>) -> bool,
    ) -> bool {
        if !should_clear(self.entries.get(key).map(Vec::as_slice)) {
            return false;
        }
        self.entries.remove(key);
        true
    }
}

impl<S: FormDraftStorage> FormDraftStorage for Rc<RefCell<S>> {
    fn load_draft(&self, key: &str) -> Option<Vec<u8>> {
        self.borrow().load_draft(key)
    }
    fn save_draft(&mut self, key: &str, bytes: &[u8]) -> Result<(), FormDraftError> {
        self.borrow_mut().save_draft(key, bytes)
    }
    fn clear_draft(&mut self, key: &str) {
        self.borrow_mut().clear_draft(key);
    }
    fn atomicity(&self) -> DraftStorageAtomicity {
        self.borrow().atomicity()
    }
    fn compare_and_save_draft(
        &mut self,
        key: &str,
        bytes: &[u8],
        should_write: &mut dyn FnMut(Option<&[u8]>) -> bool,
    ) -> Result<bool, FormDraftError> {
        self.borrow_mut()
            .compare_and_save_draft(key, bytes, should_write)
    }
    fn compare_and_clear_draft(
        &mut self,
        key: &str,
        should_clear: &mut dyn FnMut(Option<&[u8]>) -> bool,
    ) -> bool {
        self.borrow_mut().compare_and_clear_draft(key, should_clear)
    }
}

/// Minimal string key-value store trait bridging `WebSnapshotStore` / `SnapshotStorage` /
/// browser `localStorage` into [`FormDraftStorage`] without circular crate dependencies.
pub trait StringKeyValueDraftBackend {
    /// Reads the string stored under `key`, if present.
    fn get_string(&self, key: &str) -> Option<String>;
    /// Writes `value` under `key`.
    fn set_string(&mut self, key: &str, value: &str) -> Result<(), FormDraftError>;
    /// Removes any value stored under `key`.
    fn remove_string(&mut self, key: &str);
}

/// Adapts any [`StringKeyValueDraftBackend`] into a binary [`FormDraftStorage`].
#[derive(Debug, Clone)]
pub struct StringKeyValueFormDraftStorage<S> {
    backend: S,
}

impl<S: StringKeyValueDraftBackend> StringKeyValueFormDraftStorage<S> {
    /// Wraps `backend` as a binary [`FormDraftStorage`].
    pub fn new(backend: S) -> Self {
        Self { backend }
    }
    /// Computes the namespaced storage key for `persist_key`.
    pub fn storage_key(persist_key: &str) -> String {
        format!("{FORM_DRAFT_KEY_PREFIX}{persist_key}")
    }
    /// Returns a shared reference to the underlying string KV backend.
    pub fn inner(&self) -> &S {
        &self.backend
    }
    /// Returns a mutable reference to the underlying string KV backend.
    pub fn inner_mut(&mut self) -> &mut S {
        &mut self.backend
    }
}

impl<S: StringKeyValueDraftBackend> FormDraftStorage for StringKeyValueFormDraftStorage<S> {
    fn load_draft(&self, key: &str) -> Option<Vec<u8>> {
        let raw = self.backend.get_string(&Self::storage_key(key))?;
        let b64 = raw.strip_prefix(FORM_DRAFT_TEXT_PREFIX)?;
        // Reject oversized payloads BEFORE allocating the decode buffer: no valid envelope can
        // exceed `DEFAULT_MAX_FORM_DRAFT_BYTES` once decoded.
        if b64.len() > MAX_FORM_DRAFT_BASE64_LEN {
            return None;
        }
        decode_base64(b64)
    }

    fn save_draft(&mut self, key: &str, bytes: &[u8]) -> Result<(), FormDraftError> {
        let mut encoded =
            String::with_capacity(FORM_DRAFT_TEXT_PREFIX.len() + bytes.len().div_ceil(3) * 4);
        encoded.push_str(FORM_DRAFT_TEXT_PREFIX);
        encode_base64_into(bytes, &mut encoded);
        self.backend.set_string(&Self::storage_key(key), &encoded)
    }

    fn clear_draft(&mut self, key: &str) {
        self.backend.remove_string(&Self::storage_key(key));
    }

    fn atomicity(&self) -> DraftStorageAtomicity {
        DraftStorageAtomicity::BestEffort
    }

    fn compare_and_save_draft(
        &mut self,
        key: &str,
        bytes: &[u8],
        should_write: &mut dyn FnMut(Option<&[u8]>) -> bool,
    ) -> Result<bool, FormDraftError> {
        // String KV backends (such as browser `localStorage`) have no synchronous cross-tab mutex:
        // check before writing, then read back to detect a concurrent tab winner honestly.
        let existing = self.load_draft(key);
        if !should_write(existing.as_deref()) {
            return Ok(false);
        }
        self.save_draft(key, bytes)?;
        let observed = self.load_draft(key);
        Ok(observed.as_deref() == Some(bytes))
    }
}

/// High-level typed draft store enforcing size guards and `NV_FORM_DRAFT_V02` encoding.
pub struct FormDraftStore<S: FormDraftStorage> {
    storage: S,
    max_bytes: usize,
}

impl<S: FormDraftStorage> FormDraftStore<S> {
    /// Creates a draft store backed by `storage` with [`DEFAULT_MAX_FORM_DRAFT_BYTES`].
    pub fn new(storage: S) -> Self {
        Self {
            storage,
            max_bytes: DEFAULT_MAX_FORM_DRAFT_BYTES,
        }
    }
    /// Overrides the maximum permitted serialized draft size in bytes.
    pub fn with_max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes;
        self
    }
    /// Returns a shared reference to the underlying [`FormDraftStorage`].
    pub fn storage(&self) -> &S {
        &self.storage
    }
    /// Returns a mutable reference to the underlying [`FormDraftStorage`].
    pub fn storage_mut(&mut self) -> &mut S {
        &mut self.storage
    }

    /// Encodes and saves `fields` under `persist_key`, returning the encoded byte length.
    pub fn save_fields(
        &mut self,
        persist_key: &str,
        fields: &BTreeMap<String, String>,
    ) -> Result<usize, FormDraftError> {
        let encoded = encode_form_draft(fields).map_err(|err| match err {
            CodecError::LenOverflow { len, .. } => FormDraftError::SizeLimitExceeded {
                bytes: len,
                limit: self.max_bytes,
            },
            other => FormDraftError::Persistence(other.to_string()),
        })?;
        if encoded.len() > self.max_bytes {
            return Err(FormDraftError::SizeLimitExceeded {
                bytes: encoded.len(),
                limit: self.max_bytes,
            });
        }
        self.storage.save_draft(persist_key, &encoded)?;
        Ok(encoded.len())
    }

    /// Loads and decodes persisted fields for `persist_key`, returning `None` if absent or corrupt.
    pub fn load_fields(&self, persist_key: &str) -> Option<BTreeMap<String, String>> {
        let bytes = self.storage.load_draft(persist_key)?;
        decode_form_draft(&bytes)
    }

    /// Deletes any persisted draft stored under `persist_key`.
    pub fn clear(&mut self, persist_key: &str) {
        self.storage.clear_draft(persist_key);
    }
}

type DefaultStorageFactory = Box<dyn Fn() -> Box<dyn FormDraftStorage> + Send + Sync>;
static DEFAULT_STORAGE_FACTORY: OnceLock<Mutex<Option<DefaultStorageFactory>>> = OnceLock::new();
static DEFAULT_NATIVE_DRAFT_PATH: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

/// Registers a process-wide persistent [`NativeFileFormDraftStorage`] file path used by
/// [`FormController::with_default_persistence`] on native targets.
pub fn set_default_native_draft_path(path: Option<PathBuf>) {
    let lock = DEFAULT_NATIVE_DRAFT_PATH.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = path;
    }
}

/// Returns the configured default native draft file path (also honors `NV_FORM_DRAFT_FILE`).
pub fn default_native_draft_path() -> Option<PathBuf> {
    if let Some(lock) = DEFAULT_NATIVE_DRAFT_PATH.get()
        && let Ok(guard) = lock.lock()
        && let Some(ref p) = *guard
    {
        return Some(p.clone());
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(env_path) = std::env::var("NV_FORM_DRAFT_FILE")
        && !env_path.trim().is_empty()
    {
        return Some(PathBuf::from(env_path));
    }
    None
}

/// Installs a custom process-wide default [`FormDraftStorage`] factory. Pass `None` to reset.
pub fn set_default_draft_storage_factory<F>(factory: Option<F>)
where
    F: Fn() -> Box<dyn FormDraftStorage> + Send + Sync + 'static,
{
    let lock = DEFAULT_STORAGE_FACTORY.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = factory.map(|f| Box::new(f) as DefaultStorageFactory);
    }
}

pub(crate) fn default_draft_storage() -> Box<dyn FormDraftStorage> {
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    if nativeview_style::PlatformKind::runtime().is_web()
        && let Some(ls) = BrowserLocalStorageFormDraftStorage::open()
    {
        return Box::new(StringKeyValueFormDraftStorage::new(ls));
    }
    if let Some(lock) = DEFAULT_STORAGE_FACTORY.get()
        && let Ok(guard) = lock.lock()
        && let Some(ref factory) = *guard
    {
        return factory();
    }
    if let Some(path) = default_native_draft_path()
        && let Ok(native_store) = NativeFileFormDraftStorage::open(path)
    {
        return Box::new(native_store);
    }
    Box::new(MemoryFormDraftStorage::new())
}

#[cfg(test)]
mod tests;
