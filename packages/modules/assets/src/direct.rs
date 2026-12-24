//! Stateful Direct-First [`AssetsHybrid`](crate::spec::AssetsHybrid) implementation over
//! [`BundleAssetSource`], [`HybridAssetSource`], [`AssetManifest`], and [`asset_web_url_with_base`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use nativeview_abi::NvModStatus;
use nativeview_resources::{AssetError, DEFAULT_MAX_ASSET_BYTES};

use crate::spec::{
    AssetManifestEntry as WireManifestEntry, AssetManifestSummary, AssetPayload as WireAssetPayload,
    AssetSourceConfig, AssetSourceHandle, AssetsHybrid,
};
use crate::{
    asset_web_url_with_base, strip_asset_scheme, validate_manifest_rel_path, web_asset_manifest,
    AssetManifest, AssetManifestError, BundleAssetSource, WEB_ASSET_BASE,
};

#[cfg(not(target_arch = "wasm32"))]
use crate::{
    bundle_asset_root, default_asset_cache_dir, discover_manifest_for_root, is_loopback_base_url,
    HybridAssetSource, RemoteAssetConfig, DEFAULT_ASSET_CACHE_MAX_BYTES,
};

#[inline]
const fn map_asset_error(err: &AssetError) -> NvModStatus {
    match err {
        AssetError::InvalidUri(_) | AssetError::InvalidEncoding => NvModStatus::InvalidArg,
        AssetError::PathTraversal => NvModStatus::PermissionDenied,
        AssetError::NotFound => NvModStatus::NotFound,
        AssetError::NotRegularFile | AssetError::TooLarge { .. } => NvModStatus::InvalidArg,
        AssetError::Io(_) => NvModStatus::IoError,
        AssetError::Unsupported => NvModStatus::Unsupported,
    }
}

#[inline]
const fn map_manifest_error(err: &AssetManifestError) -> NvModStatus {
    match err {
        AssetManifestError::InvalidPath(_) | AssetManifestError::InvalidBaseUrl(_) => {
            NvModStatus::InvalidArg
        }
        AssetManifestError::InvalidMagic
        | AssetManifestError::InvalidLayout(_)
        | AssetManifestError::Truncated
        | AssetManifestError::TrailingBytes(_)
        | AssetManifestError::InvalidUtf8
        | AssetManifestError::InvalidFlags(_)
        | AssetManifestError::DuplicatePath(_)
        | AssetManifestError::UnsortedEntries
        | AssetManifestError::HashMismatch { .. }
        | AssetManifestError::LimitExceeded(_) => NvModStatus::Codec,
    }
}

fn infer_mime_hint(uri: &str) -> &'static str {
    let rel = strip_asset_scheme(uri).unwrap_or(uri);
    let ext = rel
        .rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, e)| e)
        .unwrap_or("");
    if ext.eq_ignore_ascii_case("png") {
        "image/png"
    } else if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        "image/jpeg"
    } else if ext.eq_ignore_ascii_case("webp") {
        "image/webp"
    } else if ext.eq_ignore_ascii_case("gif") {
        "image/gif"
    } else if ext.eq_ignore_ascii_case("svg") {
        "image/svg+xml"
    } else if ext.eq_ignore_ascii_case("json") {
        "application/json"
    } else if ext.eq_ignore_ascii_case("txt") || ext.eq_ignore_ascii_case("md") {
        "text/plain"
    } else if ext.eq_ignore_ascii_case("ttf") {
        "font/ttf"
    } else if ext.eq_ignore_ascii_case("otf") {
        "font/otf"
    } else if ext.eq_ignore_ascii_case("woff2") {
        "font/woff2"
    } else {
        "application/octet-stream"
    }
}

#[allow(clippy::large_enum_variant, reason = "one per registered source")]
enum SourceEntry {
    #[cfg(not(target_arch = "wasm32"))]
    Hybrid {
        hybrid: HybridAssetSource,
        default_max_bytes: usize,
    },
    Bundle {
        bundle: BundleAssetSource,
        manifest: Option<Arc<AssetManifest>>,
        default_max_bytes: usize,
    },
}

