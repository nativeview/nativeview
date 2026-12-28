//! Renderer-owned plugin picture cache [INV:plugins-native-skia].
//!
//! Every [`SkiaTableSystem`](crate::SkiaTableSystem) draws through the Skia API onto a
//! [`PluginCanvas`] whose commands are recorded once into a resolution-independent
//! `skia_safe::Picture` in node-local logical coordinates. Warm frames, zoom, HiDPI changes and
//! window resizes replay the cached picture; only a plugin epoch bump, a registry change, a node
//! resize or a new inherited text color records again. Pictures are CPU-side command lists
//! (plugins draw only raster or lazy images), so they are GPU-context independent and survive
//! context loss.

pub(crate) mod direct;
pub(crate) mod layers;

use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore, Rgba};
use skia_safe::{Canvas, ClipOp, Matrix, Paint, Picture, PictureRecorder, Rect};

use super::renderer_cache::{MAX_SKIA_PLUGIN_BYTES, MAX_SKIA_PLUGINS};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use std::cell::RefCell;

use crate::table_system::{
    PluginCanvas, PluginTextCtx, PluginTextDriver, RemovedNodeCursor, RemovedNodeLog,
    SkiaPaintPhase, SkiaTableRegistry, retained_picture_bytes,
};
use crate::text_cache::canonical_f32;

/// Everything a recorded picture depends on besides the node slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PictureInputs {
    node: NodeId,
    plugin_epoch: u64,
    registry_generation: u64,
    width_bits: u32,
    height_bits: u32,
    inherited_text_color: u32,
    is_rtl: bool,
    is_dark_color_scheme: bool,
}

struct CachedPluginPicture {
    inputs: PictureInputs,
    /// `None` when no attached plugin painted (negative entry: no re-record every frame).
    picture: Option<Picture>,
}

/// Picture cache keyed by the node slot index (one live entry per node).
pub(crate) struct PluginPictureCache {
    entries: SlabLru<usize, CachedPluginPicture, FastBuildHasher>,
    recorder: PictureRecorder,
    /// One node's per-plugin pictures and whether each is isolated (reused, empty between calls).
    layers: Vec<(Picture, bool)>,
    /// Paint of a plugin's isolation layer (default: opaque `SrcOver`).
    layer_paint: Paint,
    /// Removals of the registry's [`RemovedNodeLog`] already applied.
    removed_cursor: RemovedNodeCursor,
    hits: u64,
    recordings: u64,
}

