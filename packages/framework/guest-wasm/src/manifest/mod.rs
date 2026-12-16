//! Origin manifest discovery, `JsonScanner` parsing, streaming bounded `.wasm` fetching,
//! Ed25519 signature verification, and content-addressed caching.

pub mod cache;
mod freshness;
pub mod parse;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use freshness::ManifestFreshness;
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use nativeview_http::{HttpClient, HttpClientConfig, HttpError, HttpHeader, HttpRequest, SchemePolicy, SsrfPolicy};

use crate::policy::OriginId;

pub use cache::{
    canonical_signature_message, decompress_bounded, sha256_hex, verify_ed25519_signature,
    CachedManifestEntry, OriginCacheEviction, WasmCache,
};
pub use parse::{
    extract_manifest_link_href, parse_manifest_json, resolve_href_against, NormalizedTargetUrl,
};

/// Maximum accepted manifest JSON byte length (1 MiB).
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;

/// Maximum JSON container nesting depth accepted in manifests.
pub const MAX_MANIFEST_DEPTH: usize = 16;

/// Maximum JSON object members / array elements accepted in manifests.
pub const MAX_MANIFEST_MEMBERS: usize = 1024;

/// Maximum HTML bytes fetched during `<link rel="nativeview-manifest">` fallback discovery (256 KiB).
pub const MAX_HTML_DISCOVERY_BYTES: usize = 256 * 1024;

/// Hard maximum decompressed `.wasm` payload size (16 MiB).
pub const MAX_WASM_DECOMPRESSED_BYTES: usize = 16 * 1024 * 1024;

/// Trust classification assigned to a resolved guest bundle.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi::ReprEnum)]
pub enum TrustTier {
    /// Verified against a pinned Ed25519 release public key for the origin.
    VerifiedOfficial = 0,
    /// Third-party HTTPS origin (optional signature verified if a key was supplied).
    ThirdPartyHttps = 1,
    /// Explicit local developer loopback origin.
    LocalDev = 2,
}

/// One `.wasm` artifact specification inside a manifest [`RouteEntry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmAssetSpec {
    /// Relative or absolute URL to the `.wasm` artifact.
    pub url: String,
    /// Required lowercase 64-char hex SHA-256 digest of the exact decompressed `.wasm` bytes.
    pub sha256: String,
    /// Required exact byte length of the decompressed `.wasm` bytes.
    pub size_bytes: u64,
    /// Optional base64-encoded Ed25519 signature over canonical `(app_id, origin, route_prefix, sha256)`.
    pub ed25519_sig: Option<String>,
}

/// One route prefix mapping to a guest `.wasm` module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteEntry {
    /// Leading-slash path prefix (e.g. `"/examples/studio"` or `"/"`).
    pub prefix: String,
    /// WASM binary descriptor serving this route prefix.
    pub wasm: WasmAssetSpec,
}

/// Declared capability usage descriptions and outbound HTTP origin allowlist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManifestPermissions {
    /// Capability name -> human-readable rationale shown in consent prompts.
    pub reasons: BTreeMap<String, String>,
    /// Origins requested for cross-origin `http` (`0x0023`) access.
    pub http_origins: Vec<String>,
}

/// Parsed Companion origin manifest (`/.well-known/nativeview.json`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Manifest schema version (must equal `1`).
    pub schema_version: u32,
    /// Reverse-DNS application identifier (e.g. `"org.nativeview.docs"`).
    pub app_id: String,
    /// Display name shown in Companion UI.
    pub name: String,
    /// Required `nv_guest` ABI version.
    pub guest_abi_version: u32,
    /// Optional expected `core_tables_schema_hash()` declared by the manifest.
    pub table_schema_hash: Option<u64>,
    /// Optional base URL used to rewrite `asset://<rel>` URIs in `NV02` commits.
    pub asset_base: Option<String>,
    /// Route prefix table mapped to guest `.wasm` binaries.
    pub routes: Vec<RouteEntry>,
    /// Capabilities required for full app operation.
    pub required_modules: Vec<String>,
    /// Optional capabilities.
    pub optional_modules: Vec<String>,
    /// Declared capability permission rationales and HTTP allowlist.
    pub permissions: ManifestPermissions,
}

impl Manifest {
    /// Selects the longest matching [`RouteEntry`] for `path` (respecting `/` segment boundaries).
    #[must_use]
    pub fn match_route(&self, path: &str) -> Option<&RouteEntry> {
        let normalized = if path.is_empty() { "/" } else { path };
        self.routes
            .iter()
            .filter(|r| route_prefix_matches(&r.prefix, normalized))
            .max_by_key(|r| r.prefix.len())
    }
}

