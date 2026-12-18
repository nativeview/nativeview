//! [`RemoteAssetSource`] and [`HybridAssetSource`] implementing [`AssetSource`] for
//! manifest-driven remote & hybrid asset delivery with SHA-256 verification, SSRF protection,
//! and bounded on-disk caching.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_hash::sha256_bytes;
use nativeview_http::{HttpClient, HttpClientConfig, HttpRequest, SchemePolicy, SsrfPolicy};
use nativeview_resources::{
    decode_relative_asset_path, AssetError, AssetPayload, AssetSource, DEFAULT_MAX_ASSET_BYTES,
};

use crate::cache::{AssetDiskCache, DEFAULT_ASSET_CACHE_MAX_BYTES};
use crate::manifest::{AssetManifest, ASSET_MANIFEST_FILENAME};
use crate::source::BundleAssetSource;
use crate::strip_asset_scheme;

/// [`AssetSource::name`] of [`RemoteAssetSource`].
pub const REMOTE_ASSET_SOURCE_NAME: &str = "remote-asset";

/// [`AssetSource::name`] of [`HybridAssetSource`].
pub const HYBRID_ASSET_SOURCE_NAME: &str = "hybrid-asset";

/// Configuration for [`RemoteAssetSource`].
#[derive(Debug, Clone)]
pub struct RemoteAssetConfig {
    /// Directory storing SHA-256-keyed cached asset payloads.
    pub cache_dir: PathBuf,
    /// Maximum total disk cache size in bytes (default [`DEFAULT_ASSET_CACHE_MAX_BYTES`] = 64 MiB).
    pub cache_max_bytes: u64,
    /// Maximum single asset payload size in bytes (default [`DEFAULT_MAX_ASSET_BYTES`] = 32 MiB).
    pub max_asset_bytes: usize,
    /// Allow plaintext `http://` **only** for loopback (`127.0.0.1` / `localhost` / `::1`) targets
    /// for local dev and tests via [`SchemePolicy::HttpsOrLoopbackHttp`] +
    /// [`SsrfPolicy::AllowLoopback`]. Non-loopback hosts still require `https://` (including on
    /// redirect hops), and RFC 1918 private IPs, CGNAT, and cloud metadata (`169.254.169.254`)
    /// remain blocked. When `false` (default), enforces [`SsrfPolicy::BlockNonGlobal`] +
    /// [`SchemePolicy::HttpsOnly`].
    pub allow_loopback: bool,
}

impl RemoteAssetConfig {
    /// Creates a strict production config rooted at `cache_dir` (64 MiB cache, 32 MiB max asset,
    /// HTTPS-only, non-global IPs blocked).
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            cache_max_bytes: DEFAULT_ASSET_CACHE_MAX_BYTES,
            max_asset_bytes: DEFAULT_MAX_ASSET_BYTES,
            allow_loopback: false,
        }
    }

    /// Overrides the bounded disk cache byte budget.
    #[must_use]
    pub const fn with_cache_max_bytes(mut self, max_bytes: u64) -> Self {
        self.cache_max_bytes = max_bytes;
        self
    }

    /// Overrides the maximum single asset byte size.
    #[must_use]
    pub const fn with_max_asset_bytes(mut self, max_bytes: usize) -> Self {
        self.max_asset_bytes = max_bytes;
        self
    }

    /// Enables or disables loopback HTTP access for local dev servers and tests.
    #[must_use]
    pub const fn with_allow_loopback(mut self, allow: bool) -> Self {
        self.allow_loopback = allow;
        self
    }
}

/// Fetches `asset://<rel>` entries marked `REMOTE` in [`AssetManifest`] over SSRF-hardened HTTP(S),
/// verifying SHA-256 digests before returning or caching them in a bounded [`AssetDiskCache`].
#[derive(Debug)]
pub struct RemoteAssetSource {
    manifest: Arc<AssetManifest>,
    cache: AssetDiskCache,
    http: HttpClient,
    max_asset_bytes: usize,
}

impl RemoteAssetSource {
    /// Constructs a [`RemoteAssetSource`] backed by `manifest` and `config`.
    pub fn new(manifest: Arc<AssetManifest>, config: RemoteAssetConfig) -> Self {
        let http_cfg = HttpClientConfig {
            ssrf_policy: if config.allow_loopback {
                SsrfPolicy::AllowLoopback
            } else {
                SsrfPolicy::BlockNonGlobal
            },
            scheme_policy: if config.allow_loopback {
                SchemePolicy::HttpsOrLoopbackHttp
            } else {
                SchemePolicy::HttpsOnly
            },
            max_response_bytes: config.max_asset_bytes,
            ..HttpClientConfig::default()
        };
        Self {
            manifest,
            cache: AssetDiskCache::new(config.cache_dir, config.cache_max_bytes),
            http: HttpClient::with_config(http_cfg),
            max_asset_bytes: config.max_asset_bytes,
        }
    }

    /// Returns the underlying [`AssetManifest`].
    #[must_use]
    pub fn manifest(&self) -> &AssetManifest {
        &self.manifest
    }

