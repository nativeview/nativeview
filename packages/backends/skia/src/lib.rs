//! Cross-platform Skia [`StoreBackend`] targeting macOS, Windows, Linux, iOS, and Android.
//!
//! Consumes `(&NodeStore, &ChangeSet)` directly with zero copies, computes layout via any
//! [`StoreLayoutEngine`] (defaulting to [`TaffyStoreLayout`]), maintains a local-space retained
//! [`CompositorScene`] with flat `Copy` property trees, draws exclusively through the Skia API
//! (CPU raster surface, plus optional GPU `skia-metal` / `skia-vulkan` / `skia-d3d`), and
//! dispatches optional capability modules (`nativeview-svg-skia`, `nativeview-canvas-skia`, 3P plugins) through
//! [`SkiaTableRegistry`] with zero compile-time module dependencies.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod font;
pub mod frame_hook;
pub mod gpu;
mod hit_test;
mod pixel_buffer;
pub mod retained;
mod scroll;
mod scroll_physics;
pub mod table_system;
pub mod text;
pub(crate) use text::cache as text_cache;
pub use text::edit_host::{
    A11yEditOp, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome, EditTextExchange,
    SkiaEditCtx, SkiaEditHandler,
};
pub use text::paragraph as text_paragraph;

#[cfg(test)] mod tests;

use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::Instant;

use nativeview_abi::{ColorRgba, EventBatchBuf, NodeId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{BackendApplyStats, BackendError, LayoutRect, StoreBackend, Viewport};
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout, TextMeasurer};
use nativeview_store::{ChangeSet, NodeStore};

pub use nativeview_engine::InteractionTracker;

static NEXT_PLUGIN_EPOCH: AtomicU64 = AtomicU64::new(1);

#[inline]
pub(crate) fn next_plugin_epoch() -> u64 {
    nativeview_resources::next_nonzero_u64(&NEXT_PLUGIN_EPOCH)
}


pub use font::{bitmap_font_metrics, BitmapFontMetrics, BitmapFontTextMeasurer};
pub use frame_hook::{NodeTargets, SkiaFrameHook, SkiaFrameHooks, TargetsOf};
pub use gpu::d3d12::D3D12SwapchainConfig;
#[cfg(all(feature = "skia-d3d", target_os = "windows"))]
pub use gpu::d3d12::D3D12Swapchain;
pub use gpu::metal::MetalSwapchainConfig;
#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
pub use gpu::metal::MetalSwapchain;
pub use gpu::vulkan::VulkanSwapchainConfig;
#[cfg(feature = "skia-vulkan")]
pub use gpu::vulkan::VulkanSwapchain;
pub use gpu::{
    FrameLifecycleState, FrameTelemetry, GpuBackendKind, GpuContextLossReason, GpuFramePresenter,
    GpuSurfaceConfig, GpuSurfaceError, GpuSwapchain, MemoryPressureLevel, SwapchainExtent,
};
pub use gpu::skia::primitives::rect_is_valid;
pub use gpu::skia::renderer::to_skia_color;
pub use gpu::{
    CpuSkiaSurface, GpuSurface, GpuSurfaceBackend, RendererCacheStats, SkiaCanvasRenderer,
};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
pub use gpu::{GaneshPresenter, NativeSwapchain};
pub use nativeview_tables::interaction::{CursorKind, FocusModality, InteractionState, StateStyleRule};
pub use nativeview_tables::layout_ext::{
    compute_sticky_offset, GridItemPlacement, GridLayout, GridLine, GridSingleTrack, GridTrack,
    GridTrackPlacement, GridTrackUnit, LayoutDirection, LayoutExt, LogicalInlineEdges,
    PositionInsets, PositionMode,
};
pub use nativeview_tables::paint::{
    lerp_color_premul, sample_gradient_stops, BackgroundFill, GradientStop, LinearGradient,
    RadialGradient,
};
pub use nativeview_tables::snapshots::{LayoutSnapshot, VisualSnapshot};
pub use nativeview_tables::tables::{BoxShadow, Display};
pub use nativeview_tables::transform::Transform2D;
pub use nativeview_tables::{RowPatch, StylePatchExt};
pub use nativeview_compositor::{DisplayList, PaintOp};
pub use pixel_buffer::PixelBuffer;
pub use retained::{
    CompositorScene, CompositorStackingStyleSource, SceneDirtyKind, SceneSyncStats,
    SyncCommitParams,
};
pub use skia_safe::Canvas as SkiaCanvas;
pub use table_system::{
    retained_picture_bytes, DirectPaintCtx, DirectPaintGpu, DirectPluginCache, ExternalMirrorMode,
    ExternalTextureBinding, ExternalTextureQuery, FramePaintLayers, PaintLayer, PluginCanvas,
    PluginTextStyle, RemovedNodeCursor, RemovedNodeLog, SkiaPaintPhase, SkiaTableRegistry,
    SkiaTableSystem, TextureFilter, TextureRects,
};
pub use text::{
    parse_font_weight, CosmicFontSource, CosmicTextEngine, TextAlign, DEFAULT_FONT_WEIGHT,
};
pub use nativeview_engine::editing::{
    clamp_grapheme_boundary, grapheme_boundaries, grapheme_count, is_grapheme_boundary,
    next_grapheme_boundary, normalize_line_endings, paragraph_bounds_at, prev_grapheme_boundary,
    word_bounds_at, ShapedLineLayout, VisualGraphemeCluster,
};