fn route_prefix_matches(prefix: &str, path: &str) -> bool {
    if prefix == "/" {
        return path.starts_with('/');
    }
    let clean_prefix = prefix.trim_end_matches('/');
    if path == clean_prefix {
        return true;
    }
    path.starts_with(clean_prefix)
        && path.as_bytes().get(clean_prefix.len()) == Some(&b'/')
}

/// Errors produced during manifest discovery, parsing, `.wasm` download, or verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// Target or manifest URL violated scheme, userinfo, or origin constraints.
    InvalidUrl(String),
    /// Manifest discovery failed (HTTP error or missing `<link rel="nativeview-manifest">`).
    NotFound(String),
    /// Manifest JSON failed strict `JsonScanner` parsing or schema validation.
    InvalidManifest(String),
    /// Underlying HTTP/SSRF transport failed.
    Http(String),
    /// No manifest route matched the target path.
    NoMatchingRoute(String),
    /// Decompressed `.wasm` bytes exceeded the 16 MiB cap.
    WasmTooLarge {
        /// Observed byte count.
        actual: usize,
        /// Hard cap.
        limit: usize,
    },
    /// Stream decompression failed or used an unsupported `Content-Encoding`.
    DecompressionFailed(String),
    /// Actual decompressed byte length did not match `manifest.wasm.size_bytes`.
    SizeMismatch {
        /// Expected byte length from manifest.
        expected: u64,
        /// Actual decompressed byte length.
        actual: usize,
    },
    /// SHA-256 digest of decompressed `.wasm` bytes did not match `manifest.wasm.sha256`.
    Sha256Mismatch {
        /// Expected digest from manifest.
        expected: String,
        /// Computed digest of decompressed bytes.
        actual: String,
    },
    /// Required or supplied Ed25519 signature was missing or failed verification.
    SignatureInvalid(String),
    /// Cache read/write I/O failed.
    CacheIo(String),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(m) => write!(f, "invalid URL: {m}"),
            Self::NotFound(m) => write!(f, "manifest not found: {m}"),
            Self::InvalidManifest(m) => write!(f, "invalid manifest: {m}"),
            Self::Http(m) => write!(f, "HTTP fetch failed: {m}"),
            Self::NoMatchingRoute(p) => write!(f, "no manifest route matches path `{p}`"),
            Self::WasmTooLarge { actual, limit } => {
                write!(f, "decompressed wasm size {actual} exceeds limit {limit}")
            }
            Self::DecompressionFailed(m) => write!(f, "wasm decompression failed: {m}"),
            Self::SizeMismatch { expected, actual } => {
                write!(f, "wasm size mismatch: expected {expected} bytes, got {actual}")
            }
            Self::Sha256Mismatch { expected, actual } => {
                write!(f, "wasm sha256 mismatch: expected {expected}, got {actual}")
            }
            Self::SignatureInvalid(m) => write!(f, "Ed25519 signature invalid: {m}"),
            Self::CacheIo(m) => write!(f, "wasm cache I/O error: {m}"),
        }
    }
}

impl std::error::Error for ManifestError {}

impl From<HttpError> for ManifestError {
    fn from(err: HttpError) -> Self {
        Self::Http(err.to_string())
    }
}

/// Configuration for [`ManifestLoader`].
#[derive(Debug, Clone, Default)]
pub struct ManifestLoaderConfig {
    /// Explicit local dev mode permitting loopback `http://` origins.
    pub allow_local_dev: bool,
    /// Pinned Ed25519 32-byte public keys keyed by canonical origin (e.g. `"https://nativeview.org"`).
    pub pinned_keys: BTreeMap<String, [u8; 32]>,
    /// Optional disk cache root (`None` uses an in-memory cache).
    pub cache_dir: Option<PathBuf>,
    /// Optional custom `HttpClientConfig` (overrides SSRF/scheme defaults when supplied).
    pub http_config: Option<HttpClientConfig>,
}

/// Fully verified guest bundle ready to instantiate in [`crate::runner::WasmGuestApp`].
#[derive(Debug, Clone)]
pub struct LoadedGuestBundle {
    /// Canonical origin string (`https://example.com`).
    pub canonical_origin: String,
    /// Matched route prefix from the manifest.
    pub route_prefix: String,
    /// Requested route path (passed to the guest via `set_props("route", ...)`).
    pub route_path: String,
    /// Parsed origin manifest.
    pub manifest: Manifest,
    /// Exact verified decompressed `.wasm` bytes.
    pub wasm_bytes: Vec<u8>,
    /// Verified lowercase 64-char hex SHA-256 digest of `wasm_bytes`.
    pub sha256: String,
    /// Assigned trust tier.
    pub trust_tier: TrustTier,
    /// Whether `wasm_bytes` was served from the content-addressed cache.
    pub cache_hit: bool,
}

