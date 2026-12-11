//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-image` (`nv.image`).
//!
//! Decodes [`Image`] sources through [`ImageCache`], respects [`ImageFit`], [`ImageSampling`],
//! and `SrcIn` tinting, presents pixels through [`TuiPainter::paint_raster_keyed`] (Kitty `U=1`,
//! iTerm2, Sixel, or pure-Unicode blocks), and renders accessible alt-text / loading / broken
//! placeholder frames when pixels are not yet available.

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
    BorderGlyphs, CellAttrs, CellMetrics, CellRect, PixelBuffer, TuiBackend, TuiPainter,
    TuiTableRegistry, TuiTableSystem,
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

use self::resample::ImageScratch;

const FRAME_BG_DARK: ColorRgba = ColorRgba::rgb(30, 41, 59);
const FRAME_BG_LIGHT: ColorRgba = ColorRgba::rgb(241, 245, 249);
const FRAME_BORDER_DARK: ColorRgba = ColorRgba::rgb(100, 116, 139);
const FRAME_BORDER_LIGHT: ColorRgba = ColorRgba::rgb(148, 163, 184);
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
        let cw = self.metrics.cell_width.max(1.0);
        let ch = self.metrics.cell_height.max(1.0);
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
/// Holds a reusable resample scratch buffer so steady-state repaints of warm cached images perform
/// zero heap allocations.
#[derive(Clone)]
pub struct ImageTuiSystem {
    cache: Arc<ImageCache>,
    scratch: Arc<Mutex<ImageScratch>>,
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
            scratch: Arc::new(Mutex::new(ImageScratch::default())),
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

        let (px_w, px_h) = painter.recommended_raster_size(inner.width, inner.height);
        let fit = row.fit();
        let sampling = row.sampling();
        let tint = row.tint().map(|c| ColorRgba::from_u32(c.to_word()));

        let lookup = self.cache.lookup_or_enqueue_for_draw(
            src_key,
            px_w as f32,
            px_h as f32,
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

        // Zero-copy fast path when untinted `Fill` already matches target dimensions (or when the
        // decoded buffer is already sized and fit stretches across the whole rect).
        if fit == ImageFit::Fill
            && tint.is_none()
            && decoded.width() == px_w
            && decoded.height() == px_h
        {
            let buf = PixelBuffer::new(decoded.rgba(), decoded.width(), decoded.height());
            return painter.paint_raster_keyed(inner, stable_key, &buf);
        }

        let mut guard = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        let Some((rgba, out_w, out_h)) =
            guard.get_or_compose(&decoded, px_w, px_h, fit, sampling, tint)
        else {
            drop(guard);
            paint_placeholder(painter, inner, alt, PlaceholderKind::Broken);
            return true;
        };
        let buf = PixelBuffer::new(rgba, out_w, out_h);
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
    if rect.width >= 2 && rect.height >= 2 {
        painter.stroke_border(rect, BorderGlyphs::SHARP, border, CellAttrs::NONE);
    }

    let label_rect = if rect.width >= 3 && rect.height >= 3 {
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

/// Registers [`ImageTuiSystem`] directly on a [`TuiTableRegistry`].
pub fn register_on_registry(registry: &mut TuiTableRegistry) {
    registry.register(ImageTuiSystem::new());
}