pub(crate) const MAX_HIT_TEST_DEPTH: usize = 256;
pub const FOCUS_RING_COLOR: ColorRgba = ColorRgba::rgb(56, 189, 248);
pub const FOCUS_SELECTION_COLOR: ColorRgba = ColorRgba::rgba(56, 189, 248, 88);
pub const IME_PREEDIT_UNDERLINE_COLOR: ColorRgba = ColorRgba::rgb(56, 189, 248);
pub use nativeview_layout::SCROLLBAR_THUMB_COLOR;


pub struct SkiaBackend<L: StoreLayoutEngine = TaffyStoreLayout> {
    pub(crate) layout_tree: HeadlessBackend<L>,
    pub(crate) display_list: DisplayList,
    pub(crate) scene: CompositorScene,
    pub(crate) viewport: Viewport,
    pub(crate) viewport_dirty: bool,
    pub(crate) text_engine: Arc<CosmicTextEngine>,
    pub(crate) focused_node: Option<NodeId>,
    pub(crate) frame_hooks: SkiaFrameHooks,
    pub(crate) table_registry: SkiaTableRegistry,
    pub(crate) table_events: EventBatchBuf,
    pub(crate) plugin_epochs: Vec<u64>,
    pub(crate) base_plugin_epoch: u64,
    pub(crate) plugin_base_epoch_dirty: bool,
    pub(crate) synced_plugin_fg_mask: u128,
    pub(crate) user_hit_test_mask: u128,
    pub(crate) motion_scratch: Vec<NodeId>,
    pub(crate) motion_paint_scratch: Vec<NodeId>,
    pub(crate) plugin_dirty_scratch: Vec<NodeId>,
    last_commit_dirty_kind: SceneDirtyKind,
    last_commit_chunks_delta: u32,
}

impl Default for SkiaBackend<TaffyStoreLayout> {
    fn default() -> Self {
        Self::new()
    }
}

impl SkiaBackend<TaffyStoreLayout> {
    pub fn new() -> Self {
        Self::with_layout(TaffyStoreLayout::new())
    }
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    pub fn with_layout(layout: L) -> Self {
        Self::with_layout_and_text_engine(layout, CosmicTextEngine::shared())
    }

    pub fn with_layout_and_text_engine(layout: L, text_engine: Arc<CosmicTextEngine>) -> Self {
        let mut layout_tree = HeadlessBackend::with_layout(layout).with_mutation_tracking(false);
        layout_tree.set_text_measurer(Arc::clone(&text_engine) as Arc<dyn TextMeasurer>);
        layout_tree.scene_mut().set_overlay_scrollbars(true);
        Self {
            layout_tree,
            display_list: DisplayList::default(),
            scene: CompositorScene::new(),
            viewport: Viewport::default(),
            viewport_dirty: true,
            text_engine,
            focused_node: None,
            frame_hooks: SkiaFrameHooks::default(),
            table_registry: SkiaTableRegistry::new(),
            table_events: EventBatchBuf::new(),
            plugin_epochs: Vec::new(),
            base_plugin_epoch: next_plugin_epoch(),
            plugin_base_epoch_dirty: false,
            synced_plugin_fg_mask: 0,
            user_hit_test_mask: 0,
            motion_scratch: Vec::new(),
            motion_paint_scratch: Vec::new(),
            plugin_dirty_scratch: Vec::new(),
            last_commit_dirty_kind: SceneDirtyKind::None,
            last_commit_chunks_delta: 0,
        }
    }