/// Discovers, fetches, verifies, and caches guest `.wasm` bundles using `nativeview-http`'s
/// SSRF-hardened [`HttpClient`] and `nativeview-codec`'s [`nativeview_codec::json::JsonScanner`].
pub struct ManifestLoader {
    client: HttpClient,
    raw_client: HttpClient,
    accepts_compression: bool,
    allow_local_dev: bool,
    pinned_keys: BTreeMap<String, [u8; 32]>,
    cache: WasmCache,
}

impl ManifestLoader {
    /// Constructs a [`ManifestLoader`] from `config`.
    #[must_use]
    pub fn new(config: ManifestLoaderConfig) -> Self {
        let base_http = config.http_config.unwrap_or_else(|| HttpClientConfig {
            ssrf_policy: if config.allow_local_dev {
                SsrfPolicy::AllowLoopback
            } else {
                SsrfPolicy::BlockNonGlobal
            },
            scheme_policy: if config.allow_local_dev {
                SchemePolicy::HttpAndHttps
            } else {
                SchemePolicy::HttpsOnly
            },
            max_response_bytes: MAX_WASM_DECOMPRESSED_BYTES,
            accept_compressed: true,
            ..HttpClientConfig::default()
        });
        let mut raw_http = base_http.clone();
        // Raw client leaves `Content-Encoding: br/gzip` intact so `decompress_bounded` enforces
        // our streaming 16 MiB cap directly regardless of server encoding.
        raw_http.accept_compressed = false;

        let cache = match config.cache_dir {
            Some(dir) => WasmCache::on_disk(dir),
            None => WasmCache::in_memory(),
        };
        Self {
            accepts_compression: base_http.accept_compressed,
            client: HttpClient::with_config(base_http),
            raw_client: HttpClient::with_config(raw_http),
            allow_local_dev: config.allow_local_dev,
            pinned_keys: config.pinned_keys,
            cache,
        }
    }

    /// Borrows the underlying content-addressed [`WasmCache`].
    #[must_use]
    pub fn cache(&self) -> &WasmCache {
        &self.cache
    }

    /// Resolves `raw_url`, fetches & parses its manifest, verifies signatures and SHA-256, and
    /// returns the ready-to-load [`LoadedGuestBundle`].
    pub fn load_for_url(&self, raw_url: &str) -> Result<LoadedGuestBundle, ManifestError> {
        self.load_for_url_cancellable(raw_url, &AtomicBool::new(false), false)
    }

