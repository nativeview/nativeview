//! Non-blocking background font loader ([`AsyncFontLoader`]) backed by
//! [`nativeview_resources::ResourceWorkerPool`] and [`nativeview_resources::CoalescedWake`].
//!
//! Resolves `asset://fonts/...` (and any `asset://` font URI) through an [`AssetSource`] (such as
//! [`crate::HybridAssetSource`] or [`AssetSourceChain::global`]):
//! - Bundled local fonts can load via the fast path without network I/O.
//! - Remote-only fonts are fetched off the UI thread with SHA-256 verification and on-disk caching,
//!   registered into the active platform text engine (`CosmicTextEngine::load_font_bytes` on Skia,
//!   `CTFontManagerRegisterGraphicsFont` on Apple, `Typeface` on Android, `FontFace` on Web), and
//!   signal the host's coalesced wake callback so text re-layouts and repaints automatically.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use nativeview_resources::external_frame::FrameWakeFn;
use nativeview_resources::{
    decode_relative_asset_path, AssetSource, AssetSourceChain, ResourceGeneration,
    ResourceWorkerConfig, ResourceWorkerJob, ResourceWorkerPool,
};

use crate::remote::HybridAssetSource;
use crate::strip_asset_scheme;

/// Callback invoked when font bytes have been loaded and verified, registering them into the
/// platform text engine (e.g. `CosmicTextEngine::load_font_bytes`,
/// `CTFontManagerRegisterGraphicsFont`). Returns `true` if at least one face was registered.
pub type FontRegisterFn = Arc<dyn Fn(&str, Vec<u8>) -> bool + Send + Sync>;

/// Lifecycle state of a font URI tracked by [`AsyncFontLoader`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsyncFontStatus {
    /// Font bytes were loaded and registered into the text engine.
    Loaded,
    /// Background fetch/registration is currently queued or running.
    Pending,
    /// URI was invalid, missing, failed integrity verification, or failed registration.
    Failed,
}

enum FontAssetBackend {
    Global,
    Custom(Arc<dyn AssetSource>),
    Hybrid(Arc<HybridAssetSource>),
}

impl FontAssetBackend {
    fn try_local_fast_path(&self, uri: &str, decoded_rel: &str) -> Option<Vec<u8>> {
        match self {
            Self::Hybrid(hybrid) => {
                let entry = hybrid.manifest().lookup(decoded_rel).ok().flatten();
                let is_local = match entry {
                    Some(e) => e.is_bundled(),
                    None => true,
                };
                if !is_local {
                    return None;
                }
                hybrid
                    .bundle()
                    .load(uri)
                    .and_then(Result::ok)
                    .map(|p| p.bytes.into_vec())
            }
            Self::Global | Self::Custom(_) => None,
        }
    }

    fn load_blocking(&self, uri: &str) -> Option<Vec<u8>> {
        match self {
            Self::Global => AssetSourceChain::global()
                .load(uri)
                .and_then(Result::ok)
                .map(|p| p.bytes.into_vec()),
            Self::Custom(src) => src.load(uri).and_then(Result::ok).map(|p| p.bytes.into_vec()),
            Self::Hybrid(hybrid) => hybrid
                .load(uri)
                .and_then(Result::ok)
                .map(|p| p.bytes.into_vec()),
        }
    }
}

/// Non-blocking async loader for `asset://` fonts that fetches remote fonts off the UI thread,
/// registers them into the platform text engine, and fires a coalesced relayout/repaint wake.
pub struct AsyncFontLoader {
    backend: Arc<FontAssetBackend>,
    register: FontRegisterFn,
    states: Arc<Mutex<HashMap<String, AsyncFontStatus>>>,
    pool: ResourceWorkerPool<String, String>,
}

impl std::fmt::Debug for AsyncFontLoader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsyncFontLoader")
            .field("pool", &self.pool)
            .finish()
    }
}

impl AsyncFontLoader {
    /// Creates a loader resolving `asset://` font URIs via [`AssetSourceChain::global`].
    pub fn with_global_assets(register: FontRegisterFn) -> Self {
        Self::from_backend(Arc::new(FontAssetBackend::Global), register)
    }

    /// Creates a loader resolving `asset://` font URIs via an explicit [`AssetSource`].
    pub fn with_asset_source(source: Arc<dyn AssetSource>, register: FontRegisterFn) -> Self {
        Self::from_backend(Arc::new(FontAssetBackend::Custom(source)), register)
    }

    /// Creates a loader backed by a [`HybridAssetSource`] with a synchronous local-bundle fast
    /// path (avoiding flash-of-unstyled-text for bundled fonts) and async off-thread CDN fallback
    /// for remote-only fonts.
    pub fn with_hybrid_source(source: Arc<HybridAssetSource>, register: FontRegisterFn) -> Self {
        Self::from_backend(Arc::new(FontAssetBackend::Hybrid(source)), register)
    }

