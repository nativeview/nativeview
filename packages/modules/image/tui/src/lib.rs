//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-image` (`nv.image`).
//!
//! Decodes [`Image`] sources through [`ImageCache`], respects [`ImageFit`], [`ImageSampling`],
//! and `SrcIn` tinting, presents pixels through [`TuiPainter::paint_raster_keyed`] (Kitty `U=1`,
//! iTerm2, Sixel, or pure-Unicode blocks), and renders accessible alt-text / loading / broken
//! placeholder frames when pixels are not yet available.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_image_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod resample;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    rgba_to_color, BorderGlyphs, CellAttrs, CellMetrics, CellRect, PixelBuffer, TuiBackend,
    TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_image::{
    format_encoded_bytes_key, read_image_src, Image, ImageCache, ImageFit, ImageLookup,
    ImageSrcView,
};
use nativeview_layout::{
    replaced_intrinsic_size, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Typography, Visual};

use self::resample::{compose_fitted_rgba, ImageResampleCache, ResampleKey, MAX_TUI_IMAGE_EDGE};

const FRAME_BG_DARK: ColorRgba = ColorRgba::rgb(30, 41, 59);
const FRAME_BG_LIGHT: ColorRgba = ColorRgba::rgb(241, 245, 249);
const FRAME_BORDER_DARK: ColorRgba = ColorRgba::rgb(100, 116, 139);
const FRAME_BORDER_LIGHT: ColorRgba = ColorRgba::rgb(100, 116, 139);
const FRAME_FG_DARK: ColorRgba = ColorRgba::rgb(226, 232, 240);
const FRAME_FG_LIGHT: ColorRgba = ColorRgba::rgb(30, 41, 59);
const BROKEN_BORDER_DARK: ColorRgba = ColorRgba::rgb(248, 113, 113);
const BROKEN_BORDER_LIGHT: ColorRgba = ColorRgba::rgb(220, 38, 38);

/// Cell-multiple [`LeafMeasureHook`] for `nv.image` nodes on terminal grids.
///
/// Computes CSS replaced-element dimensions from `Image::intrinsic_width` / `intrinsic_height`
/// (with aspect-ratio transfer when one axis is definite) and rounds up to positive terminal cell
/// multiples matching [`CellMetrics`].
#[derive(Debug, Clone, Copy)]
pub struct ImageTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for ImageTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl ImageTuiMeasureHook {
    /// Creates an image measure hook aligned to `metrics`.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for ImageTuiMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<Image>(ctx.node)?;
        let w = f32::from(row.intrinsic_width()?);
        let h = f32::from(row.intrinsic_height()?);
        let raw = replaced_intrinsic_size(w, h, ctx.known_dimensions, ctx.aspect_ratio)?;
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

/// [`TuiTableSystem`] painting [`Image`] (`nv.image`) nodes via `TuiPainter::paint_raster_keyed`.
///
/// Holds a bounded multi-entry resample cache so steady-state repaints across multiple warm images
/// perform zero heap allocations and zero re-resampling.
#[derive(Clone)]
pub struct ImageTuiSystem {
    cache: Arc<ImageCache>,
    resampled: Arc<Mutex<ImageResampleCache>>,
}

impl Default for ImageTuiSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageTuiSystem {
    /// Creates an [`ImageTuiSystem`] backed by [`ImageCache::shared()`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_cache(ImageCache::shared())
    }

    /// Creates an [`ImageTuiSystem`] backed by an explicit [`ImageCache`] (recommended for
    /// isolated tests or per-session caches).
    #[must_use]
    pub fn with_cache(cache: Arc<ImageCache>) -> Self {
        Self {
            cache,
            resampled: Arc::new(Mutex::new(ImageResampleCache::default())),
        }
    }

    /// Returns the attached [`ImageCache`].
    #[inline]
    pub fn cache(&self) -> &ImageCache {
        &self.cache
    }
}

impl CompositorTableSystem for ImageTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Image::slot()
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

