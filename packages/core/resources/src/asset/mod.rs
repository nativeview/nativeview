//! Pluggable, capability-agnostic asset loading seam ([`AssetSource`]), the ordered
//! [`AssetSourceChain`] (with one process-wide instance), shared path handling, and built-in
//! memory/file sources.

#[cfg(not(target_arch = "wasm32"))]
mod fs;
mod path;

use std::collections::HashMap;
use std::fmt;
use std::ops::Deref;
use std::sync::{Arc, OnceLock, RwLock};

#[cfg(not(target_arch = "wasm32"))]
pub use fs::{read_bounded_file, read_contained_file, FileAssetSource};
pub use path::{decode_relative_asset_path, percent_decode_path, validate_relative_asset_path};

use crate::chain::ArcChain;

/// Default maximum asset size a source loads (`32 MiB`).
pub const DEFAULT_MAX_ASSET_BYTES: usize = 32 * 1024 * 1024;

/// Asset bytes: shared with the source (registered tables) or owned by the caller (file reads,
/// decoded `data:` URIs), so neither path copies the payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetBytes {
    Shared(Arc<[u8]>),
    Owned(Vec<u8>),
}

impl AssetBytes {
    /// The bytes as an owned buffer (copies only [`Self::Shared`] bytes).
    pub fn into_vec(self) -> Vec<u8> {
        match self {
            Self::Shared(bytes) => bytes.to_vec(),
            Self::Owned(bytes) => bytes,
        }
    }
}

impl Deref for AssetBytes {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        match self {
            Self::Shared(bytes) => bytes,
            Self::Owned(bytes) => bytes,
        }
    }
}

impl From<Vec<u8>> for AssetBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self::Owned(bytes)
    }
}

impl From<Arc<[u8]>> for AssetBytes {
    fn from(bytes: Arc<[u8]>) -> Self {
        Self::Shared(bytes)
    }
}

/// Bytes plus the optional media type (verbatim, including parameters such as
/// `image/rgba;width=2;height=2`) returned by an [`AssetSource`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetPayload {
    pub bytes: AssetBytes,
    pub media_type: Option<Arc<str>>,
}

impl AssetPayload {
    #[inline]
    pub fn new(bytes: impl Into<AssetBytes>) -> Self {
        Self { bytes: bytes.into(), media_type: None }
    }

    #[inline]
    pub fn with_media_type(bytes: impl Into<AssetBytes>, media_type: impl Into<Arc<str>>) -> Self {
        Self { bytes: bytes.into(), media_type: Some(media_type.into()) }
    }
}

/// Errors produced by an [`AssetSource`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetError {
    NotFound,
    InvalidUri(String),
    /// The URI's payload or path is not validly encoded (bad base64, non-UTF-8 path).
    InvalidEncoding,
    PathTraversal,
    /// The path names a FIFO, device, or directory rather than a regular file.
    NotRegularFile,
    TooLarge { size: usize, limit: usize },
    Io(String),
    Unsupported,
}

impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "asset not found"),
            Self::InvalidUri(msg) => write!(f, "invalid asset URI: {msg}"),
            Self::InvalidEncoding => write!(f, "invalid asset encoding"),
            Self::PathTraversal => write!(f, "asset path traversal rejected"),
            Self::NotRegularFile => write!(f, "asset is not a regular file"),
            Self::TooLarge { size, limit } => write!(f, "asset too large: {size} bytes exceeds limit of {limit} bytes"),
            Self::Io(msg) => write!(f, "asset I/O error: {msg}"),
            Self::Unsupported => write!(f, "unsupported asset URI"),
        }
    }
}

impl std::error::Error for AssetError {}

/// Capability-agnostic extension point for loading raw asset bytes from a URI (in-memory tables,
/// `data:` URIs, local `file://` paths, app bundles, OS standard directories, HTTP, etc.).
pub trait AssetSource: Send + Sync {
    /// Stable name; registering a source replaces any registered source with the same name.
    fn name(&self) -> &'static str;

    /// Cheap scheme check: `true` iff this source handles `uri`.
    fn can_load(&self, uri: &str) -> bool;

    /// Loads `uri`: `None` when this source does not handle it (checked once, here), otherwise the
    /// result.
    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>>;
}

/// Thread-safe in-memory [`AssetSource`] mapping exact URI keys to [`AssetPayload`]s.
#[derive(Default)]
pub struct MemoryAssetSource {
    entries: RwLock<HashMap<Arc<str>, AssetPayload>>,
}

impl fmt::Debug for MemoryAssetSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryAssetSource").field("len", &self.len()).finish()
    }
}

impl MemoryAssetSource {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, uri: impl Into<Arc<str>>, payload: AssetPayload) {
        self.entries.write().unwrap_or_else(|e| e.into_inner()).insert(uri.into(), payload);
    }

    pub fn remove(&self, uri: &str) -> Option<AssetPayload> {
        self.entries.write().unwrap_or_else(|e| e.into_inner()).remove(uri)
    }

    pub fn clear(&self) {
        self.entries.write().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn len(&self) -> usize {
        self.entries.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl AssetSource for MemoryAssetSource {
    fn name(&self) -> &'static str {
        "memory"
    }

    fn can_load(&self, uri: &str) -> bool {
        self.entries.read().unwrap_or_else(|e| e.into_inner()).contains_key(uri)
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        self.entries.read().unwrap_or_else(|e| e.into_inner()).get(uri).cloned().map(Ok)
    }
}

/// Ordered, thread-safe chain of [`AssetSource`]s. Dispatch iterates a copy-on-write snapshot with
/// no lock held and allocates nothing; sources may register re-entrantly while being called.
pub struct AssetSourceChain {
    sources: ArcChain<dyn AssetSource>,
}

impl Default for AssetSourceChain {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for AssetSourceChain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AssetSourceChain").field("len", &self.len()).finish()
    }
}

impl AssetSourceChain {
    pub fn new() -> Self {
        Self::with_sources([])
    }

    /// A chain holding `sources` in priority order.
    pub fn with_sources(sources: impl IntoIterator<Item = Arc<dyn AssetSource>>) -> Self {
        Self { sources: ArcChain::new(sources) }
    }

    /// The process-wide chain: modules and hosts register their schemes here (`asset://`,
    /// `nv-path://`, HTTP, ...) and every resource consumer falls back to it.
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<AssetSourceChain> = OnceLock::new();
        GLOBAL.get_or_init(Self::new)
    }

    /// Registers `source` at the highest priority, replacing any source with the same name.
    pub fn register(&self, source: Arc<dyn AssetSource>) {
        let name = source.name();
        self.sources.register(source, |s| s.name() == name);
    }

    /// Appends `source` at the lowest priority (fallbacks), replacing any source with the same
    /// name.
    pub fn push(&self, source: Arc<dyn AssetSource>) {
        let name = source.name();
        self.sources.push(source, |s| s.name() == name);
    }

    /// Removes the source named `name`; `true` if one was registered.
    pub fn unregister(&self, name: &str) -> bool {
        self.sources.unregister(|s| s.name() == name)
    }

    pub fn len(&self) -> usize {
        self.sources.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `true` iff any registered source claims `uri`.
    pub fn can_load(&self, uri: &str) -> bool {
        self.sources.any(|src| src.can_load(uri))
    }

    /// Loads `uri` from the first source that succeeds; otherwise the first error, or `None` when
    /// no source handles `uri`.
    pub fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        self.sources.dispatch(|src| src.load(uri))
    }
}