    fn from_backend(backend: Arc<FontAssetBackend>, register: FontRegisterFn) -> Self {
        let states: Arc<Mutex<HashMap<String, AsyncFontStatus>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let bg_backend = Arc::clone(&backend);
        let bg_register = Arc::clone(&register);
        let bg_states = Arc::clone(&states);

        let pool = ResourceWorkerPool::new(
            ResourceWorkerConfig {
                name_prefix: "nv-font-load",
                max_queue_cap: 64,
                worker_count: Some(2),
            },
            move |job: ResourceWorkerJob<String, String>| {
                let uri = job.payload;
                let registered = match bg_backend.load_blocking(&uri) {
                    Some(bytes) if !bytes.is_empty() => (bg_register)(&uri, bytes),
                    _ => false,
                };
                let next = if registered {
                    AsyncFontStatus::Loaded
                } else {
                    AsyncFontStatus::Failed
                };
                bg_states
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(job.key, next);
                registered
            },
        );

        Self {
            backend,
            register,
            states,
            pool,
        }
    }

    /// Installs or clears the coalesced wake callback fired after a background font registers.
    pub fn set_wake_sink(&self, sink: Option<FrameWakeFn>) {
        self.pool.set_wake_sink(sink);
    }

    /// Clears the pending wake flag after the host consumes a relayout/repaint wake.
    #[inline]
    pub fn clear_wake_pending(&self) {
        self.pool.clear_wake_pending();
    }

    /// Returns the current [`AsyncFontStatus`] for `uri`, if previously requested.
    #[must_use]
    pub fn status(&self, uri: &str) -> Option<AsyncFontStatus> {
        let rel = strip_asset_scheme(uri)?;
        let decoded = decode_relative_asset_path(rel).ok()?;
        self.states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&decoded)
            .copied()
    }

    /// Requests loading `uri` (`asset://fonts/...`) without blocking the UI thread on network I/O.
    ///
    /// - Returns [`AsyncFontStatus::Loaded`] immediately if already loaded or satisfied by a
    ///   bundled local fast path.
    /// - Returns [`AsyncFontStatus::Pending`] after enqueuing a deduplicated background fetch.
    /// - Returns [`AsyncFontStatus::Failed`] for invalid/traversal URIs or previously failed loads
    ///   (call [`Self::retry_failed`] to clear a failed entry).
    pub fn request(&self, uri: &str) -> AsyncFontStatus {
        let Some(rel) = strip_asset_scheme(uri) else {
            return AsyncFontStatus::Failed;
        };
        let Ok(decoded) = decode_relative_asset_path(rel) else {
            return AsyncFontStatus::Failed;
        };

        {
            let guard = self.states.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&status) = guard.get(&decoded) {
                return status;
            }
        }

        if let Some(local_bytes) = self.backend.try_local_fast_path(uri, &decoded) {
            let status = if !local_bytes.is_empty() && (self.register)(uri, local_bytes) {
                AsyncFontStatus::Loaded
            } else {
                AsyncFontStatus::Failed
            };
            self.states
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(decoded, status);
            if status == AsyncFontStatus::Loaded {
                self.pool.notify_wake_coalesced();
            }
            return status;
        }

        {
            let mut guard = self.states.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&status) = guard.get(&decoded) {
                return status;
            }
            guard.insert(decoded.clone(), AsyncFontStatus::Pending);
        }

        let outcome = self.pool.enqueue(ResourceWorkerJob {
            key: decoded.clone(),
            generation: ResourceGeneration::INITIAL,
            frame_epoch: 1,
            payload: uri.to_owned(),
        });
        if !outcome.is_accepted() {
            self.states
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&decoded);
            return AsyncFontStatus::Failed;
        }
        AsyncFontStatus::Pending
    }

    /// Clears a [`AsyncFontStatus::Failed`] entry so a subsequent [`Self::request`] retries it.
    pub fn retry_failed(&self, uri: &str) {
        let Some(rel) = strip_asset_scheme(uri) else {
            return;
        };
        let Ok(decoded) = decode_relative_asset_path(rel) else {
            return;
        };
        let mut guard = self.states.lock().unwrap_or_else(|e| e.into_inner());
        if guard.get(&decoded) == Some(&AsyncFontStatus::Failed) {
            guard.remove(&decoded);
        }
    }

    /// Blocks until every queued/active background font load finishes (for deterministic tests).
    pub fn drain(&self) {
        self.pool.drain();
    }

    /// Shuts down worker threads cleanly.
    pub fn shutdown(&self) {
        self.pool.shutdown();
    }
}