    /// Returns the bounded on-disk cache.
    #[must_use]
    pub fn cache(&self) -> &AssetDiskCache {
        &self.cache
    }

    fn load_decoded(&self, decoded_rel: &str, max_bytes: usize) -> Result<AssetPayload, AssetError> {
        let effective_limit = self.max_asset_bytes.min(max_bytes);
        let Some(entry) = self.manifest.lookup(decoded_rel)? else {
            return Err(AssetError::NotFound);
        };
        if !entry.is_remote() {
            return Err(AssetError::NotFound);
        }
        let declared_size = usize::try_from(entry.size).unwrap_or(usize::MAX);
        if declared_size > effective_limit {
            return Err(AssetError::TooLarge {
                size: declared_size,
                limit: effective_limit,
            });
        }
        if let Some(cached) = self.cache.get(&entry.sha256, effective_limit)? {
            return Ok(AssetPayload::new(cached));
        }

        let url = self.manifest.remote_url(entry);
        let mut req = HttpRequest::get(url);
        req.max_response_bytes = u32::try_from(effective_limit).unwrap_or(u32::MAX);
        let resp = self.http.send(&req).map_err(map_http_error)?;
        if resp.status == 404 {
            return Err(AssetError::NotFound);
        }
        if !(200..300).contains(&resp.status) {
            return Err(AssetError::Io(format!(
                "remote asset HTTP status {} for '{}'",
                resp.status, entry.path
            )));
        }
        if resp.body.len() > effective_limit {
            return Err(AssetError::TooLarge {
                size: resp.body.len(),
                limit: effective_limit,
            });
        }
        if sha256_bytes(&resp.body) != entry.sha256 {
            return Err(AssetError::Io(format!(
                "remote asset integrity check failed (sha256 mismatch) for '{}'",
                entry.path
            )));
        }
        let _ = self.cache.put_verified(&entry.sha256, &resp.body);
        Ok(AssetPayload::new(resp.body))
    }

    /// Loads `uri` enforcing an additional per-call `max_bytes` cap before fetching or caching.
    pub fn load_with_max_bytes(
        &self,
        uri: &str,
        max_bytes: usize,
    ) -> Option<Result<AssetPayload, AssetError>> {
        let rel = strip_asset_scheme(uri)?;
        let decoded = match decode_relative_asset_path(rel) {
            Ok(d) => d,
            Err(e) => return Some(Err(e)),
        };
        Some(self.load_decoded(&decoded, max_bytes))
    }
}

impl AssetSource for RemoteAssetSource {
    fn name(&self) -> &'static str {
        REMOTE_ASSET_SOURCE_NAME
    }

    #[inline]
    fn can_load(&self, uri: &str) -> bool {
        strip_asset_scheme(uri).is_some()
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        self.load_with_max_bytes(uri, self.max_asset_bytes)
    }
}

/// Combines fast local [`BundleAssetSource`] lookup with [`RemoteAssetSource`] fallback driven by
/// [`AssetManifest`] delivery flags.
#[derive(Debug)]
pub struct HybridAssetSource {
    manifest: Arc<AssetManifest>,
    bundle: BundleAssetSource,
    remote: RemoteAssetSource,
}

impl HybridAssetSource {
    /// Creates a [`HybridAssetSource`] over `bundle`, `manifest`, and `remote_config`.
    pub fn new(
        bundle: BundleAssetSource,
        manifest: Arc<AssetManifest>,
        remote_config: RemoteAssetConfig,
    ) -> Self {
        let remote = RemoteAssetSource::new(Arc::clone(&manifest), remote_config);
        Self { manifest, bundle, remote }
    }

    /// Returns the underlying [`AssetManifest`].
    #[must_use]
    pub fn manifest(&self) -> &AssetManifest {
        &self.manifest
    }

    /// Returns the local [`BundleAssetSource`].
    #[must_use]
    pub fn bundle(&self) -> &BundleAssetSource {
        &self.bundle
    }

    /// Returns the remote [`RemoteAssetSource`].
    #[must_use]
    pub fn remote(&self) -> &RemoteAssetSource {
        &self.remote
    }

    /// Probes for `assets.nvmanifest` inside `bundle_root` or its parent directory (beside
    /// `assets/`), decodes it, and constructs a [`HybridAssetSource`] backed by
    /// `default_asset_cache_dir()` (or `cache_dir_override`).
    ///
    /// Automatically enables `allow_loopback` **only** when `manifest.base_url()` targets a
    /// loopback dev host (`localhost`, `127.0.0.0/8`, `[::1]`).
    ///
    /// Returns `Ok(None)` when no `assets.nvmanifest` file is present.
    pub fn try_from_bundle_root(
        bundle_root: &Path,
        cache_dir_override: Option<PathBuf>,
    ) -> Result<Option<Self>, AssetError> {
        let Some(manifest_path) = discover_manifest_for_root(bundle_root) else {
            return Ok(None);
        };
        let raw = std::fs::read(&manifest_path).map_err(|e| {
            AssetError::Io(format!("failed to read '{}': {e}", manifest_path.display()))
        })?;
        let manifest = Arc::new(AssetManifest::decode(&raw)?);
        let cache_dir = cache_dir_override.unwrap_or_else(default_asset_cache_dir);
        let allow_loopback = is_loopback_base_url(manifest.base_url());
        let config = RemoteAssetConfig::new(cache_dir).with_allow_loopback(allow_loopback);
        Ok(Some(Self::new(
            BundleAssetSource::from_dir(bundle_root),
            manifest,
            config,
        )))
    }
}

