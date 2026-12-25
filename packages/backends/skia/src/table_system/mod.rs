//! Uniform plugin system (`SkiaTableSystem` + `SkiaTableRegistry`) for `nativeview-backend-skia`.
//!
//! `nativeview-backend-skia` has **zero dependencies** on any capability module (`svg`, `canvas`, or 3P
//! plugins). Thin leaf crates (`nativeview-svg-skia`, `nativeview-canvas-skia`, 3P crates) implement
//! [`SkiaTableSystem`] and register onto a [`SkiaTableRegistry`].
//!
//! Plugins draw only through the Skia API ([INV:plugins-native-skia]): the renderer hands each
//! plugin a [`PluginCanvas`] whose drawing it records into a `skia_safe::Picture`, caches per node
//! and replays every frame. There is no plugin pixel buffer and no CPU-to-texture upload.

mod paint_ctx;
mod registry;

use std::sync::Arc;

use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore, TableSet, TableSlot};

pub use crate::gpu::plugin::direct::{
    DirectPaintCtx, DirectPaintGpu, DirectPluginCache, ExternalMirrorMode, ExternalTextureBinding,
    ExternalTextureQuery, TextureFilter, TextureRects,
};
pub use crate::gpu::plugin::layers::{
    FramePaintLayers, PaintLayer, RemovedNodeCursor, RemovedNodeLog,
};
/// Paint phase within a node's local op sequence where a [`SkiaTableSystem`] draws.
pub use nativeview_compositor::PluginPaintPhase as SkiaPaintPhase;

pub use self::paint_ctx::{retained_picture_bytes, PluginCanvas, PluginTextStyle};
pub(crate) use self::paint_ctx::{
    draw_shaped_or_bitmap, PluginTextCtx, PluginTextDriver, StyledTextDraw,
};
#[cfg(test)]
pub(crate) use self::registry::fill_test_rect;
pub use self::registry::{SkiaMaskedSystemsIter, SkiaTableRegistry, SkiaTableSystemsIter};

