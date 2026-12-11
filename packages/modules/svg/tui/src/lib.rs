//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-svg` (`nv.svg`).
//!
//! Replays validated [`SvgPictureView`] op streams through `tiny-skia` into a bounded `SlabLru`
//! RGBA8 cache ([`SvgTuiCache`]) and presents pixels via [`TuiPainter::paint_raster_keyed`]
//! (Kitty `U=1` Unicode placeholders, iTerm2, Sixel, or pure-Unicode half-block/sextant/braille).
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_svg_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod effects;
mod paint;
mod record;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    rgba_to_color, CellMetrics, PixelBuffer, RasterProtocol, TuiBackend, TuiPainter,
    TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::{
    replaced_intrinsic_size, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine,
};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_svg::{Svg, SvgPicture, SvgPictureView};
use nativeview_tables::tables::{Layout, Typography, Visual};

use self::record::{render_svg_picture_rgba, MAX_TUI_SVG_EDGE};

/// Default maximum cached SVG surfaces in [`SvgTuiCache`].
pub const DEFAULT_SVG_TUI_CACHE_ENTRIES: usize = 256;
/// Default maximum byte budget for [`SvgTuiCache`] (4 MiB).
pub const DEFAULT_SVG_TUI_CACHE_BYTES: usize = 4 * 1024 * 1024;

/// Cache key of one rendered [`SvgPicture`] surface at a specific pixel size, tint, and direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SvgTuiCacheKey {
    /// Content hash stored in the [`SvgPicture`] header.
    pub content_hash: u64,
    /// Resolved `currentColor` tint (`None` for tint-invariant pictures).
    pub tint: Option<[u8; 4]>,
    /// Whether the picture was horizontally mirrored for RTL layout.
    pub mirror_rtl: bool,
    /// Target width in pixels.
    pub width: u32,
    /// Target height in pixels.
    pub height: u32,
}

impl SvgTuiCacheKey {
    #[inline]
    fn new(
        content_hash: u64,
        tint: Option<ColorRgba>,
        mirror_rtl: bool,
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            content_hash,
            tint: tint.map(|c| [c.r, c.g, c.b, c.a]),
            mirror_rtl,
            width,
            height,
        }
    }
}

struct CachedSvgSurface {
    rgba: Arc<[u8]>,
    words: Arc<[u32]>,
    has_current_color: bool,
}

struct SvgTuiCacheInner {
    lru: SlabLru<SvgTuiCacheKey, CachedSvgSurface, FastBuildHasher>,
    hits: u64,
    misses: u64,
}

/// Thread-safe byte-budgeted `SlabLru` cache of rendered RGBA8 [`SvgPicture`] surfaces for TUI
/// presentation.
pub struct SvgTuiCache {
    inner: Mutex<SvgTuiCacheInner>,
}

