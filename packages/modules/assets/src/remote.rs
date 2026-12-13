//! [`RemoteAssetSource`] and [`HybridAssetSource`] implementing [`AssetSource`] for
//! manifest-driven remote & hybrid asset delivery with SHA-256 verification, SSRF protection,
//! and bounded on-disk caching.

use std::path::PathBuf;
use std::sync::Arc;

use nativeview_http::{HttpClient, HttpClientConfig, HttpRequest, SchemePolicy, SsrfPolicy};
use nativeview_resources::{
    decode_relative_asset_path, AssetError, AssetPayload, AssetSource, DEFAULT_MAX_ASSET_BYTES,
};

use crate::cache::{AssetDiskCache, DEFAULT_ASSET_CACHE_MAX_BYTES};
use crate::manifest::{sha256_bytes, AssetManifest};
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

    fn load_decoded(&self, decoded_rel: &str) -> Result<AssetPayload, AssetError> {
        let Some(entry) = self.manifest.lookup(decoded_rel)? else {
            return Err(AssetError::NotFound);
        };
        if !entry.is_remote() {
            return Err(AssetError::NotFound);
        }
        let declared_size = usize::try_from(entry.size).unwrap_or(usize::MAX);
        if declared_size > self.max_asset_bytes {
            return Err(AssetError::TooLarge {
                size: declared_size,
                limit: self.max_asset_bytes,
            });
        }
        if let Some(cached) = self.cache.get(&entry.sha256, self.max_asset_bytes)? {
            return Ok(AssetPayload::new(cached));
        }

        let url = self.manifest.remote_url(entry);
        let mut req = HttpRequest::get(url);
        req.max_response_bytes = u32::try_from(self.max_asset_bytes).unwrap_or(u32::MAX);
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
        if resp.body.len() > self.max_asset_bytes {
            return Err(AssetError::TooLarge {
                size: resp.body.len(),
                limit: self.max_asset_bytes,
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
        let rel = strip_asset_scheme(uri)?;
        let decoded = match decode_relative_asset_path(rel) {
            Ok(d) => d,
            Err(e) => return Some(Err(e)),
        };
        Some(self.load_decoded(&decoded))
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
            Some(entry) if entry.is_bundled() => match self.bundle.load(uri)? {
                Ok(payload) => Some(Ok(payload)),
                Err(AssetError::NotFound) if entry.is_remote() => {
                    Some(self.remote.load_decoded(&decoded))
                }
                Err(err) => Some(Err(err)),
            },
            Some(entry) if entry.is_remote() => Some(self.remote.load_decoded(&decoded)),
            Some(_) => Some(Err(AssetError::NotFound)),
            None => self.bundle.load(uri),
        }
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
