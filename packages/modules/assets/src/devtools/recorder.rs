//! Registry, bounded load log, and instrumented `AssetSource`/`FontSource` wrappers for `"nv.assets"`.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nativeview_abi::DurationUs;
use nativeview_resources::{AssetError, AssetPayload, AssetSource, FontFaceData, FontQuery, FontSource};

use crate::BundleAssetSource;

/// Default bounded ring-buffer capacity for recorded asset load events.
pub const DEFAULT_ASSETS_LOG_CAPACITY: usize = 256;

/// Coarse asset category displayed in DevTools badges and snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    Image,
    Font,
    Data,
    Shader,
    Audio,
    Video,
    Other,
}

impl AssetKind {
    /// Infers an [`AssetKind`] from a URI or file path extension.
    #[must_use]
    pub fn infer_from_uri(uri: &str) -> Self {
        let clean = uri.split(['?', '#']).next().unwrap_or(uri);
        let Some((_, ext)) = clean.rsplit_once('.') else {
            return Self::Other;
        };
        if ext.eq_ignore_ascii_case("png")
            || ext.eq_ignore_ascii_case("jpg")
            || ext.eq_ignore_ascii_case("jpeg")
            || ext.eq_ignore_ascii_case("webp")
            || ext.eq_ignore_ascii_case("svg")
            || ext.eq_ignore_ascii_case("gif")
            || ext.eq_ignore_ascii_case("ico")
            || ext.eq_ignore_ascii_case("avif")
        {
            Self::Image
        } else if ext.eq_ignore_ascii_case("ttf")
            || ext.eq_ignore_ascii_case("otf")
            || ext.eq_ignore_ascii_case("ttc")
            || ext.eq_ignore_ascii_case("woff")
            || ext.eq_ignore_ascii_case("woff2")
        {
            Self::Font
        } else if ext.eq_ignore_ascii_case("wgsl")
            || ext.eq_ignore_ascii_case("glsl")
            || ext.eq_ignore_ascii_case("spv")
            || ext.eq_ignore_ascii_case("sksl")
        {
            Self::Shader
        } else if ext.eq_ignore_ascii_case("mp3")
            || ext.eq_ignore_ascii_case("wav")
            || ext.eq_ignore_ascii_case("ogg")
            || ext.eq_ignore_ascii_case("flac")
            || ext.eq_ignore_ascii_case("m4a")
        {
            Self::Audio
        } else if ext.eq_ignore_ascii_case("mp4")
            || ext.eq_ignore_ascii_case("webm")
            || ext.eq_ignore_ascii_case("mov")
            || ext.eq_ignore_ascii_case("mkv")
        {
            Self::Video
        } else if ext.eq_ignore_ascii_case("json")
            || ext.eq_ignore_ascii_case("toml")
            || ext.eq_ignore_ascii_case("txt")
            || ext.eq_ignore_ascii_case("md")
            || ext.eq_ignore_ascii_case("bin")
            || ext.eq_ignore_ascii_case("yaml")
            || ext.eq_ignore_ascii_case("yml")
        {
            Self::Data
        } else {
            Self::Other
        }
    }

    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Font => "font",
            Self::Data => "data",
            Self::Shader => "shader",
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Other => "other",
        }
    }

    #[inline]
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::Image => "IMAGE",
            Self::Font => "FONT",
            Self::Data => "DATA",
            Self::Shader => "SHADER",
            Self::Audio => "AUDIO",
            Self::Video => "VIDEO",
            Self::Other => "ASSET",
        }
    }
}

/// Per-asset metadata and cache statistics tracked by [`AssetsDevToolsRecorder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetRecord {
    pub id: String,
    pub kind: AssetKind,
    pub byte_size: u64,
    pub media_type: Option<String>,
    pub source_name: String,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub load_count: u64,
    pub last_duration_us: DurationUs,
    pub last_error: Option<String>,
}

/// Input descriptor passed to [`AssetsDevToolsRecorder::record_load`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetLoadSample {
    pub id: String,
    pub kind: AssetKind,
    pub byte_size: u64,
    pub cache_hit: bool,
    pub duration_us: DurationUs,
    pub source_name: String,
    pub media_type: Option<String>,
}

/// One load/error event retained in [`AssetsDevToolsRecorder`]'s bounded ring buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetLoadEvent {
    pub seq: u64,
    pub id: String,
    pub kind: AssetKind,
    pub byte_size: u64,
    pub cache_hit: bool,
    pub duration_us: DurationUs,
    pub error: Option<String>,
}

