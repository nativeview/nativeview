//! Renderer-owned plugin picture cache [INV:plugins-native-skia].
//!
//! Every [`SkiaTableSystem`](crate::SkiaTableSystem) draws through the Skia API onto a
//! [`PluginCanvas`] whose commands are recorded once into a resolution-independent
//! `skia_safe::Picture` in node-local logical coordinates. Warm frames, zoom, HiDPI changes and
//! window resizes replay the cached picture; only a plugin epoch bump, a registry change, a node
//! resize or a new inherited text color records again. Pictures are CPU-side command lists
//! (plugins draw only raster or lazy images), so they are GPU-context independent and survive
//! context loss.

use nve_engine::LayoutRect;
use nve_store::{NodeId, NodeStore, Rgba};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::{Canvas, ClipOp, Matrix, Picture, PictureRecorder, Rect};

use super::renderer_cache::{MAX_SKIA_PLUGIN_BYTES, MAX_SKIA_PLUGINS};
use crate::slab_lru::{FastBuildHasher, SlabLru};
use crate::table_system::{PluginCanvas, SkiaTableRegistry};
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

    /// Draws the plugins attached to `node` into `rect` (logical canvas coordinates), recording
    /// their picture first when any input changed.
    pub(crate) fn draw(
        &mut self,
        canvas: &Canvas,
        node: NodeId,
        plugin_epoch: u64,
        rect: LayoutRect,
        inherited_text_color: Rgba,
        (store, registry): super::SkiaPluginContext<'_>,
    ) {
        if !(rect.x.is_finite() && rect.y.is_finite())
            || !(rect.width.is_finite() && rect.width > 0.0)
            || !(rect.height.is_finite() && rect.height > 0.0)
        {
            return;
        }
        let inputs = PictureInputs {
            node,
            plugin_epoch,
            registry_generation: registry.generation(),
            width_bits: canonical_f32(rect.width).to_bits(),
            height_bits: canonical_f32(rect.height).to_bits(),
            inherited_text_color: inherited_text_color.0,
        };
        let key = node.index();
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
        let picture = self.record(node, rect, inherited_text_color, store, registry);
        if let Some(picture) = &picture {
            draw_at(canvas, picture, rect);
        }
        let bytes = picture
            .as_ref()
            .map_or(64, |p| p.approximate_bytes_used().max(64));
        self.entries
            .insert(key, CachedPluginPicture { inputs, picture }, bytes);
    }

    fn record(
        &mut self,
        node: NodeId,
        rect: LayoutRect,
        inherited_text_color: Rgba,
        store: &NodeStore,
        registry: &SkiaTableRegistry,
    ) -> Option<Picture> {
        let bounds = Rect::from_wh(rect.width, rect.height);
        let recording = self.recorder.begin_recording(bounds, false);
        recording.clip_rect(bounds, ClipOp::Intersect, true);
        let target = PluginCanvas::new(recording, rect.width, rect.height, inherited_text_color);
        let painted = registry.paint(store, node, &target);
        let isolated = target.is_isolated();
        let picture = self.recorder.finish_recording_as_picture(Some(&bounds));
        let picture = picture.filter(|_| painted)?;
        if !isolated {
            return Some(picture);
        }
        // Bake the isolation layer into the cached picture: `Clear` / `Src` blends replace only
        // the plugin's own pixels and warm frames replay one `draw_picture` with no branching.
        let layered = self.recorder.begin_recording(bounds, false);
        layered.save_layer(&SaveLayerRec::default().bounds(&bounds));
        layered.draw_picture(&picture, None, None);
        layered.restore();
        self.recorder.finish_recording_as_picture(Some(&bounds))
    }
}

#[inline]
fn draw_at(canvas: &Canvas, picture: &Picture, rect: LayoutRect) {
    canvas.draw_picture(picture, Some(&Matrix::translate((rect.x, rect.y))), None);
}
