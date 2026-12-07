//! Skia adapter for `nativeview-svg` (`SkiaTableSystem`).
//!
//! Converts [`SvgPictureView`] shapes into Skia paths (`nonzero` / `evenodd` fills, round-capped
//! strokes matching the Web leaf) recorded once per `(content_hash, tint)` into a resolution-
//! independent `skia_safe::Picture` in viewBox space, held in the byte-budgeted [`SvgCache`] and
//! drawn with the node's `xMidYMid meet` transform. `nativeview-backend-skia` carries zero SVG code.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{
    MemoryPressureLevel, PluginCanvas, SkiaTableSystem, retained_picture_bytes,
};
use nativeview_resources::{MemoryPressureHub, MemoryTrimOutcome, MemoryTrimParticipant};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_svg::{
    FillRule, Paint as SvgPaint, StrokeCap, StrokeJoin, Svg, SvgPicture, SvgPictureView,
    VectorPathCmd,
};
pub use nativeview_svg::{Svg as SvgTable, SvgHitTestHook, SvgMeasureHook};
use skia_safe::{
    Color, Image, Paint, PaintCap, PaintJoin, PaintStyle, PathBuilder, PathFillType, Picture,
    PictureRecorder, Rect, SamplingOptions, surfaces,
};

/// Default maximum cached SVG pictures in [`SvgCache`].
pub const DEFAULT_SVG_CACHE_MAX_ENTRIES: usize = 512;
/// Default maximum byte budget (Skia's approximate picture size) for [`SvgCache`] (4 MiB).
pub const DEFAULT_SVG_CACHE_MAX_BYTES: usize = 4 * 1024 * 1024;
/// Maximum device-pixel dimension eligible for the fast cached icon `Image` blit path.
pub const MAX_ICON_RASTER_DIM: u16 = 128;

/// Cache key of one pre-rasterized UI icon `Image` at exact device-pixel dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IconRasterKey {
    pub content_hash: u64,
    pub tint: Option<[u8; 4]>,
    pub dev_w: u16,
    pub dev_h: u16,
    pub mirror: bool,
}

struct RasterEntry {
    image: Image,
    words: Arc<[u32]>,
    has_current_color: bool,
}

/// Cache key of one recorded [`SvgPicture`] with an optional tint. Size-independent: the picture
/// is vector data in viewBox space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SvgCacheKey {
    pub content_hash: u64,
    pub tint: Option<[u8; 4]>,
}

impl SvgCacheKey {
    #[inline]
    pub fn new(content_hash: u64, tint: Option<ColorRgba>) -> Self {
        Self {
            content_hash,
            tint: tint.map(|c| [c.r, c.g, c.b, c.a]),
        }
    }
}

struct CacheEntry {
    picture: Picture,
    /// Canonical flat words the picture was recorded from: a hit must match them exactly, so a
    /// 64-bit `content_hash` collision can never serve another picture.
    words: Arc<[u32]>,
    /// `true` when at least one shape used `currentColor`; `false` entries are tint-invariant and
    /// live under `(content_hash, None)` so every tint shares one recorded `Picture`.
    has_current_color: bool,
}

struct SvgCacheInner {
    lru: SlabLru<SvgCacheKey, CacheEntry, FastBuildHasher>,
    raster_lru: SlabLru<IconRasterKey, RasterEntry, FastBuildHasher>,
    hits: u64,
    misses: u64,
    raster_hits: u64,
    raster_misses: u64,
}

/// Thread-safe byte-budgeted O(1) `SlabLru` cache of recorded [`SvgPicture`] pictures and
/// device-pixel pre-rasterized UI icon [`Image`]s.
pub struct SvgCache {
    max_bytes: usize,
    inner: Mutex<SvgCacheInner>,
}