    /// Like `load_for_url`, but aborts pending transport work when `cancel` is set.
    /// Set `revalidate` to check the origin even if the cached manifest is fresh.
    pub fn load_for_url_cancellable(
        &self,
        raw_url: &str,
        cancel: &AtomicBool,
        revalidate: bool,
    ) -> Result<LoadedGuestBundle, ManifestError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(nativeview_http::HttpError::Cancelled.into());
        }
        let target = NormalizedTargetUrl::parse(raw_url, self.allow_local_dev)?;
        let (manifest_url, manifest_bytes) = self.discover_manifest(&target, cancel, revalidate)?;
        let manifest = parse_manifest_json(&manifest_bytes)?;
        let route = manifest
            .match_route(target.path_only())
            .ok_or_else(|| ManifestError::NoMatchingRoute(target.route_path.clone()))?
            .clone();

        let trust_tier = self.verify_signature(&target, &manifest, &route)?;

        if route.wasm.size_bytes > MAX_WASM_DECOMPRESSED_BYTES as u64 {
            return Err(ManifestError::WasmTooLarge {
                actual: usize::try_from(route.wasm.size_bytes).unwrap_or(usize::MAX),
                limit: MAX_WASM_DECOMPRESSED_BYTES,
            });
        }

        let origin_id = OriginId::from_canonical_origin(&target.canonical_origin);
        let (wasm_bytes, cache_hit) = if let Some(cached) = self.cache.get_wasm(&route.wasm.sha256) {
            if cached.len() as u64 != route.wasm.size_bytes {
                return Err(ManifestError::SizeMismatch {
                    expected: route.wasm.size_bytes,
                    actual: cached.len(),
                });
            }
            let _ = self
                .cache
                .record_wasm_for_origin(&origin_id, &route.wasm.sha256);
            (cached, true)
        } else {
            let wasm_url = resolve_href_against(&manifest_url, &route.wasm.url)?;
            let wasm_target = NormalizedTargetUrl::parse(&wasm_url, self.allow_local_dev)?;
            if wasm_target.canonical_origin != target.canonical_origin
                && trust_tier != TrustTier::VerifiedOfficial
            {
                return Err(ManifestError::InvalidUrl(
                    "cross-origin .wasm URL requires TrustTier::VerifiedOfficial (pinned Ed25519 signature)"
                        .into(),
                ));
            }
            let bytes = self.fetch_and_verify_wasm(
                &wasm_url,
                &route.wasm,
                &target.canonical_origin,
                trust_tier,
                cancel,
            )?;
            self.cache
                .put_wasm_for_origin(&origin_id, &route.wasm.sha256, &bytes)?;
            (bytes, false)
        };

        if cancel.load(Ordering::Relaxed) {
            return Err(nativeview_http::HttpError::Cancelled.into());
        }
        Ok(LoadedGuestBundle {
            canonical_origin: target.canonical_origin,
            route_prefix: route.prefix,
            route_path: target.route_path,
            manifest,
            wasm_bytes,
            sha256: route.wasm.sha256,
            trust_tier,
            cache_hit,
        })
    }

    fn discover_manifest(
        &self,
        target: &NormalizedTargetUrl,
        cancel: &AtomicBool,
        revalidate: bool,
    ) -> Result<(String, Vec<u8>), ManifestError> {
        let well_known_url = target.well_known_manifest_url();
        if let Some(bytes) = self.fetch_manifest_url(&well_known_url, &target.canonical_origin, cancel, revalidate)? {
            return Ok((well_known_url, bytes));
        }

        // 404 fallback: fetch target HTML (capped at 256 KiB) and scan `<head>` for
        // `<link rel="nativeview-manifest" href="...">`.
        let mut html_req = HttpRequest::get(&target.full_url);
        html_req.max_response_bytes = MAX_HTML_DISCOVERY_BYTES as u32;
        html_req.headers.push(HttpHeader {
            name: "Accept".into(),
            value: "text/html".into(),
        });
        let html_resp = self.client.send_cancellable(&html_req, cancel)?;
        let html_final = NormalizedTargetUrl::parse(&html_resp.final_url, self.allow_local_dev)?;
        if html_final.canonical_origin != target.canonical_origin {
            return Err(ManifestError::InvalidUrl(format!(
                "HTML manifest discovery redirected cross-origin to {}",
                html_final.canonical_origin
            )));
        }
        if !(200..300).contains(&html_resp.status) {
            return Err(ManifestError::NotFound(format!(
                "HTTP {} fetching HTML for manifest discovery at {}",
                html_resp.status, target.full_url
            )));
        }
        let href = extract_manifest_link_href(&html_resp.body).ok_or_else(|| {
            ManifestError::NotFound(format!(
                "no /.well-known/nativeview.json and no <link rel=\"nativeview-manifest\"> at {}",
                target.full_url
            ))
        })?;
        let link_url = resolve_href_against(&html_resp.final_url, &href)?;
        let link_target = NormalizedTargetUrl::parse(&link_url, self.allow_local_dev)?;
        if link_target.canonical_origin != target.canonical_origin {
            return Err(ManifestError::InvalidUrl(
                "cross-origin <link rel=\"nativeview-manifest\"> is forbidden".into(),
            ));
        }
        let bytes = self
            .fetch_manifest_url(&link_url, &target.canonical_origin, cancel, revalidate)?
            .ok_or_else(|| ManifestError::NotFound(format!("HTTP 404 at {link_url}")))?;
        Ok((link_url, bytes))
    }

    fn fetch_manifest_url(
        &self,
        url: &str,
        expected_origin: &str,
        cancel: &AtomicBool,
        revalidate: bool,
    ) -> Result<Option<Vec<u8>>, ManifestError> {
        let mut req = HttpRequest::get(url);
        req.max_response_bytes = MAX_MANIFEST_BYTES as u32;
        req.headers.push(HttpHeader {
            name: "Accept".into(),
            value: "application/json".into(),
        });
        if revalidate {
            req.headers.push(HttpHeader {
                name: "Cache-Control".into(),
                value: "no-cache".into(),
            });
        }
        let cached = self.cache.get_manifest(url);
        if !revalidate
            && cached.as_ref().and_then(|entry| entry.freshness)
                .is_some_and(|freshness| freshness.is_fresh(self.accepts_compression))
        {
            return Ok(cached.map(|entry| entry.body));
        }
        if let Some(ref entry) = cached
            && let Some(ref etag) = entry.etag
        {
            req.headers.push(HttpHeader {
                name: "If-None-Match".into(),
                value: etag.clone(),
            });
        }
        let requested_at = SystemTime::now();
        let resp = self.client.send_cancellable(&req, cancel)?;
        let final_target = NormalizedTargetUrl::parse(&resp.final_url, self.allow_local_dev)?;
        if final_target.canonical_origin != expected_origin {
            return Err(ManifestError::InvalidUrl(format!(
                "manifest fetch redirected cross-origin to {}",
                final_target.canonical_origin
            )));
        }
        let freshness = ManifestFreshness::from_response(&resp, requested_at, self.accepts_compression);
        let may_store = ManifestFreshness::may_store(&resp);
        let origin_id = OriginId::from_canonical_origin(expected_origin);
        if resp.status == 304 && let Some(mut entry) = cached {
            if entry.etag.is_none()
                || resp.header("etag").is_some_and(|tag| Some(tag) != entry.etag.as_deref())
            {
                return Err(ManifestError::Http(format!("unexpected ETag in 304 for {url}")));
            }
            if may_store {
                entry.freshness = freshness;
                let body = entry.body.clone();
                let _ = self.cache.put_manifest_entry_for_origin(&origin_id, url, entry);
                return Ok(Some(body));
            }
            self.cache.remove_manifest(url);
            return Ok(Some(entry.body));
        }
        if resp.status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&resp.status) {
            return Err(ManifestError::Http(format!(
                "HTTP {} fetching manifest {}",
                resp.status, url
            )));
        }
        if may_store {
            let _ = self.cache.put_manifest_entry_for_origin(&origin_id, url, CachedManifestEntry {
                body: resp.body.clone(),
                etag: resp.header("etag").map(ToOwned::to_owned),
                freshness,
            });
        } else {
            self.cache.remove_manifest(url);
        }
        Ok(Some(resp.body))
    }

    fn fetch_and_verify_wasm(
        &self,
        wasm_url: &str,
        spec: &WasmAssetSpec,
        expected_origin: &str,
        trust_tier: TrustTier,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, ManifestError> {
        let mut req = HttpRequest::get(wasm_url);
        req.max_response_bytes = MAX_WASM_DECOMPRESSED_BYTES as u32;
        req.headers.push(HttpHeader {
            name: "Accept-Encoding".into(),
            value: "br, gzip".into(),
        });
        let resp = self.raw_client.send_cancellable(&req, cancel)?;
        let final_target = NormalizedTargetUrl::parse(&resp.final_url, self.allow_local_dev)?;
        if trust_tier != TrustTier::VerifiedOfficial
            && final_target.canonical_origin != expected_origin
        {
            return Err(ManifestError::InvalidUrl(format!(
                "unverified cross-origin .wasm redirect to {}",
                final_target.canonical_origin
            )));
        }
        if !(200..300).contains(&resp.status) {
            return Err(ManifestError::Http(format!(
                "HTTP {} fetching wasm {}",
                resp.status, wasm_url
            )));
        }
        let encoding = resp.header("content-encoding");
        let bytes = decompress_bounded(&resp.body, encoding, MAX_WASM_DECOMPRESSED_BYTES)?;
        if bytes.len() as u64 != spec.size_bytes {
            return Err(ManifestError::SizeMismatch {
                expected: spec.size_bytes,
                actual: bytes.len(),
            });
        }
        let actual_sha = sha256_hex(&bytes);
        if actual_sha != spec.sha256 {
            return Err(ManifestError::Sha256Mismatch {
                expected: spec.sha256.clone(),
                actual: actual_sha,
            });
        }
        Ok(bytes)
    }

    fn verify_signature(
        &self,
        target: &NormalizedTargetUrl,
        manifest: &Manifest,
        route: &RouteEntry,
    ) -> Result<TrustTier, ManifestError> {
        if let Some(pinned_key) = self.pinned_keys.get(&target.canonical_origin) {
            let sig = route.wasm.ed25519_sig.as_deref().ok_or_else(|| {
                ManifestError::SignatureInvalid(format!(
                    "pinned origin {} requires `ed25519_sig`",
                    target.canonical_origin
                ))
            })?;
            verify_ed25519_signature(
                pinned_key,
                sig,
                &manifest.app_id,
                &target.canonical_origin,
                &route.prefix,
                &route.wasm.sha256,
            )?;
            return Ok(TrustTier::VerifiedOfficial);
        }
        if !target.is_https {
            return Ok(TrustTier::LocalDev);
        }
        Ok(TrustTier::ThirdPartyHttps)
    }
}