/// Aggregate cache & asset statistics.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AssetsDevToolsStats {
    pub registered_count: usize,
    pub total_bytes: u64,
    pub total_loads: u64,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub error_count: u64,
    pub hit_rate_pct: f64,
}

#[derive(Debug)]
struct RecorderInner {
    capacity: usize,
    next_seq: u64,
    revision: u64,
    bundle_root: Option<PathBuf>,
    max_bytes: Option<usize>,
    assets: BTreeMap<String, AssetRecord>,
    log: VecDeque<AssetLoadEvent>,
    total_loads: u64,
    cache_hits: u64,
    cache_misses: u64,
    error_count: u64,
}

/// Thread-safe registry & load-event recorder feeding [`super::assets_devtools_plugin`].
#[derive(Debug, Clone)]
pub struct AssetsDevToolsRecorder {
    inner: Arc<Mutex<RecorderInner>>,
}

impl Default for AssetsDevToolsRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl AssetsDevToolsRecorder {
    /// Creates a new recorder with [`DEFAULT_ASSETS_LOG_CAPACITY`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_ASSETS_LOG_CAPACITY)
    }

    /// Creates a new recorder retaining at most `capacity` (clamped to `>= 1`) load events.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Arc::new(Mutex::new(RecorderInner {
                capacity: cap,
                next_seq: 1,
                revision: 1,
                bundle_root: None,
                max_bytes: None,
                assets: BTreeMap::new(),
                log: VecDeque::with_capacity(cap.min(64)),
                total_loads: 0,
                cache_hits: 0,
                cache_misses: 0,
                error_count: 0,
            })),
        }
    }

    /// Records the configured root and byte cap of a [`BundleAssetSource`].
    #[must_use]
    pub fn with_bundle_source(self, source: &BundleAssetSource) -> Self {
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.bundle_root = source.root().map(PathBuf::from);
            guard.max_bytes = Some(source.max_bytes());
            guard.revision = guard.revision.wrapping_add(1);
        }
        self
    }

    /// Sets or updates the displayed bundle root path.
    pub fn set_bundle_root(&self, root: Option<PathBuf>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.bundle_root = root;
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Registers a known/preloaded asset without incrementing load event counters.
    pub fn register_asset(
        &self,
        id: impl Into<String>,
        kind: AssetKind,
        byte_size: u64,
        source_name: impl Into<String>,
    ) {
        let id = id.into();
        let source_name = source_name.into();
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .assets
            .entry(id.clone())
            .and_modify(|rec| {
                rec.kind = kind;
                rec.byte_size = byte_size;
                rec.source_name = source_name.clone();
            })
            .or_insert_with(|| AssetRecord {
                id,
                kind,
                byte_size,
                media_type: None,
                source_name,
                cache_hits: 0,
                cache_misses: 0,
                load_count: 0,
                last_duration_us: DurationUs::ZERO,
                last_error: None,
            });
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Records a successful asset load (cache hit or miss) and appends to the bounded event log.
    pub fn record_load(&self, sample: AssetLoadSample) -> u64 {
        let AssetLoadSample {
            id,
            kind,
            byte_size,
            cache_hit,
            duration_us,
            source_name,
            media_type,
        } = sample;
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let seq = guard.next_seq;
        guard.next_seq = guard.next_seq.wrapping_add(1).max(1);
        guard.total_loads = guard.total_loads.saturating_add(1);
        if cache_hit {
            guard.cache_hits = guard.cache_hits.saturating_add(1);
        } else {
            guard.cache_misses = guard.cache_misses.saturating_add(1);
        }

        let entry = guard.assets.entry(id.clone()).or_insert_with(|| AssetRecord {
            id: id.clone(),
            kind,
            byte_size,
            media_type: media_type.clone(),
            source_name: source_name.clone(),
            cache_hits: 0,
            cache_misses: 0,
            load_count: 0,
            last_duration_us: DurationUs::ZERO,
            last_error: None,
        });
        entry.kind = kind;
        entry.byte_size = byte_size;
        entry.source_name = source_name;
        if media_type.is_some() {
            entry.media_type = media_type;
        }
        entry.load_count = entry.load_count.saturating_add(1);
        if cache_hit {
            entry.cache_hits = entry.cache_hits.saturating_add(1);
        } else {
            entry.cache_misses = entry.cache_misses.saturating_add(1);
        }
        entry.last_duration_us = duration_us;
        entry.last_error = None;

        if guard.log.len() == guard.capacity {
            guard.log.pop_front();
        }
        guard.log.push_back(AssetLoadEvent {
            seq,
            id,
            kind,
            byte_size,
            cache_hit,
            duration_us,
            error: None,
        });
        guard.revision = guard.revision.wrapping_add(1);
        seq
    }

    /// Records a failed asset load and appends an error event to the bounded log.
    pub fn record_error(
        &self,
        id: impl Into<String>,
        kind: AssetKind,
        duration_us: u64,
        source_name: impl Into<String>,
        error: impl Into<String>,
    ) -> u64 {
        let id = id.into();
        let source_name = source_name.into();
        let error = error.into();
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let seq = guard.next_seq;
        guard.next_seq = guard.next_seq.wrapping_add(1).max(1);
        guard.total_loads = guard.total_loads.saturating_add(1);
        guard.cache_misses = guard.cache_misses.saturating_add(1);
        guard.error_count = guard.error_count.saturating_add(1);

        let entry = guard.assets.entry(id.clone()).or_insert_with(|| AssetRecord {
            id: id.clone(),
            kind,
            byte_size: 0,
            media_type: None,
            source_name: source_name.clone(),
            cache_hits: 0,
            cache_misses: 0,
            load_count: 0,
            last_duration_us: DurationUs::ZERO,
            last_error: None,
        });
        entry.kind = kind;
        entry.source_name = source_name;
        entry.load_count = entry.load_count.saturating_add(1);
        entry.cache_misses = entry.cache_misses.saturating_add(1);
        entry.last_duration_us = DurationUs(duration_us);
        entry.last_error = Some(error.clone());

        if guard.log.len() == guard.capacity {
            guard.log.pop_front();
        }
        guard.log.push_back(AssetLoadEvent {
            seq,
            id,
            kind,
            byte_size: 0,
            cache_hit: false,
            duration_us: DurationUs(duration_us),
            error: Some(error),
        });
        guard.revision = guard.revision.wrapping_add(1);
        seq
    }

    /// Returns the configured bundle root path, if known.
    pub fn bundle_root(&self) -> Option<PathBuf> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .bundle_root
            .clone()
    }

    /// Returns the configured maximum asset byte cap, if known.
    pub fn max_bytes(&self) -> Option<usize> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .max_bytes
    }

    /// Returns all tracked assets sorted by id.
    pub fn assets(&self) -> Vec<AssetRecord> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .assets
            .values()
            .cloned()
            .collect()
    }

    /// Returns all currently retained load events in oldest-to-newest order.
    pub fn log(&self) -> Vec<AssetLoadEvent> {
        nativeview_abi::clone_deque_entries(&nativeview_abi::lock_unpoison(&self.inner).log)
    }

    /// Returns aggregate asset/cache statistics.
    pub fn stats(&self) -> AssetsDevToolsStats {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let total_bytes: u64 = guard.assets.values().map(|a| a.byte_size).sum();
        let total_lookups = guard.cache_hits.saturating_add(guard.cache_misses);
        let hit_rate_pct = if total_lookups == 0 {
            0.0
        } else {
            (guard.cache_hits as f64 / total_lookups as f64) * 100.0
        };
        AssetsDevToolsStats {
            registered_count: guard.assets.len(),
            total_bytes,
            total_loads: guard.total_loads,
            cache_hits: guard.cache_hits,
            cache_misses: guard.cache_misses,
            error_count: guard.error_count,
            hit_rate_pct,
        }
    }

    /// Clears the load event log and resets error flags while preserving registered asset metadata.
    pub fn clear_log(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.log.clear();
        guard.error_count = 0;
        for rec in guard.assets.values_mut() {
            rec.last_error = None;
        }
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Monotonic revision bumped on recorder mutations.
    pub fn revision(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revision
    }
}