impl SvgCache {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        let cap = max_entries.max(1);
        let bytes = max_bytes.max(4096);
        let inner = Mutex::new(SvgCacheInner {
            lru: SlabLru::with_initial_capacity_and_hasher(
                cap,
                bytes,
                cap.min(32),
                FastBuildHasher,
            ),
            raster_lru: SlabLru::with_initial_capacity_and_hasher(
                cap,
                bytes,
                cap.min(32),
                FastBuildHasher,
            ),
            hits: 0,
            misses: 0,
            raster_hits: 0,
            raster_misses: 0,
        });
        Self {
            max_bytes: bytes,
            inner,
        }
    }

    /// Returns the process-wide shared [`SvgCache`], automatically registered as a weak
    /// participant on [`MemoryPressureHub::global`].
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<Arc<SvgCache>> = OnceLock::new();
        GLOBAL.get_or_init(|| {
            let cache = Arc::new(Self::new(
                DEFAULT_SVG_CACHE_MAX_ENTRIES,
                DEFAULT_SVG_CACHE_MAX_BYTES,
            ));
            MemoryPressureHub::global().register_weak(
                Arc::downgrade(&cache) as std::sync::Weak<dyn MemoryTrimParticipant>,
            );
            cache
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SvgCacheInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn len(&self) -> usize {
        self.lock().lru.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn total_bytes(&self) -> usize {
        self.lock().lru.live_bytes()
    }

    /// `(hits, misses)` for recorded vector pictures since creation.
    pub fn hit_miss(&self) -> (u64, u64) {
        let inner = self.lock();
        (inner.hits, inner.misses)
    }

    /// `(hits, misses)` for pre-rasterized device-pixel UI icon images since creation.
    pub fn raster_hit_miss(&self) -> (u64, u64) {
        let inner = self.lock();
        (inner.raster_hits, inner.raster_misses)
    }

    /// Number of cached device-pixel UI icon images.
    pub fn raster_len(&self) -> usize {
        self.lock().raster_lru.len()
    }

    /// Trims cached pictures and icon images on OS memory pressure (`Moderate` → 50% byte cap;
    /// `Background` / `Critical` → full purge) and returns exact reclaimed bytes and evicted
    /// entries.
    pub fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        let mut inner = self.lock();
        let bytes_before = inner.lru.live_bytes() + inner.raster_lru.live_bytes();
        let entries_before = inner.lru.len() + inner.raster_lru.len();
        match level {
            MemoryPressureLevel::Moderate => {
                inner.lru.trim_to_bytes(self.max_bytes / 2);
                inner.raster_lru.trim_to_bytes(self.max_bytes / 2);
            }
            MemoryPressureLevel::Background | MemoryPressureLevel::Critical => {
                inner.lru.clear();
                inner.raster_lru.clear();
            }
        }
        let bytes_after = inner.lru.live_bytes() + inner.raster_lru.live_bytes();
        let entries_after = inner.lru.len() + inner.raster_lru.len();
        MemoryTrimOutcome {
            bytes_freed: bytes_before.saturating_sub(bytes_after),
            entries_evicted: entries_before.saturating_sub(entries_after),
        }
    }

    pub fn clear(&self) {
        let mut inner = self.lock();
        inner.lru.clear();
        inner.raster_lru.clear();
    }

    /// Returns the recorded picture of `picture` with `tint` (viewBox coordinates), recording it
    /// on a miss. `None` when the picture has no drawable shapes.
    ///
    /// Pictures without `currentColor` paints are cached tint-invariantly under `(content_hash, None)`
    /// so drawing the same fixed-color picture under different tints or inherited text colors never
    /// duplicates Skia recordings.
    pub fn get_or_record(
        &self,
        picture: SvgPictureView<'_>,
        tint: Option<ColorRgba>,
    ) -> Option<Picture> {
        let hash = picture.content_hash();
        let exact_key = SvgCacheKey::new(hash, tint);
        let invariant_key = SvgCacheKey::new(hash, None);
        let words = picture.words();
        {
            let mut inner = self.lock();
            if let Some(hit) = inner
                .lru
                .get_mut(&exact_key)
                .filter(|e| *e.words == *words)
                .map(|e| e.picture.clone())
            {
                inner.hits += 1;
                return Some(hit);
            }
            if tint.is_some()
                && let Some(hit) = inner
                    .lru
                    .get_mut(&invariant_key)
                    .filter(|e| !e.has_current_color && *e.words == *words)
                    .map(|e| e.picture.clone())
            {
                inner.hits += 1;
                return Some(hit);
            }
        }
        let (recorded, bytes, has_current_color) = record_svg_picture_with_flags(picture, tint)?;
        let store_key = if has_current_color {
            exact_key
        } else {
            invariant_key
        };
        let mut inner = self.lock();
        inner.misses += 1;
        if let Some(existing) = inner.lru.peek(&store_key) {
            // Raced in, or a 64-bit hash collision: never overwrite, serve our own recording.
            return Some(if *existing.words == *words {
                existing.picture.clone()
            } else {
                recorded
            });
        }
        inner.lru.insert(
            store_key,
            CacheEntry {
                picture: recorded.clone(),
                words: Arc::from(words),
                has_current_color,
            },
            bytes,
        );
        Some(recorded)
    }

    /// Returns a cached device-pixel [`Image`] for a UI-sized icon (`dev_w <= 128 && dev_h <= 128`),
    /// rasterizing its recorded vector [`Picture`] once on miss. Steady-state hits avoid all
    /// per-frame vector path tessellation and MSAA stencil work.
    #[allow(clippy::too_many_arguments)]
    pub fn get_or_rasterize_icon(
        &self,
        picture: SvgPictureView<'_>,
        tint: Option<ColorRgba>,
        dev_w: u16,
        dev_h: u16,
        sx: f32,
        sy: f32,
        logical_w: f32,
        scale: f32,
        ox: f32,
        oy: f32,
        mirror: bool,
    ) -> Option<Image> {
        if dev_w == 0 || dev_h == 0 || dev_w > MAX_ICON_RASTER_DIM || dev_h > MAX_ICON_RASTER_DIM {
            return None;
        }
        let hash = picture.content_hash();
        let tint_arr = tint.map(|c| [c.r, c.g, c.b, c.a]);
        let exact_key = IconRasterKey {
            content_hash: hash,
            tint: tint_arr,
            dev_w,
            dev_h,
            mirror,
        };
        let invariant_key = IconRasterKey {
            tint: None,
            ..exact_key
        };
        let words = picture.words();
        {
            let mut inner = self.lock();
            if let Some(hit) = inner
                .raster_lru
                .get_mut(&exact_key)
                .filter(|e| *e.words == *words)
                .map(|e| e.image.clone())
            {
                inner.raster_hits += 1;
                return Some(hit);
            }
            if tint.is_some()
                && let Some(hit) = inner
                    .raster_lru
                    .get_mut(&invariant_key)
                    .filter(|e| !e.has_current_color && *e.words == *words)
                    .map(|e| e.image.clone())
            {
                inner.raster_hits += 1;
                return Some(hit);
            }
        }
        let has_current_color = picture.has_current_color();
        let recorded = self.get_or_record(picture, tint)?;
        let mut surface = surfaces::raster_n32_premul((i32::from(dev_w), i32::from(dev_h)))?;
        let c = surface.canvas();
        c.clear(Color::TRANSPARENT);
        c.scale((sx, sy));
        if mirror {
            c.translate((logical_w, 0.0));
            c.scale((-1.0, 1.0));
        }
        c.translate((ox, oy));
        c.scale((scale, scale));
        c.draw_picture(&recorded, None, None);
        let image = surface.image_snapshot();
        let bytes = usize::from(dev_w) * usize::from(dev_h) * 4;
        let store_key = if has_current_color {
            exact_key
        } else {
            invariant_key
        };
        let mut inner = self.lock();
        inner.raster_misses += 1;
        if let Some(existing) = inner.raster_lru.peek(&store_key) {
            return Some(if *existing.words == *words {
                existing.image.clone()
            } else {
                image
            });
        }
        inner.raster_lru.insert(
            store_key,
            RasterEntry {
                image: image.clone(),
                words: Arc::from(words),
                has_current_color,
            },
            bytes,
        );
        Some(image)
    }
}

#[inline]
fn skia_color(c: ColorRgba) -> Color {
    Color::from_argb(c.a, c.r, c.g, c.b)
}

/// Records every shape of `picture` (tinted when `tint` is set) into a picture in viewBox space,
/// with the heap bytes it keeps alive ([`retained_picture_bytes`]: path data included).
pub fn record_svg_picture(
    picture: SvgPictureView<'_>,
    tint: Option<ColorRgba>,
) -> Option<(Picture, usize)> {
    record_svg_picture_with_flags(picture, tint).map(|(pic, bytes, _)| (pic, bytes))
}

fn record_svg_picture_with_flags(
    picture: SvgPictureView<'_>,
    tint: Option<ColorRgba>,
) -> Option<(Picture, usize, bool)> {
    let (vx, vy, vw, vh) = picture.view_box();
    let max_stroke = picture
        .shapes()
        .map(|s| s.stroke_width())
        .filter(|w| w.is_finite())
        .fold(0.0f32, f32::max);
    let bounds = Rect::from_xywh(vx, vy, vw, vh).with_outset((max_stroke, max_stroke));
    if !bounds.is_finite() || bounds.is_empty() {
        return None;
    }
    let mut recorder = PictureRecorder::new();
    let canvas = recorder.begin_recording(bounds, false);
    let mut fill = Paint::default();
    fill.set_anti_alias(true).set_style(PaintStyle::Fill);
    let mut stroke = Paint::default();
    stroke
        .set_anti_alias(true)
        .set_style(PaintStyle::Stroke)
        .set_stroke_cap(PaintCap::Round)
        .set_stroke_join(PaintJoin::Round);
    let mut builder = PathBuilder::new();
    let mut drew = false;
    let mut has_current_color = false;
    let mut path_bytes = 0usize;
    for shape in picture.shapes() {
        has_current_color |= shape.fill().is_some_and(SvgPaint::is_current_color)
            || shape.stroke().is_some_and(SvgPaint::is_current_color);
        let (fill_color, stroke_color) = shape.effective_colors(tint);
        let fill_color = fill_color.filter(|c| c.a > 0);
        let stroke_width = shape.stroke_width();
        let stroke_color =
            stroke_color.filter(|c| c.a > 0 && stroke_width.is_finite() && stroke_width > 0.0);
        if shape.cmd_count() == 0 || (fill_color.is_none() && stroke_color.is_none()) {
            continue;
        }
        builder.reset();
        builder.set_fill_type(match shape.fill_rule() {
            FillRule::NonZero => PathFillType::Winding,
            FillRule::EvenOdd => PathFillType::EvenOdd,
        });
        for cmd in shape.cmds() {
            match cmd {
                VectorPathCmd::MoveTo(x, y) => {
                    builder.move_to((x, y));
                }
                VectorPathCmd::LineTo(x, y) => {
                    builder.line_to((x, y));
                }
                VectorPathCmd::QuadTo(cx, cy, x, y) => {
                    builder.quad_to((cx, cy), (x, y));
                }
                VectorPathCmd::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
                    builder.cubic_to((c1x, c1y), (c2x, c2y), (x, y));
                }
                VectorPathCmd::Close => {
                    builder.close();
                }
            }
        }
        let path = builder.snapshot();
        if !path.is_finite() {
            continue;
        }
        path_bytes = path_bytes.saturating_add(path.approximate_bytes_used());
        if let Some(color) = fill_color {
            fill.set_color(skia_color(color));
            canvas.draw_path(&path, &fill);
            drew = true;
        }
        if let Some(color) = stroke_color {
            stroke
                .set_color(skia_color(color))
                .set_stroke_width(stroke_width)
                .set_stroke_cap(match shape.stroke_cap() {
                    StrokeCap::Round => PaintCap::Round,
                    StrokeCap::Butt => PaintCap::Butt,
                    StrokeCap::Square => PaintCap::Square,
                })
                .set_stroke_join(match shape.stroke_join() {
                    StrokeJoin::Round => PaintJoin::Round,
                    StrokeJoin::Miter => PaintJoin::Miter,
                    StrokeJoin::Bevel => PaintJoin::Bevel,
                });
            canvas.draw_path(&path, &stroke);
            drew = true;
        }
    }
    let recorded = recorder.finish_recording_as_picture(Some(&bounds))?;
    drew.then(|| {
        let bytes = retained_picture_bytes(&recorded, path_bytes);
        (recorded, bytes, has_current_color)
    })
}