impl SvgTuiCache {
    /// Creates an [`SvgTuiCache`] bounded by `max_entries` and `max_bytes`.
    #[must_use]
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        let cap = max_entries.max(1);
        let bytes = max_bytes.max(4096);
        Self {
            inner: Mutex::new(SvgTuiCacheInner {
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

    /// Returns the process-wide shared [`SvgTuiCache`].
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<SvgTuiCache>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| {
            Arc::new(Self::new(
                DEFAULT_SVG_TUI_CACHE_ENTRIES,
                DEFAULT_SVG_TUI_CACHE_BYTES,
            ))
        }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SvgTuiCacheInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Number of currently cached surfaces.
    pub fn len(&self) -> usize {
        self.lock().lru.len()
    }

    /// Returns `true` when the cache holds no entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Total cached byte footprint.
    pub fn total_bytes(&self) -> usize {
        self.lock().lru.live_bytes()
    }

    /// Returns cumulative `(hits, misses)` counters.
    pub fn stats(&self) -> (u64, u64) {
        let g = self.lock();
        (g.hits, g.misses)
    }

    /// Drops all cached surfaces.
    pub fn clear(&self) {
        self.lock().lru.clear();
    }

    /// Looks up or renders `picture` at `(px_w, px_h)` and passes the straight-alpha RGBA8 slice
    /// to `f` with zero heap allocations on a warm cache hit and without holding the cache mutex
    /// across `f`.
    fn with_surface<R>(
        &self,
        picture: SvgPictureView<'_>,
        px_w: u32,
        px_h: u32,
        tint: Option<ColorRgba>,
        mirror_rtl: bool,
        f: impl FnOnce(&[u8], u32, u32) -> R,
    ) -> Option<R> {
        let px_w = px_w.clamp(1, MAX_TUI_SVG_EDGE);
        let px_h = px_h.clamp(1, MAX_TUI_SVG_EDGE);
        let hash = picture.content_hash();
        let words = picture.words();
        let tinted_key = SvgTuiCacheKey::new(hash, tint, mirror_rtl, px_w, px_h);
        let untinted_key = SvgTuiCacheKey::new(hash, None, mirror_rtl, px_w, px_h);

        let hit_rgba = {
            let mut g = self.lock();
            if let Some(entry) = g.lru.get_mut(&tinted_key)
                && entry.words.as_ref() == words
            {
                let rgba = Arc::clone(&entry.rgba);
                g.hits += 1;
                Some(rgba)
            } else if tint.is_some()
                && let Some(entry) = g.lru.get_mut(&untinted_key)
                && !entry.has_current_color
                && entry.words.as_ref() == words
            {
                let rgba = Arc::clone(&entry.rgba);
                g.hits += 1;
                Some(rgba)
            } else {
                g.misses += 1;
                None
            }
        };
        if let Some(rgba) = hit_rgba {
            return Some(f(&rgba, px_w, px_h));
        }

        let rendered = render_svg_picture_rgba(picture, px_w, px_h, tint, mirror_rtl)?;
        let rgba_arc: Arc<[u8]> = Arc::from(rendered.rgba);
        let out = f(&rgba_arc, px_w, px_h);

        let store_key = if rendered.has_current_color {
            tinted_key
        } else {
            untinted_key
        };
        let byte_cost = rgba_arc.len() + words.len() * 4;
        let entry = CachedSvgSurface {
            rgba: rgba_arc,
            words: Arc::from(words),
            has_current_color: rendered.has_current_color,
        };
        self.lock().lru.insert(store_key, entry, byte_cost);
        Some(out)
    }
}

/// Cell-multiple [`LeafMeasureHook`] for `nv.svg` nodes on terminal grids.
///
/// Computes CSS replaced-element dimensions from `SvgPicture::view_box()` and snaps up to positive
/// terminal cell multiples matching [`CellMetrics`].
#[derive(Debug, Clone, Copy)]
pub struct SvgTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for SvgTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl SvgTuiMeasureHook {
    /// Creates an SVG measure hook aligned to `metrics`.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for SvgTuiMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<Svg>(ctx.node)?;
        let pic = ctx.store.resource::<SvgPicture>(row.picture())?;
        let (_, _, vw, vh) = pic.view_box();
        let raw = replaced_intrinsic_size(vw, vh, ctx.known_dimensions, ctx.aspect_ratio)?;
        let metrics = self.metrics.resolve_from_measurer(ctx.text_measurer);
        let cw = metrics.cell_width.max(1.0);
        let ch = metrics.cell_height.max(1.0);
        let cols = (raw.width / cw).ceil().max(1.0);
        let rows = (raw.height / ch).ceil().max(1.0);
        Some(Size {
            width: cols * cw,
            height: rows * ch,
        })
    }
}

/// [`TuiTableSystem`] painting [`Svg`] (`nv.svg`) nodes through `tiny-skia` and `PixelPresenter`.
#[derive(Clone)]
pub struct SvgTuiSystem {
    cache: Arc<SvgTuiCache>,
}

impl Default for SvgTuiSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl SvgTuiSystem {
    /// Creates an [`SvgTuiSystem`] backed by [`SvgTuiCache::shared()`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_cache(SvgTuiCache::shared())
    }

    /// Creates an [`SvgTuiSystem`] backed by an explicit [`SvgTuiCache`].
    #[must_use]
    pub fn with_cache(cache: Arc<SvgTuiCache>) -> Self {
        Self { cache }
    }

    /// Returns the attached [`SvgTuiCache`].
    #[inline]
    pub fn cache(&self) -> &SvgTuiCache {
        &self.cache
    }
}

impl CompositorTableSystem for SvgTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Svg::slot()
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

impl TuiTableSystem for SvgTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Svg>(node) else {
            return false;
        };
        if painter.width() == 0 || painter.height() == 0 {
            return false;
        }
        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }
        let Some(pic) = store.resource::<SvgPicture>(row.picture()) else {
            return false;
        };

        let tint = row.tint().map(rgba_to_color).or_else(|| {
            let inherited = painter.inherited_text_color();
            (inherited.a > 0).then_some(inherited)
        });

        let mirror_rtl = row.mirror_directional() && painter.is_rtl(store, node);
        let rec = painter.recommended_raster_size(inner.width, inner.height);
        let is_unicode = matches!(painter.raster_protocol(), RasterProtocol::Unicode(_));
        let (px_w, px_h) = painter.metrics().raster_pixel_size(
            inner.width,
            inner.height,
            rec,
            is_unicode,
            MAX_TUI_SVG_EDGE,
        );
        if px_w == 0 || px_h == 0 {
            return false;
        }
        let stable_key = node_stable_key(node);

        self.cache
            .with_surface(pic, px_w, px_h, tint, mirror_rtl, |rgba, w, h| {
                let buf = PixelBuffer::new(rgba, w, h);
                painter.paint_raster_keyed(inner, stable_key, &buf)
            })
            .unwrap_or(false)
    }
}

#[inline]
fn node_stable_key(node: NodeId) -> u64 {
    0x5356_4700_0000_0000u64 ^ u64::from(node.raw()).max(1)
}

/// Registers [`SvgTuiSystem`] (using [`SvgTuiCache::shared()`]) and [`SvgTuiMeasureHook`] on
/// `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    register_on_with_cache(backend, SvgTuiCache::shared());
}

/// Registers [`SvgTuiSystem`] backed by `cache` and [`SvgTuiMeasureHook`] on `backend`.
pub fn register_on_with_cache<L: StoreLayoutEngine>(
    backend: &mut TuiBackend<L>,
    cache: Arc<SvgTuiCache>,
) {
    let metrics = backend.metrics();
    backend.register_table_system(SvgTuiSystem::with_cache(cache));
    backend.register_measure_hook(Svg::slot(), Arc::new(SvgTuiMeasureHook::new(metrics)));
}

/// Registers [`SvgTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(SvgTuiSystem::new());
}
