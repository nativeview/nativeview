//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-charts` (`nv.chart`).
//!
//! Rasterizes Bar, StackedBar, Line, Area, Sparkline, Treemap, and Heatmap charts through
//! `tiny-skia` into [`TuiPainter::paint_raster_keyed`], overlays terminal text labels for
//! titles, legends, axes, and selections, and caches rendered surfaces in a bounded `SlabLru`
//! ([`ChartsTuiCache`]) so steady-state repaints perform zero heap allocations.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_charts_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod cartesian;
mod regions;
mod render;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, OnceLock};

use nativeview_backend_tui::{
    rgba_to_color, CellAttrs, CellMetrics, CellRect, PixelBuffer, RasterProtocol, TuiBackend,
    TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_charts::{
    chart_selection_of, Chart, ChartKind, ChartPalette, ChartSelection, ChartSpec,
};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Typography, Visual};

use self::render::{render_chart_surface, CachedChartSurface, ChartRenderParams, MAX_CHART_EDGE};

/// Default maximum cached chart surfaces in [`ChartsTuiCache`].
pub const DEFAULT_CHARTS_TUI_CACHE_ENTRIES: usize = 64;
/// Default maximum byte budget for [`ChartsTuiCache`] (8 MiB).
pub const DEFAULT_CHARTS_TUI_CACHE_BYTES: usize = 8 * 1024 * 1024;

/// Cache key identifying one rendered chart surface and its cell-text label overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChartsTuiCacheKey {
    /// Deterministic `XXH64` hash of the flat `ChartSpec` word stream.
    pub spec_hash: u64,
    /// Hash of the optional chart title string.
    pub title_hash: u64,
    /// Resolved 14-slot chart palette.
    pub palette: ChartPalette,
    /// Optional active selection `(group_idx, item_idx)`.
    pub selected: Option<ChartSelection>,
    /// Node width in terminal columns.
    pub cols: u16,
    /// Node height in terminal rows.
    pub rows: u16,
    /// Recommended pixel width for the full node rect under the active protocol.
    pub rec_px_w: u32,
    /// Recommended pixel height for the full node rect under the active protocol.
    pub rec_px_h: u32,
    /// Whether tile/cell text overlays can safely paint inside the raster area.
    pub allow_inner_text: bool,
    /// Whether DEC mode 2027 grapheme width rules are active for label measurement.
    pub mode_2027: bool,
}

struct ChartsTuiCacheInner {
    lru: SlabLru<ChartsTuiCacheKey, Arc<CachedChartSurface>, FastBuildHasher>,
    hits: u64,
    misses: u64,
}

/// Thread-safe byte-budgeted `SlabLru` cache of rendered RGBA8 chart surfaces and text overlays.
pub struct ChartsTuiCache {
    inner: Mutex<ChartsTuiCacheInner>,
}

impl ChartsTuiCache {
    /// Creates a [`ChartsTuiCache`] bounded by `max_entries` and `max_bytes`.
    #[must_use]
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        let cap = max_entries.max(1);
        let bytes = max_bytes.max(8192);
        Self {
            inner: Mutex::new(ChartsTuiCacheInner {
                lru: SlabLru::with_initial_capacity_and_hasher(
                    cap,
                    bytes,
                    cap.min(16),
                    FastBuildHasher,
                ),
                hits: 0,
                misses: 0,
            }),
        }
    }

    /// Returns the process-wide shared [`ChartsTuiCache`].
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<ChartsTuiCache>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| {
            Arc::new(Self::new(
                DEFAULT_CHARTS_TUI_CACHE_ENTRIES,
                DEFAULT_CHARTS_TUI_CACHE_BYTES,
            ))
        }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ChartsTuiCacheInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Number of cached chart renders.
    pub fn len(&self) -> usize {
        self.lock().lru.len()
    }

    /// Returns `true` when the cache is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Cumulative `(hits, misses)` counters.
    pub fn stats(&self) -> (u64, u64) {
        let g = self.lock();
        (g.hits, g.misses)
    }

    /// Drops all cached chart surfaces.
    pub fn clear(&self) {
        self.lock().lru.clear();
    }

    fn with_surface<R>(
        &self,
        key: ChartsTuiCacheKey,
        build: impl FnOnce() -> Option<CachedChartSurface>,
        paint: impl FnOnce(&CachedChartSurface) -> R,
    ) -> Option<R> {
        let hit = {
            let mut g = self.lock();
            if let Some(entry) = g.lru.get_mut(&key) {
                let cloned = Arc::clone(entry);
                g.hits += 1;
                Some(cloned)
            } else {
                g.misses += 1;
                None
            }
        };
        if let Some(surface) = hit {
            return Some(paint(&surface));
        }
        let surface = Arc::new(build()?);
        let out = paint(&surface);
        let cost = surface.byte_cost();
        self.lock().lru.insert(key, surface, cost);
        Some(out)
    }
}

/// Dynamic cell-multiple [`LeafMeasureHook`] for `nv.chart` nodes on terminal grids.
///
/// Always queries `ctx.text_measurer` via [`CellMetrics::resolve_from_measurer`] so layout
/// dimensions stay aligned when terminal cell metrics change at runtime.
#[derive(Debug, Clone, Copy)]
pub struct ChartsTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for ChartsTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl ChartsTuiMeasureHook {
    /// Creates a chart measure hook with `metrics` as fallback when `ctx.text_measurer` is absent.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for ChartsTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<Chart>(ctx.node)?;
        let metrics = self.metrics.resolve_from_measurer(ctx.text_measurer);
        let cw = metrics.cell_width.max(1.0);
        let ch = metrics.cell_height.max(1.0);