impl TuiTableSystem for ImageTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Image>(node) else {
            return false;
        };
        if painter.width() == 0 || painter.height() == 0 {
            return false;
        }
        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }

        let alt = row.alt();
        let src_res = row.src();
        let Some(view) = read_image_src(store, src_res) else {
            paint_placeholder(painter, inner, alt, PlaceholderKind::Empty);
            return true;
        };

        let mut key_buf = [0u8; 48];
        let (src_key, inline_bytes): (&str, Option<&[u8]>) = match view {
            ImageSrcView::Url(url) => {
                if url.is_empty() {
                    paint_placeholder(painter, inner, alt, PlaceholderKind::Empty);
                    return true;
                }
                (url, None)
            }
            ImageSrcView::EncodedBytes(bytes) => {
                if bytes.is_empty() {
                    paint_placeholder(painter, inner, alt, PlaceholderKind::Broken);
                    return true;
                }
                (format_encoded_bytes_key(bytes, &mut key_buf), Some(bytes))
            }
        };

        let (raw_px_w, raw_px_h) = painter.recommended_raster_size(inner.width, inner.height);
        let px_w = raw_px_w.clamp(1, MAX_TUI_IMAGE_EDGE);
        let px_h = raw_px_h.clamp(1, MAX_TUI_IMAGE_EDGE);
        let metrics = painter.metrics();
        let logical_w = (f32::from(inner.width) * metrics.cell_width).max(1.0);
        let logical_h = (f32::from(inner.height) * metrics.cell_height).max(1.0);
        let fit = row.fit();
        let sampling = row.sampling();
        let tint = row.tint().map(rgba_to_color);

        let lookup = self.cache.lookup_or_enqueue_for_draw(
            src_key,
            logical_w.max(px_w as f32),
            logical_h.max(px_h as f32),
            fit,
            || inline_bytes,
        );

        let decoded = match lookup {
            ImageLookup::Hit { image, .. } => image,
            ImageLookup::Pending {
                placeholder: Some((_, image)),
            } => image,
            ImageLookup::Pending { placeholder: None } => {
                paint_placeholder(painter, inner, alt, PlaceholderKind::Loading);
                return true;
            }
            ImageLookup::Failed => {
                paint_placeholder(painter, inner, alt, PlaceholderKind::Broken);
                return true;
            }
        };

        let stable_key = node_stable_key(node);

        // Zero-copy fast path when untinted `Fill` already matches target dimensions.
        if fit == ImageFit::Fill
            && tint.is_none()
            && decoded.width() == px_w
            && decoded.height() == px_h
        {
            let buf = PixelBuffer::new(decoded.rgba(), decoded.width(), decoded.height());
            return painter.paint_raster_keyed(inner, stable_key, &buf);
        }

        let key = ResampleKey {
            decoded_id: decoded.id(),
            dst_w: px_w,
            dst_h: px_h,
            logical_w_bits: logical_w.to_bits(),
            logical_h_bits: logical_h.to_bits(),
            fit,
            sampling,
            tint: tint.map(|c| [c.r, c.g, c.b, c.a]),
        };

        let cached = {
            let mut guard = self.resampled.lock().unwrap_or_else(|e| e.into_inner());
            guard.get(&key)
        };
        if let Some(rgba) = cached {
            let buf = PixelBuffer::new(&rgba, px_w, px_h);
            return painter.paint_raster_keyed(inner, stable_key, &buf);
        }

        let mut composed = Vec::new();
        if compose_fitted_rgba(
            &decoded,
            px_w,
            px_h,
            logical_w,
            logical_h,
            fit,
            sampling,
            tint,
            &mut composed,
        )
        .is_none()
        {
            paint_placeholder(painter, inner, alt, PlaceholderKind::Broken);
            return true;
        }
        let arc: Arc<[u8]> = Arc::from(composed);
        {
            let mut guard = self.resampled.lock().unwrap_or_else(|e| e.into_inner());
            guard.insert(key, Arc::clone(&arc));
        }
        let buf = PixelBuffer::new(&arc, px_w, px_h);
        painter.paint_raster_keyed(inner, stable_key, &buf)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlaceholderKind {
    Empty,
    Loading,
    Broken,
}

fn paint_placeholder(
    painter: &mut TuiPainter<'_>,
    rect: CellRect,
    alt: &str,
    kind: PlaceholderKind,
) {
    let dark = painter.is_dark_color_scheme();
    let bg = if dark { FRAME_BG_DARK } else { FRAME_BG_LIGHT };
    let border = match kind {
        PlaceholderKind::Broken => {
            if dark {
                BROKEN_BORDER_DARK
            } else {
                BROKEN_BORDER_LIGHT
            }
        }
        PlaceholderKind::Empty | PlaceholderKind::Loading => {
            if dark {
                FRAME_BORDER_DARK
            } else {
                FRAME_BORDER_LIGHT
            }
        }
    };
    let fg = if dark { FRAME_FG_DARK } else { FRAME_FG_LIGHT };

    painter.fill_rect(rect, bg);
    let has_border = rect.width >= 3 && rect.height >= 3;
    if has_border {
        painter.stroke_border(rect, BorderGlyphs::ROUNDED, border, CellAttrs::NONE);
    }

    let label_rect = if has_border {
        CellRect::new(
            rect.x.saturating_add(1),
            rect.y.saturating_add(1),
            rect.width.saturating_sub(2),
            rect.height.saturating_sub(2),
        )
    } else {
        rect
    };

    let text = if !alt.is_empty() {
        alt
    } else if label_rect.width < 5 {
        match kind {
            PlaceholderKind::Loading => "…",
            PlaceholderKind::Broken => "×",
            PlaceholderKind::Empty => "□",
        }
    } else {
        match kind {
            PlaceholderKind::Loading => "[...]",
            PlaceholderKind::Broken => "[x]",
            PlaceholderKind::Empty => "[img]",
        }
    };
    let attrs = match kind {
        PlaceholderKind::Loading => CellAttrs::DIM,
        PlaceholderKind::Broken | PlaceholderKind::Empty => CellAttrs::NONE,
    };
    painter.draw_text_centered(label_rect, text, fg, attrs);
}

#[inline]
fn node_stable_key(node: NodeId) -> u64 {
    // Non-zero stable key combining the table kind salt with node identity.
    0x494D_4700_0000_0000u64 ^ u64::from(node.raw()).max(1)
}

/// Attaches or clears the repaint wake callback on [`ImageCache::shared()`] so async URL/file
/// decodes wake the TUI host event loop upon completion.
pub fn set_shared_wake_sink(sink: Option<Arc<dyn Fn() + Send + Sync>>) {
    ImageCache::shared().set_wake_sink(sink);
}

/// Registers [`ImageTuiSystem`] (using [`ImageCache::shared()`]) and [`ImageTuiMeasureHook`] on
/// `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    register_on_with_cache(backend, ImageCache::shared());
}

/// Registers [`ImageTuiSystem`] backed by `cache` and [`ImageTuiMeasureHook`] on `backend`.
pub fn register_on_with_cache<L: StoreLayoutEngine>(
    backend: &mut TuiBackend<L>,
    cache: Arc<ImageCache>,
) {
    let metrics = backend.metrics();
    backend.register_table_system(ImageTuiSystem::with_cache(cache));
    backend.register_measure_hook(Image::slot(), Arc::new(ImageTuiMeasureHook::new(metrics)));
}

/// Registers [`ImageTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(ImageTuiSystem::new());
}