impl SourceEntry {
    fn manifest(&self) -> Option<&AssetManifest> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Hybrid { hybrid, .. } => Some(hybrid.manifest()),
            Self::Bundle { manifest, .. } => manifest.as_deref(),
        }
    }

    fn load_with_max_bytes(&self, uri: &str, max_bytes: usize) -> Result<WireAssetPayload, NvModStatus> {
        let default_limit = match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Hybrid { default_max_bytes, .. } => *default_max_bytes,
            Self::Bundle { default_max_bytes, .. } => *default_max_bytes,
        };
        let limit = if max_bytes == 0 {
            default_limit
        } else {
            max_bytes
        };
        let loaded = match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Hybrid { hybrid, .. } => hybrid.load_with_max_bytes(uri, limit),
            Self::Bundle { bundle, .. } => bundle.load_with_max_bytes(uri, limit),
        };
        match loaded {
            None => Err(NvModStatus::InvalidArg),
            Some(Err(err)) => Err(map_asset_error(&err)),
            Some(Ok(payload)) => Ok(WireAssetPayload {
                bytes: payload.bytes.to_vec(),
                mime_hint: infer_mime_hint(uri).to_owned(),
            }),
        }
    }
}

/// Thread-safe Direct-FFI engine owning configured bundled/hybrid asset sources keyed by
/// [`AssetSourceHandle`] and executing off-UI async loads with cooperative cancellation.
pub struct DirectAssetsEngine {
    next_id: AtomicU64,
    sources: RwLock<HashMap<u64, Arc<SourceEntry>>>,
    inflight: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
}

impl std::fmt::Debug for DirectAssetsEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectAssetsEngine")
            .field("live_sources", &self.live_source_count())
            .finish()
    }
}

impl Default for DirectAssetsEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectAssetsEngine {
    /// Creates an empty [`DirectAssetsEngine`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            sources: RwLock::new(HashMap::new()),
            inflight: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Returns the number of live [`AssetSourceHandle`]s.
    #[must_use]
    pub fn live_source_count(&self) -> usize {
        self.sources.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    fn get_source(&self, handle: AssetSourceHandle) -> Result<Arc<SourceEntry>, NvModStatus> {
        let raw = handle.raw();
        if raw == 0 {
            return Err(NvModStatus::NullHandle);
        }
        self.sources
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&raw)
            .cloned()
            .ok_or(NvModStatus::NullHandle)
    }

