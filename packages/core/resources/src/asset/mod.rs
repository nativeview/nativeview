//! Pluggable, capability-agnostic asset loading seam ([`AssetSource`]), the ordered
//! [`AssetSourceChain`] (with one process-wide instance), shared path handling, and the built-in
//! `file://` source.

#[cfg(not(target_arch = "wasm32"))]
mod fs;
mod path;

use std::fmt;
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

#[cfg(not(target_arch = "wasm32"))]
pub use fs::{open_bounded_file, read_bounded_file, read_contained_file, FileAssetSource};
pub use path::{
    decode_relative_asset_path, file_uri_for_path, is_uri_ascii_space, is_windows_device_name, percent_decode_path,
    strip_uri_scheme, trim_uri_ascii, validate_relative_asset_path, APP_ASSET_DIR,
};

use crate::chain::{ArcChain, NamedChainItem};

/// Default maximum asset size a source loads (`32 MiB`).
pub const DEFAULT_MAX_ASSET_BYTES: usize = 32 * 1024 * 1024;

/// Asset bytes: shared with the source (registered tables) or owned by the caller (file reads,
/// decoded `data:` URIs), so neither path copies the payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetBytes {
    /// Reference-counted immutable byte slice shared with the originating source.
    Shared(Arc<[u8]>),
    /// Caller-owned byte buffer.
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
    /// Raw asset payload bytes.
    pub bytes: AssetBytes,
    /// Optional MIME media type reported by the source.
    pub media_type: Option<Arc<str>>,
}

impl AssetPayload {
    /// Creates an [`AssetPayload`] without a media type.
    #[inline]
    pub fn new(bytes: impl Into<AssetBytes>) -> Self {
        Self { bytes: bytes.into(), media_type: None }
    }

    /// Creates an [`AssetPayload`] carrying `bytes` and an explicit `media_type`.
    #[inline]
    pub fn with_media_type(bytes: impl Into<AssetBytes>, media_type: impl Into<Arc<str>>) -> Self {
        Self { bytes: bytes.into(), media_type: Some(media_type.into()) }
    }
}

/// Errors produced by an [`AssetSource`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetError {
    /// Requested asset or file does not exist.
    NotFound,
    /// URI syntax or authority was invalid.
    InvalidUri(String),
    /// The URI's payload or path is not validly encoded (bad base64, non-UTF-8 path).
    InvalidEncoding,
    /// Relative path escaped its allowed root directory or contained forbidden traversal segments.
    PathTraversal,
    /// The path names a FIFO, device, or directory rather than a regular file.
    NotRegularFile,
    /// Asset byte length exceeded the configured upper bound.
    TooLarge {
        /// Observed asset size in bytes.
        size: usize,
        /// Configured maximum size in bytes.
        limit: usize,
    },
    /// Underlying filesystem or transport I/O error.
    Io(String),
    /// URI scheme or operation is not supported by the source.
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

impl NamedChainItem for dyn AssetSource {
    #[inline]
    fn chain_name(&self) -> &str {
        self.name()
    }
}

impl fmt::Debug for AssetSourceChain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AssetSourceChain").field("len", &self.len()).finish()
    }
}

impl AssetSourceChain {
    /// Creates an empty [`AssetSourceChain`].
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
        self.sources.register_named(source);
    }

    /// Appends `source` at the lowest priority (fallbacks), replacing any source with the same
    /// name.
    pub fn push(&self, source: Arc<dyn AssetSource>) {
        self.sources.push_named(source);
    }

    /// Removes the source named `name`; `true` if one was registered.
    pub fn unregister(&self, name: &str) -> bool {
        self.sources.unregister_named(name)
    }

    /// Returns the number of registered sources in this chain.
    pub fn len(&self) -> usize {
        self.sources.len()
    }

    /// Returns `true` if no sources are registered in this chain.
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