impl PluginPictureCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: SlabLru::with_initial_capacity_and_hasher(
                MAX_SKIA_PLUGINS,
                MAX_SKIA_PLUGIN_BYTES,
                32,
                FastBuildHasher,
            ),
            recorder: PictureRecorder::new(),
            layers: Vec::new(),
            layer_paint: Paint::default(),
            removed_cursor: RemovedNodeCursor::default(),
            hits: 0,
            recordings: 0,
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub(crate) fn live_bytes(&self) -> usize {
        self.entries.live_bytes()
    }

    #[inline]
    pub(crate) fn evictions(&self) -> u64 {
        self.entries.evictions()
    }

    /// `(hits, recordings)` since the last [`Self::reset_counters`].
    #[inline]
    pub(crate) fn counters(&self) -> (u64, u64) {
        (self.hits, self.recordings)
    }

    #[inline]
    pub(crate) fn reset_counters(&mut self) {
        (self.hits, self.recordings) = (0, 0);
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    #[inline]
    pub(crate) fn trim_to_bytes(&mut self, max_bytes: usize) {
        self.entries.trim_to_bytes(max_bytes);
    }

    /// Drops the pictures of nodes removed since the last frame (all of them when this cache fell
    /// behind `log` or `log` belongs to another registry or backend reset). Call once per frame
    /// before drawing.
    pub(crate) fn forget_removed_nodes(&mut self, log: &RemovedNodeLog) {
        let end = log.end();
        if end == self.removed_cursor {
            return;
        }
        match log.since(self.removed_cursor) {
            Some(removed) => {
                for &node in removed {
                    let base = node.index() << 2;
                    for key in [base, base | 1, base | 2] {
                        if self
                            .entries
                            .peek(&key)
                            .is_some_and(|entry| entry.inputs.node == node)
                        {
                            self.entries.remove(&key);
                        }
                    }
                }
            }
            None => {
                self.entries.clear();
            }
        }
        self.removed_cursor = end;
    }

    /// Draws the plugins attached to `node` into `rect` (logical canvas coordinates), recording
    /// their picture first when any input changed.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        canvas: &Canvas,
        node: NodeId,
        plugin_epoch: u64,
        phase: SkiaPaintPhase,
        paint_mask: u128,
        rect: LayoutRect,
        inherited_text_color: Rgba,
        is_rtl: bool,
        is_dark_color_scheme: bool,
        (store, registry): super::SkiaPluginContext<'_>,
        text_ctx: Option<&mut PluginTextCtx<'_>>,
    ) {
        if !(rect.x.is_finite() && rect.y.is_finite())
            || !(rect.width.is_finite() && rect.width > 0.0)
            || !(rect.height.is_finite() && rect.height > 0.0)
        {
            return;
        }
        let key = (node.index() << 2) | usize::from(phase.as_u8());
        let tv_mask = paint_mask & registry.may_be_time_varying_mask();
        if tv_mask != 0 && registry.retained().any_in_mask(tv_mask, |sys| sys.is_time_varying(store, node)) {
            self.entries.remove(&key);
            self.recordings = self.recordings.saturating_add(1);
            if let (Some(p), _) = self.record(node, paint_mask, rect, inherited_text_color, is_rtl, is_dark_color_scheme, store, registry, text_ctx) {
                draw_at(canvas, &p, rect);
            }
            return;
        }
        let inputs = PictureInputs {
            node,
            plugin_epoch,
            registry_generation: registry.retained().generation(),
            width_bits: canonical_f32(rect.width).to_bits(),
            height_bits: canonical_f32(rect.height).to_bits(),
            inherited_text_color: inherited_text_color.0,
            is_rtl,
            is_dark_color_scheme,
        };
        if let Some(entry) = self.entries.get_mut(&key)
            && entry.inputs == inputs
        {
            self.hits = self.hits.saturating_add(1);
            if let Some(picture) = &entry.picture {
                draw_at(canvas, picture, rect);
            }
            return;
        }
        self.recordings = self.recordings.saturating_add(1);
        let (picture, path_bytes) = self.record(node, paint_mask, rect, inherited_text_color, is_rtl, is_dark_color_scheme, store, registry, text_ctx);
        if let Some(picture) = &picture {
            draw_at(canvas, picture, rect);
        }
        let bytes = picture
            .as_ref()
            .map_or(64, |p| retained_picture_bytes(p, path_bytes));
        self.entries
            .insert(key, CachedPluginPicture { inputs, picture }, bytes);
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        node: NodeId,
        paint_mask: u128,
        rect: LayoutRect,
        inherited_text_color: Rgba,
        is_rtl: bool,
        is_dark_color_scheme: bool,
        store: &NodeStore,
        registry: &SkiaTableRegistry,
        mut text_ctx: Option<&mut PluginTextCtx<'_>>,
    ) -> (Option<Picture>, usize) {
        let bounds = Rect::from_wh(rect.width, rect.height);
        let mut layers = std::mem::take(&mut self.layers);
        let mut path_bytes = 0usize;
        registry.retained().for_each_in_mask(paint_mask, |sys| {
            debug_assert!(
                sys.may_be_time_varying() || !sys.is_time_varying(store, node),
                "SkiaTableSystem for {:?} returned is_time_varying() == true while may_be_time_varying() == false",
                sys.slot(),
            );
            let recording = self.recorder.begin_recording(bounds, false);
            recording.clip_rect(bounds, ClipOp::Intersect, true);
            let cell = text_ctx.as_deref_mut().map(|c| RefCell::new(PluginTextCtx { font_mgr: c.font_mgr, text_engine: c.text_engine, base_typefaces: c.base_typefaces, shaped_scratch: c.shaped_scratch, typeface_hits: c.typeface_hits, typeface_misses: c.typeface_misses }));
            let driver: Option<&dyn PluginTextDriver> = cell.as_ref().map(|c| c as &dyn PluginTextDriver);
            let target = PluginCanvas::with_text_driver(
                recording,
                rect.width,
                rect.height,
                inherited_text_color,
                is_rtl,
                is_dark_color_scheme,
                driver,
            )
            .with_param_overrides(registry.param_overrides_of(node));
            if !sys.composites_src_over() {
                target.isolate();
            }
            let painted = sys.paint(store, node, &target);
            let isolated = target.is_isolated();
            path_bytes = path_bytes.saturating_add(target.path_bytes());
            if let Some(picture) = self.recorder.finish_recording_as_picture(Some(&bounds))
                && painted
            {
                layers.push((picture, isolated));
            }
        });
        let picture = match layers.as_slice() {
            [] => None,
            [(picture, false)] => Some(picture.clone()),
            _ => {
                // Each isolated plugin composites through its own layer, so a `Clear` / `Src`
                // blend replaces only that plugin's pixels (like one DOM element per plugin on
                // the Web). The layer comes from the `drawPicture` paint, never from a
                // `saveLayer` op: `SkRecordOptimize` drops a paintless
                // `saveLayer, drawPicture, restore` triple, which would undo the isolation.
                let composite = self.recorder.begin_recording(bounds, false);
                for (picture, isolated) in &layers {
                    composite.draw_picture(picture, None, isolated.then_some(&self.layer_paint));
                }
                self.recorder.finish_recording_as_picture(Some(&bounds))
            }
        };
        layers.clear();
        self.layers = layers;
        (picture, path_bytes)
    }
}

#[inline]
fn draw_at(canvas: &Canvas, picture: &Picture, rect: LayoutRect) {
    canvas.draw_picture(picture, Some(&Matrix::translate((rect.x, rect.y))), None);
}
