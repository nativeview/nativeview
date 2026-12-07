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
    Color, Paint, PaintCap, PaintJoin, PaintStyle, PathBuilder, PathFillType, Picture,
    PictureRecorder, Rect,
};

/// Default maximum cached SVG pictures in [`SvgCache`].
pub const DEFAULT_SVG_CACHE_MAX_ENTRIES: usize = 512;
/// Default maximum byte budget (Skia's approximate picture size) for [`SvgCache`] (4 MiB).
pub const DEFAULT_SVG_CACHE_MAX_BYTES: usize = 4 * 1024 * 1024;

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
    hits: u64,
    misses: u64,
}

/// Thread-safe byte-budgeted O(1) `SlabLru` cache of recorded [`SvgPicture`] pictures.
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
            hits: 0,
            misses: 0,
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

    /// `(hits, misses)` since creation.
    pub fn hit_miss(&self) -> (u64, u64) {
        let inner = self.lock();
        (inner.hits, inner.misses)
    }

    /// Trims cached pictures on OS memory pressure (`Moderate` → 50% byte cap; `Background` /
    /// `Critical` → full purge) and returns exact reclaimed bytes and evicted entries.
    pub fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        let mut inner = self.lock();
        let bytes_before = inner.lru.live_bytes();
        let entries_before = inner.lru.len();
        match level {
            MemoryPressureLevel::Moderate => {
                inner.lru.trim_to_bytes(self.max_bytes / 2);
            }
            MemoryPressureLevel::Background | MemoryPressureLevel::Critical => {
                inner.lru.clear();
            }
        }
        MemoryTrimOutcome {
            bytes_freed: bytes_before.saturating_sub(inner.lru.live_bytes()),
            entries_evicted: entries_before.saturating_sub(inner.lru.len()),
        }
    }

    pub fn clear(&self) {
        self.lock().lru.clear();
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
        let Some(recorded) = SvgCache::global().get_or_record(pic, tint) else {
            return false;
        };
        let canvas = target.canvas();
        canvas.save();
        if row.mirror_directional() {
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