    fn open_source_impl(&self, cfg: AssetSourceConfig) -> Result<AssetSourceHandle, NvModStatus> {
        let max_asset_bytes = if cfg.max_asset_bytes == 0 {
            DEFAULT_MAX_ASSET_BYTES
        } else {
            cfg.max_asset_bytes as usize
        };

        #[cfg(target_arch = "wasm32")]
        let entry = {
            let _ = (&cfg.root_dir, &cfg.cache_dir, cfg.cache_max_bytes, cfg.allow_loopback);
            SourceEntry::Bundle {
                bundle: BundleAssetSource::discover().with_max_bytes(max_asset_bytes),
                manifest: web_asset_manifest(),
                default_max_bytes: max_asset_bytes,
            }
        };

        #[cfg(not(target_arch = "wasm32"))]
        let entry = {
            let root = match cfg.root_dir {
                Some(ref dir) if !dir.is_empty() => std::path::PathBuf::from(dir),
                _ => bundle_asset_root().ok_or(NvModStatus::NotFound)?,
            };
            if let Some(manifest_path) = discover_manifest_for_root(&root) {
                let raw = std::fs::read(&manifest_path).map_err(|_| NvModStatus::IoError)?;
                let manifest =
                    Arc::new(AssetManifest::decode(&raw).map_err(|e| map_manifest_error(&e))?);
                let cache_dir = match cfg.cache_dir {
                    Some(ref dir) if !dir.is_empty() => std::path::PathBuf::from(dir),
                    _ => default_asset_cache_dir(),
                };
                let cache_max = if cfg.cache_max_bytes == 0 {
                    DEFAULT_ASSET_CACHE_MAX_BYTES
                } else {
                    cfg.cache_max_bytes
                };
                let allow_loopback = cfg.allow_loopback || is_loopback_base_url(manifest.base_url());
                let remote_cfg = RemoteAssetConfig::new(cache_dir)
                    .with_cache_max_bytes(cache_max)
                    .with_max_asset_bytes(max_asset_bytes)
                    .with_allow_loopback(allow_loopback);
                SourceEntry::Hybrid {
                    hybrid: HybridAssetSource::new(
                        BundleAssetSource::from_dir(root).with_max_bytes(max_asset_bytes),
                        manifest,
                        remote_cfg,
                    ),
                    default_max_bytes: max_asset_bytes,
                }
            } else {
                SourceEntry::Bundle {
                    bundle: BundleAssetSource::from_dir(root).with_max_bytes(max_asset_bytes),
                    manifest: None,
                    default_max_bytes: max_asset_bytes,
                }
            }
        };

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.sources
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, Arc::new(entry));
        Ok(AssetSourceHandle(id))
    }

    fn close_source_impl(&self, source: AssetSourceHandle) -> Result<(), NvModStatus> {
        let raw = source.raw();
        if raw == 0 {
            return Err(NvModStatus::NullHandle);
        }
        let removed = self
            .sources
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&raw);
        if removed.is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn load_impl(
        &self,
        source: AssetSourceHandle,
        uri: &str,
        max_bytes: u32,
    ) -> Result<WireAssetPayload, NvModStatus> {
        let src = self.get_source(source)?;
        src.load_with_max_bytes(uri, max_bytes as usize)
    }

    fn load_async_impl(
        &self,
        request_id: u64,
        source: AssetSourceHandle,
        uri: &str,
        max_bytes: u32,
        done: impl FnOnce(Result<WireAssetPayload, NvModStatus>) + Send + 'static,
    ) {
        let src = match self.get_source(source) {
            Ok(s) => s,
            Err(st) => {
                done(Err(st));
                return;
            }
        };
        #[cfg(target_arch = "wasm32")]
        {
            let _ = request_id;
            done(src.load_with_max_bytes(uri, max_bytes as usize));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let uri_owned = uri.to_owned();
            let cancel = Arc::new(AtomicBool::new(false));
            {
                let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
                map.insert(request_id, Arc::clone(&cancel));
            }
            let done_slot = Arc::new(Mutex::new(Some(done)));
            let done_bg = Arc::clone(&done_slot);
            let inflight = Arc::clone(&self.inflight);
            let spawn_res = std::thread::Builder::new()
                .name("nv-assets-load".into())
                .spawn(move || {
                    let res = if cancel.load(Ordering::Acquire) {
                        Err(NvModStatus::Cancelled)
                    } else {
                        let out = src.load_with_max_bytes(&uri_owned, max_bytes as usize);
                        if cancel.load(Ordering::Acquire) {
                            Err(NvModStatus::Cancelled)
                        } else {
                            out
                        }
                    };
                    {
                        let mut map = inflight.lock().unwrap_or_else(|e| e.into_inner());
                        map.remove(&request_id);
                    }
                    if let Some(cb) = done_bg.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        cb(res);
                    }
                });
            if spawn_res.is_err() {
                {
                    let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
                    map.remove(&request_id);
                }
                if let Some(cb) = done_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    cb(Err(NvModStatus::InternalError));
                }
            }
        }
    }

    fn cancel_request_impl(&self, request_id: u64) {
        if let Some(flag) = self
            .inflight
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&request_id)
        {
            flag.store(true, Ordering::Release);
        }
    }

    fn decode_manifest_impl(&self, bytes: &[u8]) -> Result<AssetManifestSummary, NvModStatus> {
        let manifest = AssetManifest::decode(bytes).map_err(|e| map_manifest_error(&e))?;
        Ok(AssetManifestSummary {
            base_url: manifest.base_url().to_owned(),
            entry_count: u32::try_from(manifest.len()).unwrap_or(u32::MAX),
        })
    }

    fn lookup_manifest_impl(
        &self,
        source: AssetSourceHandle,
        rel_path: &str,
    ) -> Result<Option<WireManifestEntry>, NvModStatus> {
        let src = self.get_source(source)?;
        validate_manifest_rel_path(rel_path).map_err(|e| map_manifest_error(&e))?;
        let Some(manifest) = src.manifest() else {
            return Ok(None);
        };
        let found = manifest
            .lookup(rel_path)
            .map_err(|e| map_manifest_error(&e))?;
        Ok(found.map(|e| WireManifestEntry {
            rel_path: e.path.clone(),
            size_bytes: e.size,
            sha256_hex: e.sha256_hex(),
            bundled: e.is_bundled(),
            remote: e.is_remote(),
        }))
    }

    fn remote_url_for_impl(
        &self,
        source: AssetSourceHandle,
        rel_path: &str,
    ) -> Result<Option<String>, NvModStatus> {
        let src = self.get_source(source)?;
        validate_manifest_rel_path(rel_path).map_err(|e| map_manifest_error(&e))?;
        let Some(manifest) = src.manifest() else {
            return Ok(None);
        };
        manifest
            .remote_url_for(rel_path)
            .map_err(|e| map_manifest_error(&e))
    }

    fn asset_web_url_impl(
        &self,
        uri: &str,
        base: Option<&str>,
    ) -> Result<Option<String>, NvModStatus> {
        let manifest = web_asset_manifest();
        let eff_base = base.unwrap_or(WEB_ASSET_BASE);
        match asset_web_url_with_base(uri, eff_base, manifest.as_deref()) {
            None => Ok(None),
            Some(Ok(url)) => Ok(Some(url)),
            Some(Err(err)) => Err(map_asset_error(&err)),
        }
    }

    #[inline]
    fn validate_rel_path_impl(&self, rel_path: &str) -> Result<(), NvModStatus> {
        validate_manifest_rel_path(rel_path).map_err(|e| map_manifest_error(&e))
    }
}

