//! Native system font discovery, HarfBuzz/Unicode shaping and measurement powered by
//! `cosmic-text` (with graceful fallback to the embedded 5x7 bitmap font metrics when zero system
//! fonts are installed). Glyphs are drawn by Skia from the shaped runs. Supports `font-weight`
//! (`100..=900` / named weights) and `text-align` (`left | center | right`).

#[cfg(target_os = "macos")]
mod apple;
pub(crate) mod cache;
mod fallback;
pub mod font_source;
pub mod paragraph;
#[cfg(test)]
mod min_content_tests;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use cosmic_text::{Attrs, Family, FontSystem, Weight};
use nativeview_layout::{CaretRect, TextHitPosition, TextMeasurer, TextMetrics, TextStyle};
pub use font_source::CosmicFontSource;
use nativeview_resources::{MemoryPressureHub, MemoryPressureLevel, MemoryTrimOutcome, MemoryTrimParticipant};
use crate::font::BitmapFontTextMeasurer;
use nativeview_store::lru::{IdentityU64BuildHasher, SlabLru};
use crate::text_cache::{line_height_for, sanitize_font_size, sanitize_font_weight, MeasureCacheEntry};
pub use crate::text_cache::{parse_font_weight, SkiaShapedGlyph, SkiaShapedRuns, TextAlign, DEFAULT_FONT_SIZE, DEFAULT_FONT_WEIGHT, LINE_HEIGHT_MULTIPLIER};

const MAX_MEASURE_CACHE_ENTRIES: usize = 4096;
const MAX_MEASURE_CACHE_BYTES: usize = 2 * 1024 * 1024;
const MAX_PARA_HIT_CACHE_ENTRIES: usize = 512;
const MAX_PARA_HIT_CACHE_BYTES: usize = 4 * 1024 * 1024;

pub(crate) use fallback::FontSystemSlot;

/// Thread-safe text shaping and measurement engine backed by `cosmic-text` (HarfBuzz +
/// `fontdb`), with automatic fallback to the embedded 5x7 bitmap font when no system fonts are
/// available.
pub struct CosmicTextEngine {
    pub(crate) engine_id: u64,
    font_system: Mutex<FontSystemSlot>,
    pub(crate) measure_cache: Mutex<SlabLru<u64, MeasureCacheEntry, IdentityU64BuildHasher>>,
    pub(crate) para_hit_cache:
        Mutex<SlabLru<u64, crate::text_paragraph::CachedParagraphHitLayout, IdentityU64BuildHasher>>,
    pub(crate) has_system_fonts: AtomicBool,
    pub(crate) loaded_font_count: AtomicUsize,
    pub(crate) font_epoch: AtomicU64,
    pub(crate) trim_epoch: AtomicU64,
    hub_registered: AtomicBool,
    #[cfg(test)]
    pub(crate) fail_face_load: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(crate) fail_only_face_id: Mutex<Option<cosmic_text::fontdb::ID>>,
    #[cfg(test)]
    pub(crate) face_load_calls: std::sync::atomic::AtomicU64,
}

impl std::fmt::Debug for CosmicTextEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CosmicTextEngine")
            .field("has_system_fonts", &self.has_system_fonts())
            .field("loaded_font_count", &self.loaded_font_count())
            .finish()
    }
}

impl Default for CosmicTextEngine {
    fn default() -> Self {
        Self::new()
    }
}

static SHARED_ENGINE: OnceLock<Arc<CosmicTextEngine>> = OnceLock::new();
static SYSTEM_LOCALE: OnceLock<String> = OnceLock::new();
static NEXT_ENGINE_ID: AtomicU64 = AtomicU64::new(1);