impl MemoryTrimParticipant for SvgCache {
    fn name(&self) -> &'static str {
        "svg-cache"
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        SvgCache::trim_memory(self, level)
    }
}

/// `SkiaTableSystem` plugin drawing [`Svg`] (`nv.svg`) nodes as cached vector pictures.
#[derive(Debug, Default, Clone, Copy)]
pub struct SvgSkiaSystem;

impl SkiaTableSystem for SvgSkiaSystem {
    fn slot(&self) -> TableSlot {
        Svg::slot()
    }

    fn trim_memory(&self, _level: MemoryPressureLevel) {
        // `SvgCache::global()` is auto-registered on `MemoryPressureHub::global()`, so per-window
        // `SkiaTableRegistry::trim_memory` does not double-trim it; private `SvgCache::new(...)`
        // instances still trim via `SvgCache::trim_memory` / `MemoryTrimParticipant`.
    }

    /// SVG shapes fill and stroke with `SrcOver` only.
    fn composites_src_over(&self) -> bool {
        true
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<Svg>(node) else {
            return false;
        };
        let Some(pic) = store.resource::<SvgPicture>(row.picture()) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        let Some((scale, ox, oy)) = pic.view_box_transform(0.0, 0.0, w, h) else {
            return false;
        };
        // Untinted `currentColor` inherits the node's resolved text color (`Typography::color`),
        // matching Web CSS `currentColor` and all native hosts; fixed colors remain unaffected.
        let tint = Some(ColorRgba::from(
            row.tint().unwrap_or_else(|| target.inherited_text_color()),
        ));
        let canvas = target.canvas();
        let ctm = canvas.local_to_device_as_3x3();
        let axis_aligned = ctm[1].abs() < 1e-4
            && ctm[3].abs() < 1e-4
            && ctm[6].abs() < 1e-4
            && ctm[7].abs() < 1e-4
            && (ctm[8] - 1.0).abs() < 1e-4
            && ctm[0] > 0.0
            && ctm[4] > 0.0
            && (ctm[2] - ctm[2].round()).abs() < 1e-2
            && (ctm[5] - ctm[5].round()).abs() < 1e-2;
        if axis_aligned {
            let (sx, sy) = (ctm[0], ctm[4]);
            let (dev_w_f, dev_h_f) = (w * sx, h * sy);
            let (dev_w_r, dev_h_r) = (dev_w_f.round(), dev_h_f.round());
            if dev_w_r >= 1.0
                && dev_h_r >= 1.0
                && dev_w_r <= f32::from(MAX_ICON_RASTER_DIM)
                && dev_h_r <= f32::from(MAX_ICON_RASTER_DIM)
                && (dev_w_f - dev_w_r).abs() < 1e-2
                && (dev_h_f - dev_h_r).abs() < 1e-2
                && let Some(img) = SvgCache::global().get_or_rasterize_icon(
                    pic,
                    tint,
                    dev_w_r as u16,
                    dev_h_r as u16,
                    sx,
                    sy,
                    w,
                    scale,
                    ox,
                    oy,
                    row.mirror_directional() && target.is_rtl(),
                )
            {
                let mut blit = Paint::default();
                blit.set_anti_alias(false);
                canvas.draw_image_rect_with_sampling_options(
                    &img,
                    None,
                    Rect::from_xywh(0.0, 0.0, w, h),
                    SamplingOptions::default(),
                    &blit,
                );
                return true;
            }
        }
        let Some(recorded) = SvgCache::global().get_or_record(pic, tint) else {
            return false;
        };
        canvas.save();
        if row.mirror_directional() && target.is_rtl() {
            canvas.translate((w, 0.0));
            canvas.scale((-1.0, 1.0));
        }
        canvas.translate((ox, oy));
        canvas.scale((scale, scale));
        canvas.draw_picture(&recorded, None, None);
        canvas.restore();
        true
    }
}

#[cfg(test)]
mod tests;