macro_rules! impl_assets_hybrid {
    ($ty:ty) => {
        impl AssetsHybrid for $ty {
            #[inline]
            fn open_source(&mut self, cfg: AssetSourceConfig) -> Result<AssetSourceHandle, NvModStatus> {
                self.open_source_impl(cfg)
            }

            #[inline]
            fn close_source(&mut self, source: AssetSourceHandle) -> Result<(), NvModStatus> {
                self.close_source_impl(source)
            }

            #[inline]
            fn load(
                &mut self,
                source: AssetSourceHandle,
                uri: &str,
                max_bytes: u32,
            ) -> Result<WireAssetPayload, NvModStatus> {
                self.load_impl(source, uri, max_bytes)
            }

            fn load_async(
                &mut self,
                request_id: u64,
                source: AssetSourceHandle,
                uri: &str,
                max_bytes: u32,
                done: impl FnOnce(Result<WireAssetPayload, NvModStatus>) + Send + 'static,
            ) {
                self.load_async_impl(request_id, source, uri, max_bytes, done);
            }

            fn load_async_cancel(&mut self, request_id: u64) {
                self.cancel_request_impl(request_id);
            }

            #[inline]
            fn decode_manifest(&mut self, bytes: &[u8]) -> Result<AssetManifestSummary, NvModStatus> {
                self.decode_manifest_impl(bytes)
            }

            #[inline]
            fn lookup_manifest(
                &mut self,
                source: AssetSourceHandle,
                rel_path: &str,
            ) -> Result<Option<WireManifestEntry>, NvModStatus> {
                self.lookup_manifest_impl(source, rel_path)
            }

            #[inline]
            fn remote_url_for(
                &mut self,
                source: AssetSourceHandle,
                rel_path: &str,
            ) -> Result<Option<String>, NvModStatus> {
                self.remote_url_for_impl(source, rel_path)
            }

            #[inline]
            fn asset_web_url(
                &mut self,
                uri: &str,
                base: Option<String>,
            ) -> Result<Option<String>, NvModStatus> {
                self.asset_web_url_impl(uri, base.as_deref())
            }

            #[inline]
            fn validate_rel_path(&mut self, rel_path: &str) -> Result<(), NvModStatus> {
                self.validate_rel_path_impl(rel_path)
            }
        }
    };
}

impl_assets_hybrid!(DirectAssetsEngine);
impl_assets_hybrid!(&DirectAssetsEngine);