impl CosmicTextEngine {
    /// Starts an idempotent, non-blocking background warmup of the process-wide shared
    /// [`CosmicTextEngine`] (`fontdb` system font scan + fallback match-key priming) so the
    /// UI thread does not stall on cold startup text layout. Safe to call repeatedly or
    /// concurrently with [`Self::shared`] and [`Self::new`]; scans system fonts at most once.
    pub fn prewarm_shared() {
        if SHARED_ENGINE.get().is_some() { return; }
        static PREWARM_ONCE: Once = Once::new();
        PREWARM_ONCE.call_once(|| {
            let _ = std::thread::Builder::new().name("nv-font-prewarm".into()).spawn(|| { let _ = Self::shared(); });
        });
    }

    /// Number of process-wide OS `fontdb` system scans performed so far (`<= 1`).
    #[inline]
    pub fn system_font_scan_count() -> usize { fallback::system_font_scan_count() }

    /// Returns a process-wide shared `CosmicTextEngine` with warm font discovery,
    /// layout measurement and paragraph hit-test caches, auto-registered on
    /// [`MemoryPressureHub::global`].
    pub fn shared() -> Arc<Self> {
        Arc::clone(SHARED_ENGINE.get_or_init(|| {
            let (locale, db, needs_async_full_scan) = fallback::scan_system_locale_and_db();
            let _ = SYSTEM_LOCALE.set(locale.clone());
            let engine = Arc::new(Self::from_font_system_inner(
                fallback::make_font_system(locale, db),
                true,
            ));
            fallback::warm_font_system_fallbacks(&mut engine.lock_font_system());
            engine.hub_registered.store(true, Ordering::Release);
            MemoryPressureHub::global().register_weak(Arc::downgrade(&engine) as std::sync::Weak<dyn MemoryTrimParticipant>);
            #[cfg(not(target_os = "macos"))]
            if needs_async_full_scan {
                let bg = Arc::clone(&engine);
                let seeded = bg.loaded_font_count.load(Ordering::Acquire);
                let _ = std::thread::Builder::new().name("nv-font-full-scan".into()).spawn(move || {
                    let full_db = fallback::load_full_system_font_db();
                    let mut fs = bg.lock_font_system();
                    if bg.loaded_font_count.load(Ordering::Acquire) == seeded {
                        let cur_locale = fs.locale().to_owned();
                        fs.fs = fallback::make_font_system(cur_locale, full_db);
                    } else {
                        fs.fs.db_mut().load_system_fonts();
                    }
                    fallback::warm_font_system_fallbacks(&mut fs);
                    let count = fs.fs.db().len();
                    bg.loaded_font_count.store(count, Ordering::Release);
                    bg.has_system_fonts.store(count > 0, Ordering::Release);
                    bg.font_epoch.fetch_add(1, Ordering::AcqRel);
                    drop(fs);
                    bg.clear_caches();
                });
            }
            #[cfg(target_os = "macos")]
            let _ = needs_async_full_scan;
            engine
        }))
    }

    /// Returns `true` if this text engine is auto-registered on [`MemoryPressureHub::global`].
    #[inline]
    pub fn is_hub_registered(&self) -> bool { self.hub_registered.load(Ordering::Acquire) }

    /// Creates a new `CosmicTextEngine` reusing the single process-wide system `fontdb` scan
    /// and OS locale with BCP-47 CJK Han unification and cross-OS script fallback.
    pub fn new() -> Self {
        let shared = Self::shared();
        let locale = SYSTEM_LOCALE.get().cloned().unwrap_or_else(|| String::from("en-US"));
        let db = shared.lock_font_system().db().clone();
        Self::from_font_system_inner(fallback::make_font_system(locale, db), true)
    }

    /// Creates a new `CosmicTextEngine` with an explicit BCP-47 `locale` (e.g. `"zh-CN"`,
    /// `"zh-TW"`, `"ja-JP"`, `"ko-KR"`) sharing the single process-wide system `fontdb` scan.
    pub fn new_with_locale(locale: impl Into<String>) -> Self {
        let shared = Self::shared();
        let db = shared.lock_font_system().db().clone();
        Self::from_font_system_inner(fallback::make_font_system(locale.into(), db), true)
    }