    #[inline]
    pub fn register_table_system<S: SkiaTableSystem>(&mut self, system: S) -> &mut Self {
        self.table_registry.register(system);
        self.sync_table_hit_test_hooks();
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = true;
        self
    }

    /// Synchronizes Step 7 foreground [`nativeview_layout::LeafHitTestHook`] registrations on
    /// `LaidOutScene` with `table_registry.foreground_mask()` without overwriting or removing
    /// caller-owned custom hooks (`user_hit_test_mask`).
    pub(crate) fn sync_table_hit_test_hooks(&mut self) {
        let cur = self.table_registry.foreground_mask();
        let prev = self.synced_plugin_fg_mask;
        let added = (cur & !prev) & !self.user_hit_test_mask;
        let removed = prev & !cur;
        if added == 0 && removed == 0 {
            return;
        }
        let scene = self.layout_tree.scene_mut();
        for slot in nativeview_store::TableSet(added).iter_slots() {
            if !scene.has_hit_test_hook(slot) {
                scene.register_hit_test_hook(slot, hit_test::SkiaTableHitHook::shared());
                self.synced_plugin_fg_mask |= slot.bit();
            }
        }
        for slot in nativeview_store::TableSet(removed).iter_slots() {
            scene.unregister_hit_test_hook(slot);
            self.synced_plugin_fg_mask &= !slot.bit();
        }
    }

    #[inline] pub fn register_measure_hook(&mut self, slot: nativeview_store::TableSlot, hook: Arc<dyn nativeview_layout::LeafMeasureHook>) -> bool { self.layout_tree.scene_mut().register_measure_hook(slot, hook) }
    #[inline] pub fn register_drag_contributor(&mut self, slot: nativeview_store::TableSlot, contributor: Arc<dyn nativeview_engine::drag::DragPayloadContributor>) -> bool { self.layout_tree.scene_mut().register_drag_contributor(slot, contributor) }
    #[inline] pub fn unregister_drag_contributor(&mut self, slot: nativeview_store::TableSlot) -> bool { self.layout_tree.scene_mut().unregister_drag_contributor(slot) }
    #[inline] pub fn drag_contributors(&self) -> &nativeview_engine::drag::DragPayloadRegistry { self.layout_tree.scene().drag_contributors() }
    #[inline] pub fn resolve_internal_drag_payload(&self, store: &NodeStore, node: NodeId, explicit_mime: &str, explicit_data: &str) -> nativeview_abi::DragPayload { self.layout_tree.scene().resolve_internal_drag_payload(store, node, explicit_mime, explicit_data) }
    #[inline] pub fn register_hit_test_hook(&mut self, slot: nativeview_store::TableSlot, hook: Arc<dyn nativeview_layout::LeafHitTestHook>) -> bool { self.user_hit_test_mask |= slot.bit(); self.synced_plugin_fg_mask &= !slot.bit(); self.layout_tree.scene_mut().register_hit_test_hook(slot, hook) }
    #[inline] pub fn unregister_hit_test_hook(&mut self, slot: nativeview_store::TableSlot) -> bool { self.user_hit_test_mask |= slot.bit(); self.synced_plugin_fg_mask &= !slot.bit(); self.layout_tree.scene_mut().unregister_hit_test_hook(slot) }