/// [`AssetSource`] wrapper that records every load and error into [`AssetsDevToolsRecorder`].
#[derive(Debug, Clone)]
pub struct InstrumentedAssetSource<S: AssetSource> {
    inner: S,
    recorder: AssetsDevToolsRecorder,
}

impl<S: AssetSource> InstrumentedAssetSource<S> {
    /// Wraps `source` so every [`AssetSource::load`] is captured in `recorder`.
    #[must_use]
    pub fn new(inner: S, recorder: AssetsDevToolsRecorder) -> Self {
        Self { inner, recorder }
    }

    #[inline]
    pub fn inner(&self) -> &S {
        &self.inner
    }

    #[inline]
    pub fn recorder(&self) -> &AssetsDevToolsRecorder {
        &self.recorder
    }
}

impl<S: AssetSource> AssetSource for InstrumentedAssetSource<S> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn can_load(&self, uri: &str) -> bool {
        self.inner.can_load(uri)
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        #[cfg(not(target_arch = "wasm32"))]
        let started = std::time::Instant::now();
        let res = self.inner.load(uri)?;
        #[cfg(not(target_arch = "wasm32"))]
        let dur_us = started.elapsed().as_micros() as u64;
        #[cfg(target_arch = "wasm32")]
        let dur_us = 0u64;

