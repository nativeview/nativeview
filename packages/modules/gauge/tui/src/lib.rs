//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-gauge` (`nv.gauge`).
//!
//! Rasterizes circular and linear gauges through `tiny-skia` into
//! [`TuiPainter::paint_raster_keyed`], overlays terminal text for `label` and `value_text`,
//! falls back cleanly in narrow terminal cells, and caches rendered surfaces in a bounded `SlabLru`
//! ([`GaugeTuiCache`]) for zero-allocation steady-state repaints.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_gauge_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod render;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    blend_over, ensure_min_contrast, rgba_to_color, apply_opacity, CellAttrs, CellMetrics, CellRect,
    PixelBuffer, RasterProtocol, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_gauge::{Gauge, GaugeStyle};
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Typography, Visual};

use self::render::{rasterize_gauge, MAX_GAUGE_EDGE};

/// Default maximum cached gauge surfaces in [`GaugeTuiCache`].
pub const DEFAULT_GAUGE_TUI_CACHE_ENTRIES: usize = 128;
/// Default maximum byte budget for [`GaugeTuiCache`] (2 MiB).
pub const DEFAULT_GAUGE_TUI_CACHE_BYTES: usize = 2 * 1024 * 1024;

const COMPACT_RINGS: [char; 5] = ['○', '◔', '◑', '◕', '●'];
const LINEAR_BLOCKS: [char; 9] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉', '█'];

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

struct GaugeTuiCacheInner {
    lru: SlabLru<GaugeTuiCacheKey, Arc<[u8]>, FastBuildHasher>,
    hits: u64,
    misses: u64,
}

/// Thread-safe byte-budgeted `SlabLru` cache of rendered RGBA8 gauge buffers.
pub struct GaugeTuiCache {
    inner: Mutex<GaugeTuiCacheInner>,
}

impl GaugeTuiCache {
    /// Creates a [`GaugeTuiCache`] bounded by `max_entries` and `max_bytes`.
    #[must_use]
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        let cap = max_entries.max(1);
        let bytes = max_bytes.max(4096);
        Self {
            inner: Mutex::new(GaugeTuiCacheInner {
                lru: SlabLru::with_initial_capacity_and_hasher(
                    cap,
                    bytes,
                    cap.min(32),
                    FastBuildHasher,
                ),
                hits: 0,
                misses: 0,
            }),
        }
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

    fn lock(&self) -> std::sync::MutexGuard<'_, GaugeTuiCacheInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Cumulative `(hits, misses)` cache counters.
    pub fn stats(&self) -> (u64, u64) {
        let g = self.lock();
        (g.hits, g.misses)
    }

    /// Number of cached gauge surfaces.
    pub fn len(&self) -> usize {
        self.lock().lru.len()
    }

    /// Returns `true` when the cache holds no entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Clears all cached gauge surfaces.
    pub fn clear(&self) {
        self.lock().lru.clear();
    }

    fn with_pixels<R>(
        &self,
        key: GaugeTuiCacheKey,
        fg: ColorRgba,
        track: ColorRgba,
        f: impl FnOnce(&[u8]) -> R,
    ) -> Option<R> {
        let hit = {
            let mut g = self.lock();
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
        self.lock().lru.insert(key, arc, cost);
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

        Some(Size {
            width: cols * cw,
            height: rows * ch,
        })
    }
}

/// [`TuiTableSystem`] painting [`Gauge`] (`nv.gauge`) nodes via `tiny-skia` and `PixelPresenter`.
#[derive(Clone)]
pub struct GaugeTuiSystem {
    cache: Arc<GaugeTuiCache>,
}

impl Default for GaugeTuiSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl GaugeTuiSystem {
    /// Creates a [`GaugeTuiSystem`] backed by [`GaugeTuiCache::shared()`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_cache(GaugeTuiCache::shared())
    }

    /// Creates a [`GaugeTuiSystem`] backed by an explicit [`GaugeTuiCache`].
    #[must_use]
    pub fn with_cache(cache: Arc<GaugeTuiCache>) -> Self {
        Self { cache }
    }

    /// Returns the attached [`GaugeTuiCache`].
    #[inline]
    pub fn cache(&self) -> &GaugeTuiCache {
        &self.cache
    }