    #[inline] pub fn table_registry(&self) -> &SkiaTableRegistry { &self.table_registry }
    #[inline] pub fn table_registry_mut(&mut self) -> &mut SkiaTableRegistry { self.base_plugin_epoch = next_plugin_epoch(); self.plugin_base_epoch_dirty = true; &mut self.table_registry }
    #[inline] pub fn set_plugin_wake_sink(&mut self, sink: Option<Arc<dyn Fn() + Send + Sync>>) { self.table_registry.set_wake_sink(sink); }
    #[inline] pub fn clear_plugin_wake_pending(&self) { self.table_registry.clear_wake_pending(); }
    #[inline] pub fn on_gpu_context_lost(&self) { self.table_registry.on_gpu_context_lost(); }
    /// Trims registered plugin caches and any private (non-hub-registered) [`CosmicTextEngine`] caches.
    pub fn trim_memory(&self, level: MemoryPressureLevel) {
        self.table_registry.trim_memory(level);
        if !self.text_engine.is_hub_registered() {
            let _ = self.text_engine.trim_memory(level);
        }
    }
    #[inline] pub fn external_frames(&self) -> &Arc<nativeview_resources::external_frame::ExternalFrameRegistry> { self.table_registry.external_frames() }
    #[inline] pub fn register_external_frame_source(&self, source: Arc<dyn nativeview_resources::external_frame::ExternalFrameSource>) -> nativeview_resources::external_frame::ExternalSourceHandle { self.table_registry.register_external_frame_source(source) }
    #[inline] pub fn table_events(&self) -> &EventBatchBuf { &self.table_events }
    #[inline] pub fn table_events_mut(&mut self) -> &mut EventBatchBuf { &mut self.table_events }
    pub fn text_engine(&self) -> &Arc<CosmicTextEngine> { &self.text_engine }
    pub fn layout_engine(&self) -> &L { self.layout_tree.layout_engine() }
    pub fn layout_engine_mut(&mut self) -> &mut L { self.layout_tree.layout_engine_mut() }
    pub fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) { self.layout_tree.set_text_measurer(measurer); }

    pub fn swap_layout_engine<NewL: StoreLayoutEngine>(self, next: NewL) -> SkiaBackend<NewL> {
        let capture_edges = self.layout_tree.layout_engine().capture_box_edges();
        let mut layout_tree = self.layout_tree.swap_layout_engine(next);
        layout_tree
            .layout_engine_mut()
            .set_capture_box_edges(capture_edges);
        SkiaBackend {
            layout_tree,
            display_list: DisplayList::default(),
            scene: CompositorScene::new(),
            viewport: self.viewport,
            viewport_dirty: true,
            text_engine: self.text_engine,
            focused_node: self.focused_node,
            frame_hooks: self.frame_hooks,
            table_registry: self.table_registry,
            table_events: self.table_events,
            plugin_epochs: self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
            plugin_base_epoch_dirty: self.plugin_base_epoch_dirty,
            synced_plugin_fg_mask: self.synced_plugin_fg_mask,
            user_hit_test_mask: self.user_hit_test_mask,
            motion_scratch: self.motion_scratch,
            motion_paint_scratch: self.motion_paint_scratch,
            plugin_dirty_scratch: self.plugin_dirty_scratch,
            last_commit_dirty_kind: self.last_commit_dirty_kind,
            last_commit_chunks_delta: self.last_commit_chunks_delta,
        }
    }

    /// Registered frame hooks (for inspector stacking/transform evaluation).
    #[inline]
    pub fn frame_hooks(&self) -> &SkiaFrameHooks {
        &self.frame_hooks
    }

    /// Dirty classification of the most recent [`Backend::commit`] call.
    #[inline]
    pub fn last_commit_dirty_kind(&self) -> SceneDirtyKind {
        self.last_commit_dirty_kind
    }

    /// Number of retained scene chunks emitted during the most recent [`Backend::commit`] call.
    #[inline]
    pub fn last_commit_chunks_delta(&self) -> u32 {
        self.last_commit_chunks_delta
    }

    #[inline]
    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Sets the `@media` environment; a change re-lays out and fully repaints on the next commit.
    pub fn set_media_env(&mut self, env: nativeview_tables::media::MediaEnv) -> bool {
        let changed = self.layout_tree.set_media_env(env);
        self.viewport_dirty |= changed;
        changed
    }

    #[inline]
    pub fn layout_tree(&self) -> &HeadlessBackend<L> {
        &self.layout_tree
    }

    #[inline]
    pub fn layout_tree_mut(&mut self) -> &mut HeadlessBackend<L> {
        &mut self.layout_tree
    }

    /// Returns `true` if `id` itself is effectively `display: none` (including `StateRules`
    /// overrides).
    #[inline]
    pub fn is_node_display_none_effective(&self, store: &NodeStore, id: NodeId) -> bool {
        nativeview_compositor::is_node_display_none_effective(store, self.layout_tree.scene(), id)
    }

    /// Returns `true` if `id` itself is effectively `display: contents` (including `StateRules`
    /// overrides) and is not root.
    #[inline]
    pub fn is_node_display_contents_effective(&self, store: &NodeStore, id: NodeId) -> bool {
        nativeview_compositor::is_node_display_contents_effective(store, self.layout_tree.scene(), id)
    }

    /// Computes the visual (scroll-shifted, sticky-clamped, `Transform2D`-mapped,
    /// top-layer-adjusted) layout rectangle of `node_id` in logical viewport coordinates.
    pub fn visual_rect_of(&self, store: &NodeStore, node_id: NodeId) -> Option<LayoutRect> {
        self.layout_tree
            .scene()
            .visual_rect_of_with_transform(store, node_id, |id, base| {
                self.frame_hooks.resolve_transform(id, base)
            })
    }

    /// Returns `true` when viewport-space `(x, y)` lies inside open top-layer overlay `ro`,
    /// incorporating live animated transforms from registered [`SkiaFrameHook`]s.
    pub fn overlay_contains_point(
        &self,
        store: &NodeStore,
        ro: nativeview_layout::ResolvedOverlay,
        x: f32,
        y: f32,
    ) -> bool {
        self.layout_tree
            .scene()
            .overlay_contains_point_with_transform(store, ro, x, y, |id, base| {
                self.frame_hooks.resolve_transform(id, base)
            })
    }

    #[inline]
    pub(crate) fn bump_plugin_epoch(&mut self, id: NodeId) {
        let idx = id.index();
        if idx >= self.plugin_epochs.len() {
            self.plugin_epochs.resize(idx + 1, 0);
        }
        self.plugin_epochs[idx] = next_plugin_epoch();
    }

    #[inline]
    pub fn plugin_epoch_of(&self, id: NodeId) -> u64 {
        self.plugin_epochs
            .get(id.index())
            .copied()
            .unwrap_or(0)
            .max(self.base_plugin_epoch)
    }

    /// Renders the retained [`CompositorScene`] (without plugin dispatch) onto a one-shot Skia
    /// CPU raster surface sized like `buffer` and reads it back into `buffer`.
    pub fn rasterize(&self, buffer: &mut PixelBuffer, clear_color: ColorRgba) {
        rasterize_onto(
            &self.scene,
            &self.text_engine,
            self.viewport.scale_factor,
            buffer,
            clear_color,
            None,
        );
    }

    /// Renders the retained [`CompositorScene`] including registered [`SkiaTableSystem`] plugins
    /// onto a one-shot Skia CPU raster surface and reads it back into `buffer`. Frame loops keep a
    /// persistent [`CpuSkiaSurface`] instead (warm caches, zero allocations).
    pub fn rasterize_with_store(
        &self,
        store: &NodeStore,
        buffer: &mut PixelBuffer,
        clear_color: ColorRgba,
    ) {
        rasterize_onto(
            &self.scene,
            &self.text_engine,
            self.viewport.scale_factor,
            buffer,
            clear_color,
            Some((store, &self.table_registry)),
        );
    }
}