/// Uniform capability plugin trait: plugins draw natively through the Skia API.
pub trait SkiaTableSystem: Send + Sync + 'static {
    /// Table slot handled by this plugin (e.g. `Svg::slot()`, `Canvas::slot()`).
    fn slot(&self) -> TableSlot;

    /// Registers the systems of tables that only work together with this one.
    fn register_companions(&self, _registry: &mut SkiaTableRegistry) {}

    /// Finds out how large a node is that its style gives no size.
    fn measure_hook(&self) -> Option<Arc<dyn nativeview_layout::LeafMeasureHook>> {
        None
    }

    /// Draws `node` onto `target` in node-local logical coordinates. Returns `false` when it
    /// drew nothing (e.g. the node row or its resource is missing).
    ///
    /// The output is recorded into a cached picture: it must depend only on the store state
    /// behind the node's plugin epoch, the node size and `target.inherited_text_color()`, and it
    /// must draw only raster or lazy images (no GPU texture-backed images: pictures outlive GPU
    /// contexts).
    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool;

    /// Paint phase for this plugin (`BeforeBackground`, `BeforeBorders`, or `Foreground`).
    /// Defaults to `Foreground`.
    fn paint_phase(&self) -> SkiaPaintPhase {
        SkiaPaintPhase::Foreground
    }

    /// Returns `true` when this plugin supplies live external textures via
    /// [`Self::external_texture`]. Static Skia plugins leave the default `false` so
    /// [`SkiaTableRegistry`] takes a single predicted branch straight to `PluginPictureCache`.
    fn is_external_texture_system(&self) -> bool {
        false
    }

    /// Returns a live external-texture binding for `node` (bypassing `PluginPictureCache`).
    ///
    /// Plugins call `query.acquire_oriented_size(texture_id, quarter_turns)` to obtain the live
    /// oriented frame dimensions `(eff_w, eff_h)` and compute `rects` against `rect`.
    ///
    /// Systems overriding this MUST also return `true` from [`Self::is_external_texture_system`].
    /// Static Skia plugins leave the default `None`.
    fn external_texture(
        &self,
        _store: &NodeStore,
        _node: NodeId,
        _rect: LayoutRect,
        _query: &mut ExternalTextureQuery<'_>,
    ) -> Option<ExternalTextureBinding> {
        None
    }

    /// Returns `true` when this plugin draws directly onto the live Skia [`skia_safe::Canvas`]
    /// via [`Self::draw_direct`] (bypassing `PluginPictureCache`).
    fn paints_directly(&self) -> bool {
        false
    }

    /// Draws `node` directly onto the live Skia [`skia_safe::Canvas`] via `ctx` (bypassing
    /// `PluginPictureCache`). Systems overriding this MUST return `true` from
    /// [`Self::paints_directly`].
    fn draw_direct(&self, _store: &NodeStore, _node: NodeId, _ctx: &mut DirectPaintCtx<'_>) {}

    /// Frame-start hook invoked once per painted frame for plugins returning `true` from
    /// [`Self::paints_directly`] (e.g. advancing async decode priority epochs).
    fn begin_frame(&self) {}

    /// Releases any plugin-owned GPU context resources when a Ganesh `DirectContext` is lost.
    fn on_gpu_context_lost(&self) {}

    /// Installs or clears a host wake callback triggered when async plugin work completes.
    fn set_wake_sink(&self, _sink: Option<Arc<dyn Fn() + Send + Sync>>) {}

    /// Clears any coalesced pending wake flag after the host consumes `PluginInvalidated`.
    fn clear_wake_pending(&self) {}

    /// Whether [`Self::paint`] composites only like `SrcOver` (or calls
    /// [`PluginCanvas::isolate`] itself before a `Clear` / `Src` blend). The default `false`
    /// composites the plugin's picture through its own layer, so a `canvas.clear(..)` never
    /// punches through the backdrop; plugins that guarantee `SrcOver` skip that layer.
    fn composites_src_over(&self) -> bool {
        false
    }

    /// Declarative bitset of other table slots whose changes (including attach/detach) must
    /// invalidate cached pictures for nodes carrying this plugin's table.
    fn watched_slots(&self) -> TableSet {
        TableSet::EMPTY
    }

    /// Returns `true` when changes to a node's child list (`ChangeSet::children`) must invalidate
    /// cached pictures for nodes carrying this plugin's table.
    fn invalidates_on_children(&self) -> bool {
        false
    }

    /// System-level prefilter indicating [`Self::is_time_varying`] may return `true` for some
    /// nodes. Static plugins leave this `false` so warm `PluginPictureCache` hits pay a single
    /// bitmask test with zero vtable calls.
    fn may_be_time_varying(&self) -> bool {
        false
    }

    /// Returns `true` when [`Self::paint`] depends on live wall-clock time for `node` and must
    /// bypass `PluginPictureCache` so every frame paints fresh output without caching stale state.
    ///
    /// Systems overriding this MUST also return `true` from [`Self::may_be_time_varying`].
    fn is_time_varying(&self, _store: &NodeStore, _node: NodeId) -> bool {
        false
    }

    /// Table-major commit preparation hook invoked once per commit when this plugin's table has
    /// dirty (`dirty`) or `detached` owners in `ChangeSet`.
    fn prepare_batch(&self, _store: &NodeStore, _dirty: &[NodeId], _detached: &[NodeId]) {}

    /// Opt-in flag indicating this plugin holds per-node state cleaned up in [`Self::remove_node`].
    ///
    /// Stateless plugins leave the default `false` so bulk unmounts skip them with zero vtable
    /// calls. Systems overriding [`Self::remove_node`] MUST return `true`.
    fn may_handle_remove_node(&self) -> bool {
        false
    }

    /// Cleans up per-node plugin state when `node` detaches this table or is removed.
    fn remove_node(&self, _node: NodeId) {}

    /// Clears all per-node plugin state when the owning backend is reset.
    fn reset(&self) {}

    /// Releases cached plugin memory in response to OS memory pressure.
    fn trim_memory(&self, _level: crate::gpu::MemoryPressureLevel) {}

    /// When `true`, nodes carrying this plugin's table suppress default `TextContent` painting.
    fn suppresses_text_content(&self) -> bool {
        false
    }

    /// Optional focused-node editing handler exposed by editable-control plugins.
    fn edit_handler(&self) -> Option<&dyn nativeview_layout::EditHandler> {
        None
    }
}