        let kind = AssetKind::infer_from_uri(uri);
        match &res {
            Ok(payload) => {
                self.recorder.record_load(AssetLoadSample {
                    id: uri.to_owned(),
                    kind,
                    byte_size: payload.bytes.len() as u64,
                    cache_hit: false,
                    duration_us: DurationUs(dur_us),
                    source_name: self.inner.name().to_owned(),
                    media_type: payload.media_type.as_deref().map(str::to_owned),
                });
            }
            Err(err) => {
                self.recorder
                    .record_error(uri, kind, dur_us, self.inner.name(), err.to_string());
            }
        }
        Some(res)
    }
}

/// [`FontSource`] wrapper that records bundled font resolutions into [`AssetsDevToolsRecorder`].
#[derive(Debug, Clone)]
pub struct InstrumentedFontSource<S: FontSource> {
    inner: S,
    recorder: AssetsDevToolsRecorder,
}

impl<S: FontSource> InstrumentedFontSource<S> {
    /// Wraps `source` so font family and URI loads are captured in `recorder`.
    #[must_use]
    pub fn new(inner: S, recorder: AssetsDevToolsRecorder) -> Self {
        Self { inner, recorder }
    }
}

impl<S: FontSource> FontSource for InstrumentedFontSource<S> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn load_font(&self, query: &FontQuery<'_>) -> Option<Result<FontFaceData, AssetError>> {
        #[cfg(not(target_arch = "wasm32"))]
        let started = std::time::Instant::now();
        let res = self.inner.load_font(query)?;
        #[cfg(not(target_arch = "wasm32"))]
        let dur_us = started.elapsed().as_micros() as u64;
        #[cfg(target_arch = "wasm32")]
        let dur_us = 0u64;

        let id = format!(
            "font://{}:w{}{}",
            query.family,
            query.weight,
            if query.italic { ":italic" } else { "" }
        );
        match &res {
            Ok(face) => {
                self.recorder.record_load(AssetLoadSample {
                    id,
                    kind: AssetKind::Font,
                    byte_size: face.bytes.len() as u64,
                    cache_hit: false,
                    duration_us: DurationUs(dur_us),
                    source_name: self.inner.name().to_owned(),
                    media_type: Some("font/sfnt".to_owned()),
                });
            }
            Err(err) => {
                self.recorder
                    .record_error(id, AssetKind::Font, dur_us, self.inner.name(), err.to_string());
            }
        }
        Some(res)
    }

    fn load_uri(&self, uri: &str) -> Option<Result<FontFaceData, AssetError>> {
        #[cfg(not(target_arch = "wasm32"))]
        let started = std::time::Instant::now();
        let res = self.inner.load_uri(uri)?;
        #[cfg(not(target_arch = "wasm32"))]
        let dur_us = started.elapsed().as_micros() as u64;
        #[cfg(target_arch = "wasm32")]
        let dur_us = 0u64;

        match &res {
            Ok(face) => {
                self.recorder.record_load(AssetLoadSample {
                    id: uri.to_owned(),
                    kind: AssetKind::Font,
                    byte_size: face.bytes.len() as u64,
                    cache_hit: false,
                    duration_us: DurationUs(dur_us),
                    source_name: self.inner.name().to_owned(),
                    media_type: Some("font/sfnt".to_owned()),
                });
            }
            Err(err) => {
                self.recorder.record_error(
                    uri,
                    AssetKind::Font,
                    dur_us,
                    self.inner.name(),
                    err.to_string(),
                );
            }
        }
        Some(res)
    }
}