fn rasterize_onto(
    scene: &CompositorScene,
    text_engine: &Arc<CosmicTextEngine>,
    scale_factor: f32,
    buffer: &mut PixelBuffer,
    clear_color: ColorRgba,
    plugins: Option<gpu::SkiaPluginContext<'_>>,
) {
    let Ok(mut surface) = CpuSkiaSurface::with_text_engine(
        buffer.width(),
        buffer.height(),
        scale_factor,
        Arc::clone(text_engine),
    ) else {
        return;
    };
    if surface
        .render_scene_cached_with_plugins(scene, scale_factor, clear_color, plugins)
        .is_ok()
    {
        let _ = surface.copy_to_pixel_buffer(buffer);
    }
}

impl<L: StoreLayoutEngine> StoreBackend for SkiaBackend<L> {
    fn name(&self) -> &'static str {
        "skia"
    }

    fn set_viewport(&mut self, surface_id: SurfaceId, viewport: Viewport) {
        if self.viewport != viewport {
            self.viewport = viewport;
            self.viewport_dirty = true;
        }
        self.layout_tree.set_viewport(surface_id, viewport);
    }

    fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        let vp_dirty = self.viewport_dirty;
        self.viewport_dirty = false;
        let t_mount = Instant::now();
        let (mut stats, outcome) = self.layout_tree.commit_with(
            store,
            changes,
            &mut frame_hook::FrameCommitHooks(&mut self.frame_hooks),
        );
        let layout_ran = outcome.layout_ran;
        let scroll_changed = self.layout_tree.scene().last_reconciled_scroll_nodes().len();
        let focus_out = self.apply_focus_recovery(store, outcome.focus);
        let mut plugin_dirty = std::mem::take(&mut self.plugin_dirty_scratch);
        plugin_dirty.clear();
        plugin_dirty.extend(focus_out.dirty.into_iter().flatten());
        if !self.table_registry.is_empty() {
            for &id in changes.created.iter().chain(changes.removed.iter()) {
                self.bump_plugin_epoch(id);
                plugin_dirty.push(id);
            }
            for &id in &changes.removed {
                self.table_registry.remove_node(id);
            }
            for tc in changes.tables() {
                if let Some(sys) = self.table_registry.get(tc.slot).cloned() {
                    sys.prepare_batch(store, &tc.nodes, &tc.detached);
                    for &id in tc.nodes.iter().chain(tc.detached.iter()) {
                        self.bump_plugin_epoch(id);
                        plugin_dirty.push(id);
                    }
                    if (self.table_registry.remove_node_mask() & tc.slot.bit()) != 0 {
                        for &id in &tc.detached {
                            sys.remove_node(id);
                        }
                    }
                }
                let watchers = self.table_registry.watchers_of(tc.slot);
                if watchers != 0 {
                    for &id in tc.nodes.iter().chain(tc.detached.iter()) {
                        if store.is_live(id) && (store.node_tables(id).raw() & watchers) != 0 {
                            self.bump_plugin_epoch(id);
                            plugin_dirty.push(id);
                        }
                    }
                }
            }
            let order_len = self.table_registry.len();
            let res_start = plugin_dirty.len();
            store.for_each_slot_owner_referencing_changed_resources(
                &self.table_registry.order_slots()[..order_len],
                changes,
                |_, owner| plugin_dirty.push(owner),
            );
            for &owner in &plugin_dirty[res_start..] {
                self.bump_plugin_epoch(owner);
            }
            let child_inv_mask = self.table_registry.invalidates_on_children_mask();
            if child_inv_mask != 0 && !changes.children.is_empty() {
                for &id in &changes.children {
                    if store.is_live(id) && (store.node_tables(id).raw() & child_inv_mask) != 0 {
                        self.bump_plugin_epoch(id);
                        plugin_dirty.push(id);
                    }
                }
            }
        }
        let base_dirty = std::mem::replace(&mut self.plugin_base_epoch_dirty, false);
        if base_dirty {
            self.sync_table_hit_test_hooks();
        }
        let chunks_before = self.scene.stats().chunks_emitted;
        let dirty_kind = self.sync_scene_for_commit(
            store,
            changes,
            vp_dirty,
            layout_ran,
            &plugin_dirty,
            base_dirty,
        );
        let chunks_delta = self
            .scene
            .stats()
            .chunks_emitted
            .saturating_sub(chunks_before);
        self.last_commit_dirty_kind = dirty_kind;
        self.last_commit_chunks_delta = chunks_delta as u32;
        self.plugin_dirty_scratch = plugin_dirty;
        stats.mount_us = nativeview_abi::DurationUs(t_mount.elapsed().as_micros() as u64);
        stats.mutation_count = match dirty_kind {
            SceneDirtyKind::None => 0,
            SceneDirtyKind::CompositeOnly => (changes.touched.len().max(scroll_changed)) as u32,
            SceneDirtyKind::PaintOnly | SceneDirtyKind::LayoutOrTree => {
                chunks_delta.max(changes.removed.len() as u64) as u32
            }
        };
        Ok(stats)
    }

    fn drain_events(&mut self, out: &mut EventBatchBuf) {
        self.layout_tree.drain_events(out);
        if !self.table_events.is_empty() {
            out.extend_from_validated(self.table_events.as_validated());
            self.table_events.clear();
        }
    }

    fn layout_of(&self, node_id: NodeId) -> Option<LayoutRect> {
        self.layout_tree.layout_of(node_id)
    }

    fn reset(&mut self) {
        self.layout_tree.reset();
        self.display_list.ops.clear();
        self.scene.clear();
        self.viewport_dirty = true;
        self.focused_node = None;
        self.frame_hooks.reset();
        self.table_registry.reset();
        self.table_events.clear();
        self.plugin_epochs.clear();
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = false;
    }
}