        let is_sparkline = ctx
            .store
            .resource::<ChartSpec>(row.spec())
            .is_some_and(|spec| spec.kind() == ChartKind::Sparkline);
        let (def_cols, def_rows) = if is_sparkline {
            (12.0f32, 2.0f32)
        } else {
            (40.0f32, 12.0f32)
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

        Some(Size {
            width: cols * cw,
            height: rows * ch,
        })
    }
}

/// [`TuiTableSystem`] painting [`Chart`] (`nv.chart`) nodes via `tiny-skia` and `PixelPresenter`.
#[derive(Clone)]
pub struct ChartsTuiSystem {
    cache: Arc<ChartsTuiCache>,
}

impl Default for ChartsTuiSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl ChartsTuiSystem {
    /// Creates a [`ChartsTuiSystem`] backed by [`ChartsTuiCache::shared()`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_cache(ChartsTuiCache::shared())
    }

    /// Creates a [`ChartsTuiSystem`] backed by an explicit [`ChartsTuiCache`].
    #[must_use]
    pub fn with_cache(cache: Arc<ChartsTuiCache>) -> Self {
        Self { cache }
    }

    /// Returns the attached [`ChartsTuiCache`].
    #[inline]
    pub fn cache(&self) -> &ChartsTuiCache {
        &self.cache
    }
}

impl CompositorTableSystem for ChartsTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Chart::slot()
    }

    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::BeforeBorders
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit() | Visual::slot().bit() | Typography::slot().bit())
    }
}

impl TuiTableSystem for ChartsTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Chart>(node) else {
            return false;
        };
        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }
        let (cols, rows) = (inner.width, inner.height);
        let Some(spec_view) = store.resource::<ChartSpec>(row.spec()) else {
            return false;
        };
        let palette = store.resource::<ChartPalette>(row.palette()).unwrap_or_else(|| {
            if painter.is_dark_color_scheme() {
                ChartPalette::DEFAULT_DARK
            } else {
                ChartPalette::DEFAULT_LIGHT
            }
        });
        let selected = chart_selection_of(row);
        let title = row.title();
        let title_hash = nativeview_abi::xxh64(title.as_bytes(), 0);
        let raw_rec = painter.recommended_raster_size(cols, rows);
        let is_unicode = matches!(painter.raster_protocol(), RasterProtocol::Unicode(_));
        let (rec_px_w, rec_px_h) = painter
            .metrics()
            .raster_pixel_size(cols, rows, raw_rec, is_unicode, MAX_CHART_EDGE);
        // Inner tile/cell text only overlays safely on Unicode sub-cell protocols; on Kitty `U=1`,
        // writing plain text cells inside the raster rect overwrites `U+10EEEE` placeholders and
        // punches holes out of the graphic.
        let allow_inner_text = is_unicode;
        let mode_2027 = painter.mode_2027();

        let key = ChartsTuiCacheKey {
            spec_hash: spec_view.content_hash(),
            title_hash,
            palette,
            selected,
            cols,
            rows,
            rec_px_w,
            rec_px_h,
            allow_inner_text,
            mode_2027,
        };

        let bg = rgba_to_color(palette.bg);
        let stable_key = 0x4348_5254_0000_0000u64 ^ u64::from(node.raw()).max(1);

        self.cache
            .with_surface(
                key,
                || {
                    let spec = spec_view.to_owned();
                    render_chart_surface(ChartRenderParams {
                        spec: &spec,
                        palette: &palette,
                        selected,
                        title,
                        cols,
                        rows,
                        rec_px_w,
                        rec_px_h,
                        allow_inner_text,
                        mode_2027,
                    })
                },
                |surface| {
                    painter.fill_rect(inner, bg);
                    if !surface.plot_rect.is_empty() && !surface.rgba.is_empty() {
                        let plot_dst = CellRect::new(
                            inner.x.saturating_add(surface.plot_rect.x),
                            inner.y.saturating_add(surface.plot_rect.y),
                            surface.plot_rect.width,
                            surface.plot_rect.height,
                        );
                        let pb = PixelBuffer::new(&surface.rgba, surface.px_w, surface.px_h);
                        painter.paint_raster_keyed(plot_dst, stable_key, &pb);
                    }
                    for stamp in &surface.labels {
                        let attrs = if stamp.bold {
                            CellAttrs::BOLD
                        } else {
                            CellAttrs::NONE
                        };
                        painter.draw_text(
                            inner.x.saturating_add(stamp.x),
                            inner.y.saturating_add(stamp.y),
                            &stamp.text,
                            stamp.color,
                            attrs,
                        );
                    }
                },
            )
            .is_some()
    }
}

/// Registers [`ChartsTuiSystem`] (using [`ChartsTuiCache::shared()`]) on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(ChartsTuiSystem::new());
}

/// Registers [`ChartsTuiSystem`] and [`ChartsTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    register_on_with_cache(backend, ChartsTuiCache::shared());
}

/// Registers [`ChartsTuiSystem`] backed by `cache` along with [`ChartsTuiMeasureHook`] on
/// `backend`.
pub fn register_on_with_cache<L: StoreLayoutEngine>(
    backend: &mut TuiBackend<L>,
    cache: Arc<ChartsTuiCache>,
) {
    let metrics = backend.metrics();
    backend.register_table_system(ChartsTuiSystem::with_cache(cache));
    backend.register_measure_hook(Chart::slot(), Arc::new(ChartsTuiMeasureHook::new(metrics)));
}