fn is_valid_port(port: &str) -> bool {
    (1..=5).contains(&port.len())
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok()
}

/// Returns `true` when `base_url` is an `http://` or `https://` URL whose host is strictly a
/// loopback address (`localhost`, `127.0.0.0/8`, or `[::1]`) with no userinfo and a valid optional
/// port.
#[must_use]
pub fn is_loopback_base_url(base_url: &str) -> bool {
    let bytes = base_url.as_bytes();
    let rest = if bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://") {
        &base_url[7..]
    } else if bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://") {
        &base_url[8..]
    } else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if let Some(after_open) = authority.strip_prefix('[') {
        let Some((host, tail)) = after_open.split_once(']') else {
            return false;
        };
        if !tail.is_empty() && !tail.strip_prefix(':').is_some_and(is_valid_port) {
            return false;
        }
        return host.parse::<Ipv6Addr>().is_ok_and(|ip| ip.is_loopback());
    }
    let host = match authority.split_once(':') {
        Some((h, port)) => {
            if !is_valid_port(port) {
                return false;
            }
            h
        }
        None => authority,
    };
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
}

/// Locates `assets.nvmanifest` either directly inside `bundle_root` (e.g. macOS
/// `Contents/Resources/assets.nvmanifest`) or in its parent directory beside `assets/`
/// (e.g. `<exe dir>/assets.nvmanifest` or iOS `<App>.app/assets.nvmanifest`).
#[must_use]
pub fn discover_manifest_for_root(bundle_root: &Path) -> Option<PathBuf> {
    let direct = bundle_root.join(ASSET_MANIFEST_FILENAME);
    if direct.is_file() {
        return Some(direct);
    }
    let sibling = bundle_root.parent()?.join(ASSET_MANIFEST_FILENAME);
    if sibling.is_file() {
        return Some(sibling);
    }
    None
}

/// Returns the platform-appropriate on-disk cache directory for remote assets:
/// - macOS / iOS: `$HOME/Library/Caches/nativeview-assets`
/// - Windows: `%LOCALAPPDATA%\nativeview-assets`
/// - Linux / Unix: `$XDG_CACHE_HOME/nativeview-assets` or `$HOME/.cache/nativeview-assets`
/// - Fallback: `<temp_dir>/nativeview-assets-cache`
#[must_use]
pub fn default_asset_cache_dir() -> PathBuf {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join("Library/Caches/nativeview-assets");
    }
    #[cfg(target_os = "windows")]
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        return PathBuf::from(local).join("nativeview-assets");
    }
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios"))))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(xdg).join("nativeview-assets");
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home).join(".cache/nativeview-assets");
        }
    }
    std::env::temp_dir().join("nativeview-assets-cache")
}

impl HybridAssetSource {
    /// Loads `uri` enforcing an additional per-call `max_bytes` cap before fetching or caching.
    pub fn load_with_max_bytes(
        &self,
        uri: &str,
        max_bytes: usize,
    ) -> Option<Result<AssetPayload, AssetError>> {
        let rel = strip_asset_scheme(uri)?;
        let decoded = match decode_relative_asset_path(rel) {
            Ok(d) => d,
            Err(e) => return Some(Err(e)),
        };
        let entry = match self.manifest.lookup(&decoded) {
            Ok(e) => e,
            Err(e) => return Some(Err(e.into())),
        };
        match entry {
            Some(entry) if entry.is_bundled() => match self.bundle.load_with_max_bytes(uri, max_bytes)? {
                Ok(payload) => Some(Ok(payload)),
                Err(AssetError::NotFound) if entry.is_remote() => {
                    Some(self.remote.load_decoded(&decoded, max_bytes))
                }
                Err(err) => Some(Err(err)),
            },
            Some(entry) if entry.is_remote() => Some(self.remote.load_decoded(&decoded, max_bytes)),
            Some(_) => Some(Err(AssetError::NotFound)),
            None => self.bundle.load_with_max_bytes(uri, max_bytes),
        }
    }
}

impl AssetSource for HybridAssetSource {
    fn name(&self) -> &'static str {
        HYBRID_ASSET_SOURCE_NAME
    }

    #[inline]
    fn can_load(&self, uri: &str) -> bool {
        strip_asset_scheme(uri).is_some()
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        self.load_with_max_bytes(uri, usize::MAX)
    }
}

fn map_http_error(err: nativeview_http::HttpError) -> AssetError {
    match err {
        nativeview_http::HttpError::ResponseTooLarge { size, limit } => {
            AssetError::TooLarge { size, limit }
        }
        other => AssetError::Io(other.to_string()),
    }
}
