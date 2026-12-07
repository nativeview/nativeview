//! Native system font discovery, HarfBuzz/Unicode shaping and measurement powered by
//! `cosmic-text` (with graceful fallback to the embedded 5x7 bitmap font metrics when zero system
//! fonts are installed). Glyphs are drawn by Skia from the shaped runs. Supports `font-weight`
//! (`100..=900` / named weights) and `text-align` (`left | center | right`).

pub(crate) mod cache;
pub mod edit_host;
pub mod font_source;
pub mod paragraph;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use cosmic_text::{Attrs, Family, FontSystem, Weight};
use nativeview_layout::{CaretRect, TextHitPosition, TextMeasurer, TextMetrics, TextStyle};

pub use font_source::CosmicFontSource;
use nativeview_resources::{
    MemoryPressureHub, MemoryPressureLevel, MemoryTrimOutcome, MemoryTrimParticipant,
};

use crate::font::BitmapFontTextMeasurer;
use nativeview_store::lru::{IdentityU64BuildHasher, SlabLru};
use crate::text_cache::{line_height_for, sanitize_font_size, sanitize_font_weight, MeasureCacheEntry};

pub use crate::text_cache::{
    parse_font_weight, SkiaShapedGlyph, SkiaShapedRuns, TextAlign, DEFAULT_FONT_SIZE,
    DEFAULT_FONT_WEIGHT, LINE_HEIGHT_MULTIPLIER,
};

const MAX_MEASURE_CACHE_ENTRIES: usize = 4096;
const MAX_MEASURE_CACHE_BYTES: usize = 2 * 1024 * 1024;
const MAX_PARA_HIT_CACHE_ENTRIES: usize = 512;
const MAX_PARA_HIT_CACHE_BYTES: usize = 4 * 1024 * 1024;

