//! Skia adapter for `nativeview-svg` (`SkiaTableSystem`).
//!
//! Converts [`SvgPictureView`] shapes into Skia paths (`nonzero` / `evenodd` fills, round-capped
//! strokes matching the Web leaf) recorded once per `(content_hash, tint)` into a resolution-
//! independent `skia_safe::Picture` in viewBox space, held in the byte-budgeted [`SvgCache`] and
//! drawn with the node's `xMidYMid meet` transform. `nativeview-backend-skia` carries zero SVG code.
//!
//! - Draws only through the Skia API: no CPU rasterizer, no bitmap cache, no texture upload; zoom
//!   and HiDPI changes replay vectors.
//! - A cache hit verifies the picture words, so a `content_hash` collision never serves another
//!   picture.
//! - Empty and degenerate pictures (zero view box, non-finite coordinates) draw nothing.

mod record;

use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{MemoryPressureLevel, PluginCanvas, SkiaTableSystem};
use nativeview_resources::{MemoryPressureHub, MemoryTrimOutcome, MemoryTrimParticipant};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_svg::{Svg, SvgPicture, SvgPictureView};
pub use nativeview_svg::{Svg as SvgTable, SvgHitTestHook, SvgMeasureHook};
use skia_safe::{ClipOp, Picture, Rect};

use self::record::record_svg_picture_with_flags;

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

/// Thread-safe byte-budgeted O(1) `SlabLru` cache of resolution-independent recorded
/// [`SvgPicture`] vector pictures.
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

    /// `(hits, misses)` for recorded vector pictures since creation.
    pub fn hit_miss(&self) -> (u64, u64) {
        let inner = self.lock();
        (inner.hits, inner.misses)
    }

    /// Trims cached pictures on OS memory pressure (`Moderate` → 50% byte cap;
    /// `Background` / `Critical` → full purge) and returns exact reclaimed bytes and evicted
    /// entries.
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
        let bytes_after = inner.lru.live_bytes();
        let entries_after = inner.lru.len();
        MemoryTrimOutcome {
            bytes_freed: bytes_before.saturating_sub(bytes_after),
            entries_evicted: entries_before.saturating_sub(entries_after),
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

/// Records every shape, gradient, clip, and layer of `picture` (tinted when `tint` is set) into
/// a picture in viewBox space, with the heap bytes it keeps alive
/// ([`nativeview_backend_skia::retained_picture_bytes`]: path data included).
pub fn record_svg_picture(
    picture: SvgPictureView<'_>,
    tint: Option<ColorRgba>,
) -> Option<(Picture, usize)> {
    record_svg_picture_with_flags(picture, tint).map(|(pic, bytes, _)| (pic, bytes))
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

impl nativeview_backend_skia::CompositorTableSystem for SvgSkiaSystem {
    fn slot(&self) -> TableSlot {
        Svg::slot()
    }
}

impl SkiaTableSystem for SvgSkiaSystem {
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
        // `PluginCanvas` records into a resolution-independent `PictureRecorder` at 1x logical
        // coordinates and replays at any backing scale (2x/3x Retina, zoom, transforms). Always
        // draw the cached vector `Picture` rather than baking a 1x bitmap.
        let canvas = target.canvas();
        canvas.save();
        // Clip to the node's viewport `(0, 0, w, h)` matching SVG `overflow: hidden` so
        // blurs/drop shadows never bleed outside the SVG box.
        canvas.clip_rect(Rect::from_xywh(0.0, 0.0, w, h), ClipOp::Intersect, false);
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
mod illustration_tests;
#[cfg(test)]
mod tests;