    #[allow(clippy::too_many_arguments)]
    fn present_raster(
        &self,
        painter: &mut TuiPainter<'_>,
        rect: CellRect,
        stable_key: u64,
        style: GaugeStyle,
        frac: f32,
        fg: ColorRgba,
        track: ColorRgba,
        is_rtl: bool,
    ) -> bool {
        if rect.is_empty() {
            return false;
        }
        let rec = painter.recommended_raster_size(rect.width, rect.height);
        let is_unicode = matches!(painter.raster_protocol(), RasterProtocol::Unicode(_));
        let (px_w, px_h) = painter.metrics().raster_pixel_size(
            rect.width,
            rect.height,
            rec,
            is_unicode,
            MAX_GAUGE_EDGE,
        );
        if px_w == 0 || px_h == 0 {
            return false;
        }
        let permille = (frac.clamp(0.0, 1.0) * 1000.0).round() as u16;
        let key = GaugeTuiCacheKey {
            style,
            permille,
            fg: [fg.r, fg.g, fg.b, fg.a],
            track: [track.r, track.g, track.b, track.a],
            px_w,
            px_h,
            is_rtl: !style.is_circular() && is_rtl,
        };
        self.cache
            .with_pixels(key, fg, track, |rgba| {
                let pb = PixelBuffer::new(rgba, px_w, px_h);
                painter.paint_raster_keyed(rect, stable_key, &pb);
            })
            .is_some()
    }
}

impl CompositorTableSystem for GaugeTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Gauge::slot()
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