    /// Creates a `CosmicTextEngine` from an explicit BCP-47 `locale` and `fontdb::Database`.
    pub fn with_locale_and_db(locale: impl Into<String>, db: cosmic_text::fontdb::Database) -> Self {
        Self::from_font_system(fallback::make_font_system(locale.into(), db))
    }

    /// Returns the active BCP-47 locale driving CJK Han unification and script fallback.
    pub fn locale(&self) -> String { self.lock_font_system().locale().to_owned() }

    /// Updates the active BCP-47 locale without rescanning `fontdb`, invalidating cached
    /// text measurements and renderer blobs when the locale changes.
    pub fn set_locale(&self, locale: &str) {
        let mut fs = self.lock_font_system();
        if fs.locale() == locale {
            return;
        }
        let new_locale = locale.to_owned();
        let empty = FontSystem::new_with_locale_and_db(String::new(), cosmic_text::fontdb::Database::new());
        struct UnwindGuard<'a> { engine: &'a CosmicTextEngine, armed: bool }
        impl Drop for UnwindGuard<'_> {
            fn drop(&mut self) {
                if self.armed {
                    self.engine.loaded_font_count.store(0, Ordering::Release);
                    self.engine.has_system_fonts.store(false, Ordering::Release);
                    self.engine.font_epoch.fetch_add(1, Ordering::AcqRel);
                    self.engine.clear_caches();
                }
            }
        }
        let mut guard = UnwindGuard { engine: self, armed: true };
        let (_, db) = std::mem::replace(&mut fs.fs, empty).into_locale_and_db();
        fs.fs = fallback::make_font_system(new_locale, db);
        guard.armed = false;
        self.font_epoch.fetch_add(1, Ordering::AcqRel);
        self.clear_caches();
    }

    /// Returns the primary family name of `face_id` in this engine's `fontdb`, if loaded.
    pub fn face_family_name(&self, face_id: cosmic_text::fontdb::ID) -> Option<String> {
        self.lock_font_system().db().face(face_id)?.families.first().map(|(n, _)| n.clone())
    }

    /// Creates a `CosmicTextEngine` from an explicit `cosmic_text::FontSystem`.
    pub fn from_font_system(font_system: FontSystem) -> Self {
        Self::from_font_system_inner(font_system, false)
    }

    fn from_font_system_inner(font_system: FontSystem, allow_system_demand: bool) -> Self {
        let loaded_font_count = font_system.db().len();
        let has_system_fonts = loaded_font_count > 0;
        let mut engine_id = NEXT_ENGINE_ID.fetch_add(1, Ordering::Relaxed);
        if engine_id == 0 { engine_id = NEXT_ENGINE_ID.fetch_add(1, Ordering::Relaxed); }
        let engine = Self {
            engine_id,
            font_system: Mutex::new(FontSystemSlot::new(font_system, allow_system_demand)),
            measure_cache: Mutex::new(SlabLru::with_initial_capacity_and_hasher(
                MAX_MEASURE_CACHE_ENTRIES,
                MAX_MEASURE_CACHE_BYTES,
                256,
                IdentityU64BuildHasher,
            )),
            para_hit_cache: Mutex::new(SlabLru::with_initial_capacity_and_hasher(
                MAX_PARA_HIT_CACHE_ENTRIES,
                MAX_PARA_HIT_CACHE_BYTES,
                64,
                IdentityU64BuildHasher,
            )),
            has_system_fonts: AtomicBool::new(has_system_fonts),
            loaded_font_count: AtomicUsize::new(loaded_font_count),
            font_epoch: AtomicU64::new(0),
            trim_epoch: AtomicU64::new(0),
            hub_registered: AtomicBool::new(false),
            #[cfg(test)]
            fail_face_load: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            fail_only_face_id: Mutex::new(None),
            #[cfg(test)]
            face_load_calls: std::sync::atomic::AtomicU64::new(0),
        };
        // Eagerly prime OS mutex storage so steady-state cache lookups allocate zero bytes.
        drop(engine.font_system.lock());
        drop(engine.measure_cache.lock());
        drop(engine.para_hit_cache.lock());
        engine
    }

    /// Creates a `CosmicTextEngine` with an empty font database to exercise the graceful
    /// bitmap-font fallback path deterministically.
    pub fn new_without_system_fonts() -> Self {
        Self::with_locale_and_db("en-US", cosmic_text::fontdb::Database::new())
    }

    /// Returns `true` when at least one system or dynamically loaded font face is available.
    #[inline]
    pub fn has_system_fonts(&self) -> bool {
        self.has_system_fonts.load(Ordering::Acquire)
    }

    /// Returns the total number of loaded faces currently registered in `fontdb`.
    #[inline]
    pub fn loaded_font_count(&self) -> usize {
        self.loaded_font_count.load(Ordering::Acquire)
    }

    /// Monotonic font-database epoch bumped whenever [`Self::load_font_bytes`] adds faces so
    /// renderer-side `TextBlob` / `Typeface` caches invalidate automatically.
    #[inline]
    pub fn font_epoch(&self) -> u64 {
        self.font_epoch.load(Ordering::Acquire)
    }

    /// Clears the cached text-measurement and paragraph hit-test LRU tables.
    pub fn clear_caches(&self) {
        if let Ok(mut guard) = self.measure_cache.lock() {
            guard.clear();
        }
        if let Ok(mut guard) = self.para_hit_cache.lock() {
            guard.clear();
        }
        self.trim_epoch.fetch_add(1, Ordering::AcqRel);
    }

    /// Monotonic trim epoch bumped on [`Self::clear_caches`] and [`Self::trim_memory`] to
    /// invalidate lock-free thread-local L1 measurement entries immediately.
    #[inline]
    pub fn trim_epoch(&self) -> u64 {
        self.trim_epoch.load(Ordering::Acquire)
    }

    /// Flushes stale text-measurement and paragraph caches and bumps [`Self::font_epoch`] so
    /// renderer-side `TextBlob`, `Paragraph`, and plugin picture caches invalidate on live OS
    /// font-scale / Dynamic Type changes.
    pub fn invalidate_text_scale(&self) {
        self.font_epoch.fetch_add(1, Ordering::AcqRel);
        self.clear_caches();
    }

    /// Number of live entries in the shared text-measurement LRU cache.
    #[inline]
    pub fn measure_cache_len(&self) -> usize {
        self.measure_cache
            .lock()
            .map(|g| g.len())
            .unwrap_or(0)
    }

    /// Number of live entries in the shared paragraph hit-test LRU cache.
    #[inline]
    pub fn para_hit_cache_len(&self) -> usize {
        self.para_hit_cache
            .lock()
            .map(|g| g.len())
            .unwrap_or(0)
    }

    /// Trims `measure_cache` and `para_hit_cache` according to `level` and returns exact
    /// reclaimed bytes and evicted entries.
    pub fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        fn trim_cache<V>(
            m: &Mutex<SlabLru<u64, V, IdentityU64BuildHasher>>,
            max_bytes: usize,
            level: MemoryPressureLevel,
        ) -> (usize, usize) {
            let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
            let (b0, e0) = (g.live_bytes(), g.len());
            let target = level.trim_target_bytes(max_bytes);
            if target == 0 { g.clear(); } else { g.trim_to_bytes(target); }
            (b0.saturating_sub(g.live_bytes()), e0.saturating_sub(g.len()))
        }
        let (b1, e1) = trim_cache(&self.measure_cache, MAX_MEASURE_CACHE_BYTES, level);
        let (b2, e2) = trim_cache(&self.para_hit_cache, MAX_PARA_HIT_CACHE_BYTES, level);
        self.trim_epoch.fetch_add(1, Ordering::AcqRel);
        MemoryTrimOutcome {
            bytes_freed: b1.saturating_add(b2),
            entries_evicted: e1.saturating_add(e2),
        }
    }

    pub(crate) fn attrs_for_weight(weight: u16) -> Attrs<'static> { Self::attrs_for(weight, false) }

    pub(crate) fn attrs_for(weight: u16, monospace: bool) -> Attrs<'static> {
        Attrs::new()
            .family(if monospace { Family::Monospace } else { Family::SansSerif })
            .weight(Weight(sanitize_font_weight(weight)))
    }

    pub(crate) fn lock_font_system(&self) -> std::sync::MutexGuard<'_, FontSystemSlot> {
        self.font_system.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[inline]
    pub(crate) fn sync_loaded_font_count(&self, slot: &FontSystemSlot) {
        let count = slot.fs.db().len();
        self.loaded_font_count.store(count, Ordering::Release);
        if count > 0 {
            self.has_system_fonts.store(true, Ordering::Release);
        }
    }

    /// Runs `f` with exclusive access to the underlying `cosmic_text::FontSystem`,
    /// allowing Skia capability leaves to reuse the already-discovered OS `fontdb`.
    pub fn with_font_system<R>(&self, f: impl FnOnce(&mut FontSystem) -> R) -> R {
        f(&mut self.lock_font_system())
    }

    /// Measures `text` at logical `font_size` under an optional `max_width` wrapping bound.
    pub fn measure_text(&self, text: &str, font_size: f32, max_width: Option<f32>) -> (f32, f32) {
        self.measure_text_styled(text, font_size, DEFAULT_FONT_WEIGHT, false, max_width)
    }

    /// Measures `text` at logical `font_size` and CSS `font_weight` (`100..=900`).
    pub fn measure_text_with_weight(&self, text: &str, font_size: f32, font_weight: u16, max_width: Option<f32>) -> (f32, f32) {
        self.measure_text_styled(text, font_size, font_weight, false, max_width)
    }

    /// Measures `text` at logical `font_size`, `font_weight`, and `monospace` family.
    pub fn measure_text_styled(&self, text: &str, font_size: f32, font_weight: u16, monospace: bool, max_width: Option<f32>) -> (f32, f32) {
        if text.is_empty() { return (0.0, 0.0); }
        if !self.has_system_fonts() { return BitmapFontTextMeasurer.measure_text(text, font_size, max_width); }
        let style = TextStyle {
            font_family: if monospace { "monospace" } else { "" },
            font_size: sanitize_font_size(font_size),
            font_weight: sanitize_font_weight(font_weight),
            ..TextStyle::default()
        };
        let m = self.measure_metrics_styled(text, &style, max_width);
        (m.width, m.height)
    }

    /// Measures sensitive `text` without reading from or inserting into `measure_cache`.
    pub fn measure_text_uncached(&self, text: &str, font_size: f32, font_weight: u16, max_width: Option<f32>) -> (f32, f32) {
        if text.is_empty() { return (0.0, 0.0); }
        if !self.has_system_fonts() { return BitmapFontTextMeasurer.measure_text(text, font_size, max_width); }
        let style = TextStyle {
            font_family: "",
            font_size: sanitize_font_size(font_size),
            font_weight: sanitize_font_weight(font_weight),
            ..TextStyle::default()
        };
        let m = self.measure_metrics_uncached(text, &style, max_width);
        (m.width, m.height)
    }
}

