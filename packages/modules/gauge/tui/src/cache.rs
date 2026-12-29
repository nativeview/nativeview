//! Bounded `SlabLru` raster cache and cell-multiple layout measure hook for `nativeview-gauge-tui`.

use std::sync::{Arc, OnceLock};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::table_system::TuiRasterCache;
use nativeview_backend_tui::CellMetrics;
use nativeview_gauge::{Gauge, GaugeStyle};
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size};

use super::render::rasterize_gauge;

/// Default maximum cached gauge surfaces in [`GaugeTuiCache`].
pub const DEFAULT_GAUGE_TUI_CACHE_ENTRIES: usize = 128;
/// Default maximum byte budget for [`GaugeTuiCache`] (2 MiB).
pub const DEFAULT_GAUGE_TUI_CACHE_BYTES: usize = 2 * 1024 * 1024;

/// Cache key identifying one rendered RGBA8 gauge surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GaugeTuiCacheKey {
    /// Gauge visual style (`Circular`, `CircularCapacity`, `Linear`, `LinearCapacity`).
    pub style: GaugeStyle,
    /// Quantized normalized fraction in `0..=1000` (0.1% resolution).
    pub permille: u16,
    /// Resolved accent foreground RGBA.
    pub fg: [u8; 4],
    /// Resolved translucent track RGBA.
    pub track: [u8; 4],
    /// Pixel width of the raster buffer.
    pub px_w: u32,
    /// Pixel height of the raster buffer.
    pub px_h: u32,
    /// Whether horizontal linear fill flows right-to-left (`false` for circular styles).
    pub is_rtl: bool,
}

/// Thread-safe byte-budgeted `SlabLru` cache of rendered RGBA8 gauge buffers.
pub struct GaugeTuiCache {
    cache: TuiRasterCache<GaugeTuiCacheKey, Arc<[u8]>>,
}

impl GaugeTuiCache {
    /// Creates a [`GaugeTuiCache`] bounded by `max_entries` and `max_bytes`.
    #[must_use]
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self { cache: TuiRasterCache::new(max_entries, max_bytes) }
    }

    /// Returns the process-wide shared [`GaugeTuiCache`].
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<GaugeTuiCache>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| {
            Arc::new(Self::new(
                DEFAULT_GAUGE_TUI_CACHE_ENTRIES,
                DEFAULT_GAUGE_TUI_CACHE_BYTES,
            ))
        }))
    }

    /// Cumulative `(hits, misses)` cache counters.
    pub fn stats(&self) -> (u64, u64) {
        self.cache.stats()
    }

    /// Number of cached gauge surfaces.
    pub fn len(&self) -> usize {
        self.cache.len()
    }

    /// Returns `true` when the cache holds no entries.
    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    /// Clears all cached gauge surfaces.
    pub fn clear(&self) {
        self.cache.clear();
    }

    pub(super) fn with_pixels<R>(
        &self,
        key: GaugeTuiCacheKey,
        fg: ColorRgba,
        track: ColorRgba,
        f: impl FnOnce(&[u8]) -> R,
    ) -> Option<R> {
        let hit = {
            let mut g = self.cache.lock();
            if let Some(buf) = g.lru.get_mut(&key) {
                let cloned = Arc::clone(buf);
                g.hits += 1;
                Some(cloned)
            } else {
                g.misses += 1;
                None
            }
        };
        if let Some(rgba) = hit {
            return Some(f(&rgba));
        }
        let rgba = rasterize_gauge(
            key.style,
            f32::from(key.permille) / 1000.0,
            fg,
            track,
            key.px_w,
            key.px_h,
            key.is_rtl,
        )?;
        let arc: Arc<[u8]> = Arc::from(rgba);
        let out = f(&arc);
        let cost = arc.len() + 32;
        self.cache.insert(key, arc, cost);
        Some(out)
    }
}

/// Dynamic cell-multiple [`LeafMeasureHook`] for `nv.gauge` nodes on terminal grids.
#[derive(Debug, Clone, Copy)]
pub struct GaugeTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for GaugeTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl GaugeTuiMeasureHook {
    /// Creates a gauge measure hook with `metrics` as fallback when `ctx.text_measurer` is absent.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for GaugeTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<Gauge>(ctx.node)?;
        let metrics = self.metrics.resolve_from_measurer(ctx.text_measurer);
        let cw = metrics.cell_width.max(1.0);
        let ch = metrics.cell_height.max(1.0);

        let has_text = !row.label().is_empty() || !row.value_text().is_empty();
        let (def_cols, def_rows) = if row.style().is_circular() {
            (8.0f32, if row.label().is_empty() { 4.0f32 } else { 5.0f32 })
        } else {
            (20.0f32, if has_text { 2.0f32 } else { 1.0f32 })
        };

        let cols = ctx
            .known_dimensions
            .width
            .filter(|w| w.is_finite() && *w > 0.0)
            .map_or(def_cols, |w| (w / cw).round().max(1.0));
        let rows = ctx
            .known_dimensions
            .height
            .filter(|h| h.is_finite() && *h > 0.0)
            .map_or(def_rows, |h| (h / ch).round().max(1.0));

        Some(Size { width: cols * cw, height: rows * ch })
    }
}