impl TuiTableSystem for GaugeTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Gauge>(node) else {
            return false;
        };
        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }
        let (ox_l, oy_l, w, h) = (inner.x, inner.y, inner.width, inner.height);
        let stable_key = 0x4741_5547_0000_0000u64 ^ u64::from(node.raw()).max(1);

        let frac = row.normalized_fraction();
        let bg = {
            let clip = painter.clip();
            let (ox, oy) = painter.origin();
            let gx = ox.saturating_add(i32::from(ox_l)).max(i32::from(clip.x));
            let gy = oy.saturating_add(i32::from(oy_l)).max(i32::from(clip.y));
            let sx = (gx - ox).clamp(i32::from(ox_l), i32::from(inner.right().saturating_sub(1)))
                as u16;
            let sy = (gy - oy).clamp(i32::from(oy_l), i32::from(inner.bottom().saturating_sub(1)))
                as u16;
            painter.bg_rgba_at(sx, sy)
        };
        let raw_fg = row
            .tint()
            .map(rgba_to_color)
            .unwrap_or_else(|| painter.inherited_text_color());
        let fg = ensure_min_contrast(raw_fg, bg, 3.0);
        let text_fg = ensure_min_contrast(painter.inherited_text_color(), bg, 4.5);
        let track = apply_opacity(fg, 0.28);
        let style = row.style();
        let label = row.label();
        let value_text = row.value_text();
        let is_rtl = painter.is_rtl(store, node);

        if style.is_circular() {
            if w < 4 || h < 3 {
                // Narrow fallback: compact circular glyph + value/label on middle row.
                let mid_y = oy_l.saturating_add(h / 2);
                let idx = ((frac * 4.0).round() as usize).min(4);
                if is_rtl {
                    let ring_x = inner.right().saturating_sub(1);
                    painter.put_char(ring_x, mid_y, COMPACT_RINGS[idx], fg, None, CellAttrs::BOLD);
                    let mut avail_end = ring_x.saturating_sub(1);
                    if !value_text.is_empty() && avail_end > ox_l {
                        let vc = painter
                            .measure_text_cols(value_text)
                            .min(usize::from(u16::MAX)) as u16;
                        let draw_x = avail_end.saturating_sub(vc).max(ox_l);
                        painter.with_clip(CellRect::new(ox_l, mid_y, avail_end - ox_l, 1), |p| {
                            p.draw_text(draw_x, mid_y, value_text, text_fg, CellAttrs::BOLD);
                        });
                        avail_end = draw_x.saturating_sub(1);
                    }
                    if !label.is_empty() && avail_end > ox_l {
                        let lc = painter
                            .measure_text_cols(label)
                            .min(usize::from(u16::MAX)) as u16;
                        let draw_x = avail_end.saturating_sub(lc).max(ox_l);
                        painter.with_clip(CellRect::new(ox_l, mid_y, avail_end - ox_l, 1), |p| {
                            p.draw_text(draw_x, mid_y, label, text_fg, CellAttrs::NONE);
                        });
                    }
                } else {
                    painter.put_char(ox_l, mid_y, COMPACT_RINGS[idx], fg, None, CellAttrs::BOLD);
                    let mut cx: u16 = ox_l.saturating_add(2);
                    let right = inner.right();
                    if !value_text.is_empty() && cx < right {
                        painter.draw_text(cx, mid_y, value_text, text_fg, CellAttrs::BOLD);
                        let vc = painter
                            .measure_text_cols(value_text)
                            .min(usize::from(u16::MAX)) as u16;
                        cx = cx.saturating_add(vc).saturating_add(1);
                    }
                    if !label.is_empty() && cx < right {
                        painter.draw_text(cx, mid_y, label, text_fg, CellAttrs::NONE);
                    }
                }
                return true;
            }

            let show_bottom_label = !label.is_empty() && h >= 4;
            let ring_h = if show_bottom_label { h - 1 } else { h };
            let metrics = painter.metrics();
            let cell_ratio = (metrics.cell_height / metrics.cell_width.max(1.0)).clamp(1.0, 4.0);
            let ideal_ring_w = ((f32::from(ring_h) * cell_ratio).round() as u16).clamp(1, w);
            let value_cols = painter
                .measure_text_cols(value_text)
                .min(usize::from(u16::MAX)) as u16;
            let side_value = !value_text.is_empty() && w > ideal_ring_w.saturating_add(value_cols);
            let ring_w = ideal_ring_w.min(w);
            let ring_x = if side_value {
                if is_rtl {
                    inner.right().saturating_sub(ring_w)
                } else {
                    ox_l
                }
            } else {
                ox_l.saturating_add(w.saturating_sub(ring_w) / 2)
            };
            let ring_rect = CellRect::new(ring_x, oy_l, ring_w, ring_h);
            self.present_raster(painter, ring_rect, stable_key, style, frac, fg, track, false);

            if !value_text.is_empty() {
                if side_value {
                    let vx = if is_rtl {
                        ring_rect.x.saturating_sub(value_cols.saturating_add(1)).max(ox_l)
                    } else {
                        ring_rect.right().saturating_add(1)
                    };
                    let vy = oy_l.saturating_add(ring_h / 2);
                    painter.draw_text(vx, vy, value_text, text_fg, CellAttrs::BOLD);
                } else {
                    let allow_center =
                        matches!(painter.raster_protocol(), RasterProtocol::Unicode(_));
                    if allow_center && ring_w >= value_cols.saturating_add(2) {
                        painter.draw_text_centered(ring_rect, value_text, text_fg, CellAttrs::BOLD);
                    }
                }
            }

            if show_bottom_label {
                let lbl_rect = CellRect::new(ox_l, oy_l.saturating_add(h - 1), w, 1);
                painter.draw_text_centered(lbl_rect, label, text_fg, CellAttrs::NONE);
            }
            return true;
        }

        // Linear / LinearCapacity
        let has_header = h >= 2 && (!label.is_empty() || !value_text.is_empty());
        if has_header {
            let val_cols = painter
                .measure_text_cols(value_text)
                .min(usize::from(u16::MAX)) as u16;
            let lbl_cols = painter.measure_text_cols(label).min(usize::from(u16::MAX)) as u16;
            if is_rtl {
                if !value_text.is_empty() {
                    painter.with_clip(CellRect::new(ox_l, oy_l, w, 1), |p| {
                        p.draw_text(ox_l, oy_l, value_text, text_fg, CellAttrs::BOLD);
                    });
                }
                if !label.is_empty() {
                    let max_lbl_w = if val_cols > 0 {
                        w.saturating_sub(val_cols.saturating_add(1))
                    } else {
                        w
                    };
                    if max_lbl_w > 0 {
                        let lbl_x = inner.right().saturating_sub(max_lbl_w);
                        let draw_x = inner.right().saturating_sub(lbl_cols.min(max_lbl_w));
                        painter.with_clip(CellRect::new(lbl_x, oy_l, max_lbl_w, 1), |p| {
                            p.draw_text(draw_x, oy_l, label, text_fg, CellAttrs::NONE);
                        });
                    }
                }
            } else {
                if !label.is_empty() {
                    let max_lbl_w = if val_cols > 0 {
                        w.saturating_sub(val_cols.saturating_add(1))
                    } else {
                        w
                    };
                    if max_lbl_w > 0 {
                        painter.with_clip(CellRect::new(ox_l, oy_l, max_lbl_w, 1), |p| {
                            p.draw_text(ox_l, oy_l, label, text_fg, CellAttrs::NONE);
                        });
                    }
                }
                if !value_text.is_empty() {
                    let vx = ox_l.saturating_add(w.saturating_sub(val_cols));
                    painter.draw_text(vx, oy_l, value_text, text_fg, CellAttrs::BOLD);
                }
            }
            let bar_y = oy_l.saturating_add(1).saturating_add((h - 2) / 2);
            let bar_h = (h - 1).min(2);
            let bar_rect = CellRect::new(ox_l, bar_y.min(oy_l.saturating_add(h - bar_h)), w, bar_h);
            return self.present_raster(
                painter,
                bar_rect,
                stable_key,
                style,
                frac,
                fg,
                track,
                is_rtl,
            );
        }

        // Single-row linear gauge
        if w < 4 {
            let track_bg = blend_over(track, bg);
            let narrow_fg = ensure_min_contrast(fg, track_bg, 3.0);
            let total_eighths = (frac * f32::from(w) * 8.0).round() as usize;
            for col in 0..w {
                let logical_col = if is_rtl { w - 1 - col } else { col };
                let rem = total_eighths.saturating_sub(usize::from(logical_col) * 8).min(8);
                painter.put_char(
                    ox_l.saturating_add(col),
                    oy_l,
                    LINEAR_BLOCKS[rem],
                    narrow_fg,
                    Some(track),
                    CellAttrs::NONE,
                );
            }
            return true;
        }

        let mut bar_x: u16 = ox_l;
        let mut bar_end: u16 = inner.right();
        if is_rtl {
            if !value_text.is_empty() {
                let vc = painter
                    .measure_text_cols(value_text)
                    .min(usize::from(u16::MAX)) as u16;
                if w >= vc.saturating_add(5) {
                    painter.draw_text(ox_l, oy_l, value_text, text_fg, CellAttrs::BOLD);
                    bar_x = ox_l.saturating_add(vc).saturating_add(1);
                }
            }
            if !label.is_empty() {
                let lc = painter.measure_text_cols(label).min(usize::from(u16::MAX)) as u16;
                if bar_end.saturating_sub(bar_x) >= lc.saturating_add(5) {
                    let lx = inner.right().saturating_sub(lc);
                    painter.draw_text(lx, oy_l, label, text_fg, CellAttrs::NONE);
                    bar_end = lx.saturating_sub(1);
                }
            }
        } else {
            if !value_text.is_empty() {
                let vc = painter
                    .measure_text_cols(value_text)
                    .min(usize::from(u16::MAX)) as u16;
                if w >= vc.saturating_add(5) {
                    let vx = inner.right().saturating_sub(vc);
                    painter.draw_text(vx, oy_l, value_text, text_fg, CellAttrs::BOLD);
                    bar_end = vx.saturating_sub(1);
                }
            }
            if !label.is_empty() {
                let lc = painter.measure_text_cols(label).min(usize::from(u16::MAX)) as u16;
                if bar_end.saturating_sub(ox_l) >= lc.saturating_add(5) {
                    painter.draw_text(ox_l, oy_l, label, text_fg, CellAttrs::NONE);
                    bar_x = ox_l.saturating_add(lc).saturating_add(1);
                }
            }
        }
        let bar_rect = CellRect::new(bar_x, oy_l, bar_end.saturating_sub(bar_x).max(1), 1);
        self.present_raster(
            painter,
            bar_rect,
            stable_key,
            style,
            frac,
            fg,
            track,
            is_rtl,
        )
    }
}

/// Registers [`GaugeTuiSystem`] (using [`GaugeTuiCache::shared()`]) on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(GaugeTuiSystem::new());
}

/// Registers [`GaugeTuiSystem`] and [`GaugeTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    register_on_with_cache(backend, GaugeTuiCache::shared());
}

/// Registers [`GaugeTuiSystem`] backed by `cache` along with [`GaugeTuiMeasureHook`] on `backend`.
pub fn register_on_with_cache<L: StoreLayoutEngine>(
    backend: &mut TuiBackend<L>,
    cache: Arc<GaugeTuiCache>,
) {
    let metrics = backend.metrics();
    backend.register_table_system(GaugeTuiSystem::with_cache(cache));
    backend.register_measure_hook(Gauge::slot(), Arc::new(GaugeTuiMeasureHook::new(metrics)));
}