impl MemoryTrimParticipant for CosmicTextEngine {
    fn name(&self) -> &'static str {
        "cosmic-text-engine"
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        CosmicTextEngine::trim_memory(self, level)
    }
}

/// Measures with the unified cached HarfBuzz pipeline so `measure` and `measure_metrics` never diverge.
impl TextMeasurer for CosmicTextEngine {
    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        let m = self.measure_metrics_styled(text, style, max_width);
        (m.width, m.height)
    }

    fn measure_metrics(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
    ) -> TextMetrics {
        self.measure_metrics_styled(text, style, max_width)
    }

    fn caret_rect(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        byte_offset: usize,
    ) -> CaretRect {
        self.caret_rect_styled(text, style, max_width, byte_offset)
    }

    fn hit_test_offset(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        local_x: f32,
        local_y: f32,
    ) -> TextHitPosition {
        self.hit_test_offset_styled(text, style, max_width, local_x, local_y)
    }

    fn measure_paragraph(
        &self,
        view: &nativeview_abi::NvTextParagraphView,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.measure_paragraph_view(view, max_width)
    }

    fn hit_test_paragraph(
        &self,
        view: &nativeview_abi::NvTextParagraphView,
        box_width: f32,
        local_x: f32,
        local_y: f32,
    ) -> Option<nativeview_abi::NodeId> {
        self.hit_test_paragraph_view(view, box_width, local_x, local_y)
    }

    fn paragraph_run_bounds(
        &self,
        view: &nativeview_abi::NvTextParagraphView,
        box_width: f32,
        target: nativeview_abi::NodeId,
        store: &nativeview_store::NodeStore,
    ) -> Option<(f32, f32, f32, f32)> {
        if let Some(r) = self.inline_node_bounds(view, box_width, target, store) {
            return Some((r.x, r.y, r.width, r.height));
        }
        nativeview_layout::heuristic_paragraph_run_bounds(view, box_width, target, store)
    }

    fn move_caret_visual(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        caret: usize,
        delta: i32,
    ) -> usize {
        let shaped = self.shape_single_line(text, style.font_size, style.font_weight);
        shaped.move_caret_visual(text, caret, delta)
    }
}