/// Thread-safe text shaping and measurement engine backed by `cosmic-text` (HarfBuzz +
/// `fontdb`), with automatic fallback to the embedded 5x7 bitmap font when no system fonts are
/// available.
pub struct CosmicTextEngine {
    font_system: Mutex<FontSystem>,
    pub(crate) measure_cache: Mutex<SlabLru<u64, MeasureCacheEntry, IdentityU64BuildHasher>>,
    pub(crate) para_hit_cache:
        Mutex<SlabLru<u64, crate::text_paragraph::CachedParagraphHitLayout, IdentityU64BuildHasher>>,
    pub(crate) has_system_fonts: AtomicBool,
    pub(crate) loaded_font_count: AtomicUsize,
    pub(crate) font_epoch: AtomicU64,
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

impl CosmicTextEngine {
    /// Returns a process-wide shared `CosmicTextEngine` with warm font discovery,
    /// layout measurement and paragraph hit-test caches, auto-registered on
    /// [`MemoryPressureHub::global`].
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<CosmicTextEngine>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| {
            let engine = Arc::new(Self::new());
            engine.hub_registered.store(true, Ordering::Release);
            MemoryPressureHub::global().register_weak(
                Arc::downgrade(&engine) as std::sync::Weak<dyn MemoryTrimParticipant>,
            );
            engine
        }))
    }

    /// Returns `true` if this text engine is auto-registered on [`MemoryPressureHub::global`].
    #[inline]
    pub fn is_hub_registered(&self) -> bool {
        self.hub_registered.load(Ordering::Acquire)
    }

    /// Creates a new `CosmicTextEngine` loading all system fonts discovered by `fontdb`.
    pub fn new() -> Self {
        Self::from_font_system(FontSystem::new())
    }

    /// Creates a `CosmicTextEngine` from an explicit `cosmic_text::FontSystem`.
    pub fn from_font_system(font_system: FontSystem) -> Self {
        let loaded_font_count = font_system.db().len();
        let has_system_fonts = loaded_font_count > 0;
        let engine = Self {
            font_system: Mutex::new(font_system),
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
        let empty_db = cosmic_text::fontdb::Database::new();
        let fs = FontSystem::new_with_locale_and_db("en-US".to_string(), empty_db);
        Self::from_font_system(fs)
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
        let mut bytes_freed = 0usize;
        let mut entries_evicted = 0usize;

        {
            let mut guard = self
                .measure_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let bytes_before = guard.live_bytes();
            let entries_before = guard.len();
            let target = level.trim_target_bytes(MAX_MEASURE_CACHE_BYTES);
            if target == 0 {
                guard.clear();
            } else {
                guard.trim_to_bytes(target);
            }
            bytes_freed = bytes_freed.saturating_add(bytes_before.saturating_sub(guard.live_bytes()));
            entries_evicted =
                entries_evicted.saturating_add(entries_before.saturating_sub(guard.len()));
        }

        {
            let mut guard = self
                .para_hit_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let bytes_before = guard.live_bytes();
            let entries_before = guard.len();
            let target = level.trim_target_bytes(MAX_PARA_HIT_CACHE_BYTES);
            if target == 0 {
                guard.clear();
            } else {
                guard.trim_to_bytes(target);
            }
            bytes_freed = bytes_freed.saturating_add(bytes_before.saturating_sub(guard.live_bytes()));
            entries_evicted =
                entries_evicted.saturating_add(entries_before.saturating_sub(guard.len()));
        }

        MemoryTrimOutcome {
            bytes_freed,
            entries_evicted,
        }
    }

    pub(crate) fn attrs_for_weight(weight: u16) -> Attrs<'static> { Self::attrs_for(weight, false) }

    pub(crate) fn attrs_for(weight: u16, monospace: bool) -> Attrs<'static> {
        Attrs::new()
            .family(if monospace { Family::Monospace } else { Family::SansSerif })
            .weight(Weight(sanitize_font_weight(weight)))
    }

    pub(crate) fn lock_font_system(&self) -> std::sync::MutexGuard<'_, FontSystem> {
        self.font_system.lock().unwrap_or_else(|e| e.into_inner())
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
            let mut buffer = Buffer::new_empty(Metrics::new(fs, lh));
            buffer.set_wrap(Wrap::None);
            buffer.set_size(None, None);
            buffer.set_text(text, &attrs, Shaping::Advanced, None);
            buffer.shape_until_scroll(&mut font_system, false);

            let Some(run) = buffer.layout_runs().next() else {
                return shape_single_line_bitmap_fallback(text, fs);
            };

            let mut out: Vec<VisualGraphemeCluster> = Vec::with_capacity(run.glyphs.len());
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
                let sub_graphemes: Vec<(usize, &str)> = slice.grapheme_indices(true).collect();

                if sub_graphemes.len() <= 1 {
                    // Merge multiple glyphs belonging to the same UAX #29 grapheme cluster
                    // (e.g. decomposed `e` + U+0301 or multi-glyph ZWJ emoji sequences).
                    if let Some(existing) = out
                        .iter_mut()
                        .find(|c| c.byte_start == gr_start && c.byte_end == gr_end)
                    {
                        existing.x_left = existing.x_left.min(gx0);
                        existing.x_right = existing.x_right.max(gx1);
                    } else {
                        out.push(VisualGraphemeCluster {
                            byte_start: gr_start,
                            byte_end: gr_end,
                            x_left: gx0,
                            x_right: gx1,
                            is_rtl,
                        });
                    }
                } else {
                    // Subdivide multi-grapheme ligatures (e.g. Latin `fi` or Arabic `لا`)
                    // proportionally in the glyph's visual direction.
                    let count = sub_graphemes.len() as f32;
                    let step = (gx1 - gx0) / count;
                    for (slot, (off, g)) in sub_graphemes.iter().enumerate() {
                        let c_start = gr_start + *off;
                        let c_end = c_start + g.len();
                        let (cx0, cx1) = if is_rtl {
                            let right = gx1 - (slot as f32) * step;
                            (right - step, right)
                        } else {
                            let left = gx0 + (slot as f32) * step;
                            (left, left + step)
                        };
                        out.push(VisualGraphemeCluster {
                            byte_start: c_start,
                            byte_end: c_end,
                            x_left: cx0,
                            x_right: cx1,
                            is_rtl,
                        });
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
