//! [`BundleAssetSource`]: `asset://<rel>` against the platform's bundled-resource root.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_resources::{AssetError, AssetPayload, AssetSource, AssetSourceChain, DEFAULT_MAX_ASSET_BYTES};

use crate::strip_asset_scheme;

/// [`AssetSource::name`] of [`BundleAssetSource`].
pub const BUNDLE_ASSET_SOURCE_NAME: &str = "bundle";

/// Resolves `asset://<rel>` under a bundled-resource root with strict percent-decoding, traversal
/// and symlink containment, regular-file-only and byte-capped reads. Platforms without a
/// filesystem root (web, Android: their image leaves resolve `asset://` natively) validate the
/// path and report [`AssetError::Unsupported`].
#[derive(Debug, Clone)]
pub struct BundleAssetSource {
    root: Option<PathBuf>,
    max_bytes: usize,
}

impl BundleAssetSource {
    /// The platform root ([`bundle_asset_root`]) capped at [`DEFAULT_MAX_ASSET_BYTES`].
    pub fn discover() -> Self {
        Self { root: bundle_asset_root(), max_bytes: DEFAULT_MAX_ASSET_BYTES }
    }

    /// An explicit root capped at [`DEFAULT_MAX_ASSET_BYTES`].
    pub fn from_dir(root: impl Into<PathBuf>) -> Self {
        Self { root: Some(root.into()), max_bytes: DEFAULT_MAX_ASSET_BYTES }
    }

    #[must_use]
    pub const fn with_max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    #[inline]
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    #[inline]
    pub const fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Loads `uri` enforcing an additional per-call `max_bytes` cap.
    pub fn load_with_max_bytes(
        &self,
        uri: &str,
        max_bytes: usize,
    ) -> Option<Result<AssetPayload, AssetError>> {
        let rel = strip_asset_scheme(uri)?;
        let limit = self.max_bytes.min(max_bytes);
        Some(read(self.root.as_deref(), uri, rel, limit))
    }
}

/// The platform `asset://` root: Apple (`native` feature) an `.app`'s macOS `Contents/Resources` or
/// iOS `<bundle>/assets` (else `<exe dir>/assets`); Linux, Windows, and Apple without `native`
/// `<exe dir>/assets`; web
/// and Android `None`.
pub fn bundle_asset_root() -> Option<PathBuf> {
    #[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
    return crate::apple::root();
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    return None;
    #[cfg(not(any(
        all(feature = "native", any(target_os = "macos", target_os = "ios")),
        target_arch = "wasm32",
        target_os = "android"
    )))]
    std::env::current_exe().ok()?.parent().map(|dir| dir.join(crate::APP_ASSET_DIR))
}

/// Registers the discovered asset source in [`AssetSourceChain::global`] (replacing an earlier
/// registration) and returns the underlying [`BundleAssetSource`].
///
/// When `assets.nvmanifest` exists beside `assets/` (or inside the discovered bundle root) on
/// non-`wasm32` targets, mounts a [`crate::HybridAssetSource`] (local bundle fast path +
/// SHA-256-verified CDN fallback with bounded disk cache, enabling loopback HTTP only for loopback
/// dev URLs). Otherwise mounts [`BundleAssetSource::discover`] directly.
pub fn register_bundle_assets() -> Arc<BundleAssetSource> {
    let source = Arc::new(BundleAssetSource::discover());
    let chain = AssetSourceChain::global();
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(root) = source.root()
        && let Ok(Some(hybrid)) = crate::remote::HybridAssetSource::try_from_bundle_root(root, None)
    {
        chain.unregister(BUNDLE_ASSET_SOURCE_NAME);
        chain.register(Arc::new(hybrid) as Arc<dyn AssetSource>);
        return source;
    }
    #[cfg(not(target_arch = "wasm32"))]
    chain.unregister(crate::remote::HYBRID_ASSET_SOURCE_NAME);
    chain.register(Arc::clone(&source) as Arc<dyn AssetSource>);
    source
}

/// Registers an asset source rooted at `root` in [`AssetSourceChain::global`], automatically
/// mounting [`crate::HybridAssetSource`] when `assets.nvmanifest` is present inside or beside
/// `root` (and falling back to [`BundleAssetSource::from_dir`] otherwise).
#[cfg(not(target_arch = "wasm32"))]
pub fn register_assets_from_dir(
    root: impl AsRef<Path>,
    cache_dir_override: Option<PathBuf>,
) -> Arc<dyn AssetSource> {
    let root = root.as_ref();
    let chain = AssetSourceChain::global();
    if let Ok(Some(hybrid)) =
        crate::remote::HybridAssetSource::try_from_bundle_root(root, cache_dir_override)
    {
        chain.unregister(BUNDLE_ASSET_SOURCE_NAME);
        let src: Arc<dyn AssetSource> = Arc::new(hybrid);
        chain.register(Arc::clone(&src));
        return src;
    }
    chain.unregister(crate::remote::HYBRID_ASSET_SOURCE_NAME);
    let src: Arc<dyn AssetSource> = Arc::new(BundleAssetSource::from_dir(root));
    chain.register(Arc::clone(&src));
    src
}

/// Validates `rel`, then reports that this platform has no filesystem root for `asset://`.
fn unsupported(rel: &str) -> Result<AssetPayload, AssetError> {
    nativeview_resources::decode_relative_asset_path(rel)?;
    Err(AssetError::Unsupported)
}

#[cfg(target_arch = "wasm32")]
fn read(_root: Option<&Path>, _uri: &str, rel: &str, _max_bytes: usize) -> Result<AssetPayload, AssetError> {
    unsupported(rel)
}

#[cfg(not(target_arch = "wasm32"))]
fn read(root: Option<&Path>, uri: &str, rel: &str, max_bytes: usize) -> Result<AssetPayload, AssetError> {
    let Some(root) = root else { return unsupported(rel) };
    #[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
    return crate::apple::read(root, uri, max_bytes);
    #[cfg(not(all(feature = "native", any(target_os = "macos", target_os = "ios"))))]
    {
        let _ = uri;
        nativeview_resources::read_contained_file(root, rel, max_bytes)
    }
}

impl AssetSource for BundleAssetSource {
    fn name(&self) -> &'static str {
        BUNDLE_ASSET_SOURCE_NAME
    }

    #[inline]
    fn can_load(&self, uri: &str) -> bool {
        strip_asset_scheme(uri).is_some()
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        let rel = strip_asset_scheme(uri)?;
        Some(read(self.root.as_deref(), uri, rel, self.max_bytes))
    }
}