use cosmic_text::{Buffer, Metrics, Shaping, Wrap};
use unicode_segmentation::UnicodeSegmentation;
use nativeview_engine::editing::{
    clamp_grapheme_boundary, next_grapheme_boundary, ShapedLineLayout, VisualGraphemeCluster,
};
impl CosmicTextEngine {
    /// Shapes a single line of text with full HarfBuzz + Unicode BiDi run ordering and returns
    /// visual left-to-right UAX #29 grapheme cluster geometry.
    pub fn shape_single_line(
        &self,
        text: &str,
        font_size: f32,
        font_weight: u16,
    ) -> ShapedLineLayout {
        if text.is_empty() {
            return ShapedLineLayout {
                rtl: false,
                line_width: 0.0,
                clusters: Vec::new(),
            };
        }

        let fs = sanitize_font_size(font_size);
        let weight = sanitize_font_weight(font_weight);

        if !self.has_system_fonts() {
            return shape_single_line_bitmap_fallback(text, fs);
        }

        let lh = line_height_for(fs);
        let attrs = Self::attrs_for_weight(weight);

        let (rtl, mut line_width, raw_clusters) = {
            let mut font_system = self.lock_font_system();
            if font_system.ensure_fonts_for_text(text, "") {
                self.sync_loaded_font_count(&font_system);
            }
            let mut buffer = Buffer::new_empty(Metrics::new(fs, lh));
            buffer.set_wrap(Wrap::None);
            buffer.set_size(None, None);
            buffer.set_text(text, &attrs, Shaping::Advanced, None);
            buffer.shape_until_scroll(&mut font_system, false);

            let Some(run) = buffer.layout_runs().next() else {
                return shape_single_line_bitmap_fallback(text, fs);
            };

            let mut out: Vec<VisualGraphemeCluster> = Vec::with_capacity(run.glyphs.len());
            let push_or_merge = |out: &mut Vec<VisualGraphemeCluster>, byte_start: usize, byte_end: usize, x0: f32, x1: f32, is_rtl: bool| {
                if let Some(existing) = out.iter_mut().find(|c| c.byte_start == byte_start && c.byte_end == byte_end) {
                    if x1 > x0 {
                        if existing.x_right <= existing.x_left {
                            existing.x_left = x0;
                            existing.x_right = x1;
                        } else {
                            existing.x_left = existing.x_left.min(x0);
                            existing.x_right = existing.x_right.max(x1);
                        }
                    }
                } else {
                    out.push(VisualGraphemeCluster { byte_start, byte_end, x_left: x0, x_right: x1, is_rtl });
                }
            };
            for glyph in run.glyphs {
                let g_start = glyph.start.min(text.len());
                let g_end = glyph.end.min(text.len()).max(g_start);
                let gr_start = clamp_grapheme_boundary(text, g_start);
                let mut gr_end = clamp_grapheme_boundary(text, g_end);
                if gr_end < g_end || (gr_end == gr_start && gr_start < text.len()) {
                    gr_end = next_grapheme_boundary(text, gr_end);
                }

                let is_rtl = glyph.level.is_rtl();
                let gx0 = glyph.x;
                let gx1 = glyph.x + glyph.w.max(0.0);
                let slice = &text[gr_start..gr_end];
                let sub_count = slice.graphemes(true).count();

                if sub_count <= 1 {
                    push_or_merge(&mut out, gr_start, gr_end, gx0, gx1, is_rtl);
                } else {
                    let step = (gx1 - gx0) / (sub_count as f32);
                    for (slot, (off, g)) in slice.grapheme_indices(true).enumerate() {
                        let c_start = gr_start + off;
                        let c_end = c_start + g.len();
                        let (cx0, cx1) = if is_rtl {
                            let right = gx1 - (slot as f32) * step;
                            (right - step, right)
                        } else {
                            let left = gx0 + (slot as f32) * step;
                            (left, left + step)
                        };
                        push_or_merge(&mut out, c_start, c_end, cx0, cx1, is_rtl);
                    }
                }
            }

            (run.rtl, run.line_w, out)
        };

        let mut clusters = raw_clusters;
        // Sort left-to-right by visual X coordinate (stable preserves HarfBuzz visual tie order).
        clusters.sort_by(|a, b| a.x_left.total_cmp(&b.x_left));

        // Preserve visible advance for trailing ASCII spaces if a font/shaper drops them,
        // without touching the shared `measure_cache` on sensitive/single-line shaping paths.
        if clusters
            .iter()
            .any(|c| &text[c.byte_start..c.byte_end] == " " && (c.x_right - c.x_left) <= 0.01)
        {
            let space_w = (self.measure_text_uncached("a a", fs, weight, None).0
                - self.measure_text_uncached("aa", fs, weight, None).0)
                .max(fs * 0.28);
            for c in &mut clusters {
                if &text[c.byte_start..c.byte_end] == " " && (c.x_right - c.x_left) <= 0.01 {
                    c.x_right = c.x_left + space_w;
                }
            }
        }
        for c in &clusters {
            line_width = line_width.max(c.x_right);
        }

        ShapedLineLayout {
            rtl,
            line_width,
            clusters,
        }
    }
}

fn shape_single_line_bitmap_fallback(text: &str, font_size: f32) -> ShapedLineLayout {
    let mut clusters = Vec::new();
    let mut x = 0.0f32;
    let space_w = (font_size * 0.35).max(3.0);
    for (idx, g) in text.grapheme_indices(true) {
        let w = if g == " " {
            space_w
        } else {
            BitmapFontTextMeasurer
                .measure_text(g, font_size, None)
                .0
                .max(space_w)
        };
        clusters.push(VisualGraphemeCluster {
            byte_start: idx,
            byte_end: idx + g.len(),
            x_left: x,
            x_right: x + w,
            is_rtl: false,
        });
        x += w;
    }
    ShapedLineLayout {
        rtl: false,
        line_width: x,
        clusters,
    }
}
