//! Cross-platform GPU/CPU Skia [`StoreBackend`] for Native View Engine.
//!
//! `nativeview-backend-skia` consumes `(&NodeStore, &ChangeSet)` directly with zero intermediate
//! serialization, computes layout through any [`StoreLayoutEngine`] (defaulting to
//! [`TaffyStoreLayout`]), maintains a local-space retained [`CompositorScene`] with flat `Copy`
//! property trees, shapes Unicode/BiDi text via [`CosmicTextEngine`], and paints exclusively
//! through the Skia API — either onto an always-available CPU raster surface ([`CpuSkiaSurface`])
//! or hardware GPU swapchains (`skia-metal`, `skia-vulkan`, `skia-d3d`).
//!
//! Capability modules (`svg`, `canvas`, `image`, `motion`, 3P plugins) integrate at runtime via
//! [`SkiaTableSystem`] and [`CompositorFrameHook`] with zero compile-time module dependencies.
//!
//! Most desktop apps pair this crate with `nativeview-backend-skia-desktop` or depend on the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.
//!
//! ![Backends Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! ## Quick Start
//!
//! Commit a [`NodeStore`] transaction to [`SkiaBackend`] and rasterize a frame into a
//! [`PixelBuffer`]:
//!
//! ```rust
//! use nativeview_abi::{ColorRgba, SurfaceId};
//! use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
//! use nativeview_engine::{StoreBackend, Viewport};
//! use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
//! use nativeview_tables::tables::{Layout, Visual};
//!
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//! {
//!     let mut tx = store.tx();
//!     let card = tx.create();
//!     tx.set_children(NodeId::ROOT, &[card]);
//!     tx.edit::<Layout>(card)
//!         .width(Length::points(120.0))
//!         .height(Length::points(60.0));
//!     tx.edit::<Visual>(card).background(Rgba::rgb(56, 189, 248));
//!     tx.commit_into(&mut changes);
//! }
//!
//! let mut backend = SkiaBackend::new();
//! backend.set_viewport(
//!     SurfaceId::ROOT,
//!     Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 },
//! );
//! backend.commit(&store, &changes).expect("commit");
//!
//! let mut pixels = PixelBuffer::new(200, 100);
//! backend.rasterize(&mut pixels, ColorRgba::rgb(15, 23, 42));
//! assert_eq!(pixels.get_rgb(20, 20), Some((56, 189, 248)));
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Enables | Platforms |
//! | :--- | :--- | :--- |
//! | `skia-metal` | Apple Metal hardware GPU swapchain & offscreen Ganesh context | macOS, iOS |
//! | `skia-vulkan` | Cross-platform Vulkan (`ash`) hardware GPU swapchain & offscreen context | Linux, Android, Windows, MoltenVK |
//! | `skia-d3d` | Direct3D 12 + DXGI flip-discard hardware GPU swapchain & offscreen context | Windows |
//!
//! ## Key Modules
//!
//! - [`gpu`]: Unified [`GpuSwapchain`], [`GpuSurface`], [`CpuSkiaSurface`], [`SkiaCanvasRenderer`],
//!   and hardware GPU presenters.
//! - [`retained`]: Skia replay bridge over [`CompositorScene`] and property-tree sync stats.
//! - [`table_system`]: Zero-dependency capability plugin seam ([`SkiaTableSystem`],
//!   [`SkiaTableRegistry`], [`PluginCanvas`], [`FramePaintLayers`]).
//! - [`text`]: HarfBuzz/Unicode [`CosmicTextEngine`], rich paragraph shaping, and [`EditHandler`].
//! - [`frame_hook`]: Per-frame animation override integration ([`CompositorFrameHook`], [`CompositorFrameHookList`]).
//! - [`font`]: Embedded zero-dependency 5×7 ASCII bitmap fallback font.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub use nativeview_text::bitmap_font as font;
pub mod frame_hook;
pub mod gpu;
mod hit_test;
mod pixel_buffer;
pub mod retained;
mod scroll;
mod scroll_physics;
pub mod table_system;
pub mod text;
pub(crate) use nativeview_text::cache as text_cache;
pub use nativeview_engine::TextExchange;
pub use nativeview_layout::{
    A11yEditOp, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
    StoreLayoutEngine,
};
pub use nativeview_text::paragraph as text_paragraph;

#[cfg(test)] mod tests;

use std::sync::Arc;

use nativeview_abi::{ColorRgba, EventBatchBuf, NodeId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{LayoutRect, Viewport};
#[cfg(doc)]
use nativeview_engine::StoreBackend;
use nativeview_layout::{TaffyStoreLayout, TextMeasurer};
use nativeview_store::NodeStore;

pub use nativeview_engine::InteractionTracker;

pub(crate) use nativeview_compositor::next_plugin_epoch;


pub use font::{bitmap_font_metrics, BitmapFontMetrics, BitmapFontTextMeasurer};
pub use nativeview_compositor::{
    AppTickHooksCompositorHook, CompositorFrameHook, CompositorFrameHookList,
    CompositorTableSystem, NodeTargets, RetainedEditHost, TargetsOf,
};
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
pub use gpu::skia::shapes::continuous_rrect_path;
pub use gpu::skia::renderer::to_skia_color;
pub use gpu::{
    CpuSkiaSurface, GpuSurface, GpuSurfaceBackend, RendererCacheStats, SkiaCanvasRenderer,
};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
pub use gpu::{GaneshPresenter, NativeSwapchain};
pub use nativeview_tables::interaction::{CursorKind, FocusModality, InteractionState};
pub use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
pub use nativeview_tables::layout_ext::{
    compute_sticky_offset, GridItemPlacement, GridLayout, GridLine, GridSingleTrack, GridTrack,
    GridTrackPlacement, GridTrackUnit, LayoutDirection, LayoutExt, LogicalInlineEdges,
    PositionInsets, PositionMode,
};
pub use nativeview_tables::paint::{
    lerp_color_premul, sample_gradient_stops, BackgroundFill, GradientStop, LinearGradient,
    RadialGradient,
};
pub use nativeview_engine::shape::box_shape_contains_point;
pub use nativeview_engine::snapshots::{LayoutSnapshot, VisualSnapshot};
pub use nativeview_tables::tables::{BoxShadow, Display};
pub use nativeview_tables::transform::Transform2D;
pub use nativeview_tables::{RowPatch, StylePatchExt};
pub use nativeview_compositor::{DisplayList, PaintOp, ReplayFilter};
pub use pixel_buffer::PixelBuffer;
pub use retained::{
    snapshot_subtree_from_store, snapshot_subtree_from_store_into, CompositorScene,
    CompositorStackingStyleSource, DamageHistory, DamageRegion, SceneDirtyKind, SceneSyncStats,
    SubtreeCacheFingerprint, SubtreeScratch, SyncCommitParams,
};
pub use skia_safe::Canvas as SkiaCanvas;
pub use table_system::{
    retained_picture_bytes, DirectPaintCtx, DirectPaintGpu, DirectPluginCache, ExternalMirrorMode,
    ExternalTextureBinding, ExternalTextureQuery, FramePaintLayers, LayerPaintCtx, PaintLayer,
    PluginCanvas, PluginTextStyle, RemovedNodeCursor, RemovedNodeLog, SkiaPaintPhase,
    SkiaTableRegistry, SkiaTableSystem, TextureFilter, TextureRects,
};
pub use text::{
    line_height_for, parse_font_weight, sanitize_font_weight, CosmicFontSource, CosmicTextEngine,
    GenericFamily, GlyphOutline, OutlineCommand, ParagraphGlyph, ShapedGlyph, ShapedParagraph,
    TextDecorStroke,
    ShapedRuns, TextAlign, DEFAULT_FONT_WEIGHT,
};
pub use nativeview_engine::editing::{
    clamp_grapheme_boundary, grapheme_boundaries, grapheme_count, is_grapheme_boundary,
    next_grapheme_boundary, normalize_line_endings, paragraph_bounds_at, prev_grapheme_boundary,
    word_bounds_at, ShapedLineLayout, VisualGraphemeCluster,
};

pub(crate) const MAX_HIT_TEST_DEPTH: usize = 256;
/// Default RGBA stroke color painted for `:focus-visible` focus rings.
pub const FOCUS_RING_COLOR: ColorRgba = ColorRgba::rgb(56, 189, 248);
/// Default RGBA highlight fill painted for focused text selections.
pub const FOCUS_SELECTION_COLOR: ColorRgba = ColorRgba::rgba(56, 189, 248, 88);
/// Default RGBA underline color painted beneath active IME preedit text.
pub const IME_PREEDIT_UNDERLINE_COLOR: ColorRgba = ColorRgba::rgb(56, 189, 248);
pub use nativeview_layout::SCROLLBAR_THUMB_COLOR;

/// Cross-platform Skia [`StoreBackend`] combining layout, retained compositing, hit-testing,
/// scroll physics, text shaping, and extensible capability plugins.
///
/// # Examples
///
/// ```rust
/// use nativeview_abi::SurfaceId;
/// use nativeview_backend_skia::SkiaBackend;
/// use nativeview_engine::{StoreBackend, Viewport};
///
/// let mut backend = SkiaBackend::new();
/// backend.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 600.0, scale_factor: 2.0 });
/// assert_eq!(backend.viewport().width, 800.0);
/// ```
pub struct SkiaBackend<L: StoreLayoutEngine = TaffyStoreLayout> {
    pub(crate) layout_tree: HeadlessBackend<L>,
    pub(crate) display_list: DisplayList,
    pub(crate) scene: CompositorScene,
    pub(crate) surface_id: SurfaceId,
    pub(crate) viewport: Viewport,
    pub(crate) viewport_dirty: bool,
    pub(crate) text_engine: Arc<CosmicTextEngine>,
    pub(crate) preedit_measure: Arc<nativeview_compositor::PreeditMeasureState>,
    pub(crate) focused_node: Option<NodeId>,
    pub(crate) frame_hooks: CompositorFrameHookList,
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
    pub(crate) param_dirty_scratch: Vec<NodeId>,
    /// Nodes a focus change repaints: the old and new focus and every ancestor whose
    /// `:focus-within` flips (reused, so steady-state focus moves allocate nothing).
    pub(crate) focus_dirty_scratch: Vec<NodeId>,
    pub(crate) last_commit_dirty_kind: SceneDirtyKind,
    pub(crate) last_commit_chunks_delta: u32,
}

impl Default for SkiaBackend<TaffyStoreLayout> {
    fn default() -> Self {
        Self::new()
    }
}

impl SkiaBackend<TaffyStoreLayout> {
    /// Creates a new [`SkiaBackend`] backed by [`TaffyStoreLayout`] and the shared [`CosmicTextEngine`].
    pub fn new() -> Self {
        Self::with_layout(TaffyStoreLayout::new())
    }

    /// Creates a [`SkiaBackend`] backed by [`TaffyStoreLayout`] and an explicit [`CosmicTextEngine`].
    pub fn with_text_engine(text_engine: Arc<CosmicTextEngine>) -> Self {
        Self::with_layout_and_text_engine(TaffyStoreLayout::new(), text_engine)
    }
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Flushes stale text-measurement, paragraph, and Taffy layout caches and bumps
    /// [`CosmicTextEngine::font_epoch`] so mounted text, text inputs, and top-layer modals
    /// re-measure and re-paint cleanly after a live OS font-scale / Dynamic Type change.
    pub fn invalidate_text_scale(&mut self) {
        self.text_engine.invalidate_text_scale();
        self.layout_tree
            .set_text_measurer(Arc::clone(&self.text_engine) as Arc<dyn TextMeasurer>);
        self.viewport_dirty = true;
    }
    /// Creates a [`SkiaBackend`] with a custom [`StoreLayoutEngine`] and the shared [`CosmicTextEngine`].
    pub fn with_layout(layout: L) -> Self {
        Self::with_layout_and_text_engine(layout, CosmicTextEngine::shared())
    }

    /// Creates a [`SkiaBackend`] with explicit layout and text-shaping engines.
    pub fn with_layout_and_text_engine(layout: L, text_engine: Arc<CosmicTextEngine>) -> Self {
        let mut layout_tree = HeadlessBackend::with_layout(layout).with_mutation_tracking(false);
        layout_tree.set_text_measurer(Arc::clone(&text_engine) as Arc<dyn TextMeasurer>);
        layout_tree.scene_mut().set_overlay_scrollbars(true);
        Self {
            layout_tree,
            display_list: DisplayList::default(),
            scene: CompositorScene::new(),
            surface_id: SurfaceId::ROOT,
            viewport: Viewport::default(),
            viewport_dirty: true,
            text_engine,
            preedit_measure: Arc::new(nativeview_compositor::PreeditMeasureState::new()),
            focused_node: None,
            frame_hooks: CompositorFrameHookList::default(),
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
            param_dirty_scratch: Vec::new(),
            focus_dirty_scratch: Vec::new(),
            last_commit_dirty_kind: SceneDirtyKind::None,
            last_commit_chunks_delta: 0,
        }
    }

    /// Registers a [`SkiaTableSystem`] capability plugin and synchronizes its hit-test hook.
    #[inline]
    pub fn register_table_system<S: SkiaTableSystem>(&mut self, system: S) -> &mut Self {
        if let Some(hook) = system.measure_hook() {
            self.register_measure_hook(system.slot(), hook);
        }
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
        let cur = self.table_registry.retained().foreground_mask();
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

    /// Registers a custom [`nativeview_layout::LeafMeasureHook`] for intrinsic layout of `slot`.
    #[inline]
    pub fn register_measure_hook(
        &mut self,
        slot: nativeview_store::TableSlot,
        hook: Arc<dyn nativeview_layout::LeafMeasureHook>,
    ) -> bool {
        let wrapped: Arc<dyn nativeview_layout::LeafMeasureHook> = Arc::new(
            nativeview_compositor::PreeditMeasureHook::new(hook, Arc::clone(&self.preedit_measure)),
        );
        self.layout_tree.scene_mut().register_measure_hook(slot, wrapped)
    }
    /// Registers a [`nativeview_engine::drag::DragPayloadContributor`] for nodes carrying `slot`.
    #[inline] pub fn register_drag_contributor(&mut self, slot: nativeview_store::TableSlot, contributor: Arc<dyn nativeview_engine::drag::DragPayloadContributor>) -> bool { self.layout_tree.scene_mut().register_drag_contributor(slot, contributor) }
    /// Unregisters the drag payload contributor for `slot`.
    #[inline] pub fn unregister_drag_contributor(&mut self, slot: nativeview_store::TableSlot) -> bool { self.layout_tree.scene_mut().unregister_drag_contributor(slot) }
    /// Returns the registered drag payload contributor registry.
    #[inline] pub fn drag_contributors(&self) -> &nativeview_engine::drag::DragPayloadRegistry { self.layout_tree.scene().drag_contributors() }
    /// Resolves the drag payload for `node`, consulting registered contributors before explicit fallbacks.
    #[inline] pub fn resolve_internal_drag_payload(&self, store: &NodeStore, node: NodeId, explicit_mime: &str, explicit_data: &str) -> nativeview_abi::DragPayload { self.layout_tree.scene().resolve_internal_drag_payload(store, node, explicit_mime, explicit_data) }
    /// Registers a custom [`nativeview_layout::LeafHitTestHook`] for `slot` (takes ownership from auto-synced hooks).
    #[inline] pub fn register_hit_test_hook(&mut self, slot: nativeview_store::TableSlot, hook: Arc<dyn nativeview_layout::LeafHitTestHook>) -> bool { self.user_hit_test_mask |= slot.bit(); self.synced_plugin_fg_mask &= !slot.bit(); self.layout_tree.scene_mut().register_hit_test_hook(slot, hook) }
    /// Unregisters a custom hit-test hook for `slot`.
    #[inline] pub fn unregister_hit_test_hook(&mut self, slot: nativeview_store::TableSlot) -> bool { self.user_hit_test_mask |= slot.bit(); self.synced_plugin_fg_mask &= !slot.bit(); self.layout_tree.scene_mut().unregister_hit_test_hook(slot) }

    /// Returns the registered [`SkiaTableRegistry`].
    #[inline] pub fn table_registry(&self) -> &SkiaTableRegistry { &self.table_registry }
    /// This host's `NV_EVENT_WINDOW_HOST_ENVIRONMENT` batch: the Skia toolkit and the tables of
    /// every registered [`SkiaTableSystem`] (send it again after registering more).
    pub fn host_environment_batch(&self) -> Vec<u8> {
        nativeview_engine::ext::slot_registry::host_environment_batch(nativeview_abi::NV_HOST_TOOLKIT_SKIA, self.table_registry.retained().order_slots())
    }
    /// Returns mutable access to [`SkiaTableRegistry`] and invalidates cached plugin epochs.
    #[inline] pub fn table_registry_mut(&mut self) -> &mut SkiaTableRegistry { self.base_plugin_epoch = next_plugin_epoch(); self.plugin_base_epoch_dirty = true; &mut self.table_registry }
    /// Installs or clears the async wake callback forwarded to registered plugins.
    #[inline] pub fn set_plugin_wake_sink(&mut self, sink: Option<Arc<dyn Fn() + Send + Sync>>) { self.table_registry.set_wake_sink(sink); }
    /// Clears coalesced pending wake flags on registered plugins.
    #[inline] pub fn clear_plugin_wake_pending(&self) { self.table_registry.clear_wake_pending(); }
    /// Notifies registered plugins that the active Ganesh GPU context was lost.
    #[inline] pub fn on_gpu_context_lost(&self) { self.table_registry.on_gpu_context_lost(); }
    /// Trims registered plugin caches and any private (non-hub-registered) [`CosmicTextEngine`] caches.
    pub fn trim_memory(&self, level: MemoryPressureLevel) {
        self.table_registry.trim_memory(level);
        if !self.text_engine.is_hub_registered() {
            let _ = self.text_engine.trim_memory(level);
        }
    }
    /// Returns the shared [`nativeview_resources::external_frame::ExternalFrameRegistry`].
    #[inline] pub fn external_frames(&self) -> &Arc<nativeview_resources::external_frame::ExternalFrameRegistry> { self.table_registry.external_frames() }
    /// Registers an external frame source (camera/video) with the plugin registry.
    #[inline] pub fn register_external_frame_source(&self, source: Arc<dyn nativeview_resources::external_frame::ExternalFrameSource>) -> nativeview_resources::external_frame::ExternalSourceHandle { self.table_registry.register_external_frame_source(source) }
    /// Returns the staging [`EventBatchBuf`] holding plugin-emitted events awaiting drain.
    #[inline] pub fn table_events(&self) -> &EventBatchBuf { &self.table_events }
    /// Returns mutable access to the plugin-emitted [`EventBatchBuf`].
    #[inline] pub fn table_events_mut(&mut self) -> &mut EventBatchBuf { &mut self.table_events }
    /// Returns the [`CosmicTextEngine`] shared by layout and rendering.
    pub fn text_engine(&self) -> &Arc<CosmicTextEngine> { &self.text_engine }
    /// Returns the active [`StoreLayoutEngine`].
    pub fn layout_engine(&self) -> &L { self.layout_tree.layout_engine() }
    /// Returns mutable access to the active [`StoreLayoutEngine`].
    pub fn layout_engine_mut(&mut self) -> &mut L { self.layout_tree.layout_engine_mut() }
    /// Overrides the [`TextMeasurer`] used by the layout tree.
    pub fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) { self.layout_tree.set_text_measurer(measurer); }

    /// Replaces the [`StoreLayoutEngine`] in place while preserving plugins, hooks, and viewport state.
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
            surface_id: self.surface_id,
            viewport: self.viewport,
            viewport_dirty: true,
            text_engine: self.text_engine,
            preedit_measure: self.preedit_measure,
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
            param_dirty_scratch: self.param_dirty_scratch,
            focus_dirty_scratch: self.focus_dirty_scratch,
            last_commit_dirty_kind: self.last_commit_dirty_kind,
            last_commit_chunks_delta: self.last_commit_chunks_delta,
        }
    }

    /// Registered frame hooks (for inspector stacking/transform evaluation).
    #[inline]
    pub fn frame_hooks(&self) -> &CompositorFrameHookList {
        &self.frame_hooks
    }

    /// Dirty classification of the most recent [`StoreBackend::commit`] call.
    #[inline]
    pub fn last_commit_dirty_kind(&self) -> SceneDirtyKind {
        self.last_commit_dirty_kind
    }

    /// Number of retained scene chunks emitted during the most recent [`StoreBackend::commit`] call.
    #[inline]
    pub fn last_commit_chunks_delta(&self) -> u32 {
        self.last_commit_chunks_delta
    }

    /// Returns the currently configured logical [`Viewport`].
    #[inline]
    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Sets the `@media` environment; a change re-lays out and fully repaints on the next commit.
    pub fn set_media_env(&mut self, env: nativeview_tables::media::MediaEnv) -> bool {
        self.table_registry.set_reduce_animations(env.reduced_motion);
        let changed = self.layout_tree.set_media_env(env);
        self.viewport_dirty |= changed;
        changed
    }

    /// Updates the host display corner radii used as the root concentric radius seed.
    pub fn set_display_corners(&mut self, corners: nativeview_abi::DisplayCornerRadii) -> bool {
        let changed = self.layout_tree.set_display_corners(corners);
        self.viewport_dirty |= changed;
        changed
    }

    /// Returns the currently configured host display corner radii.
    #[inline]
    pub fn display_corners(&self) -> nativeview_abi::DisplayCornerRadii {
        self.layout_tree.display_corners()
    }

    /// Returns the underlying [`HeadlessBackend`] maintaining layout, interaction, and scroll state.
    #[inline]
    pub fn layout_tree(&self) -> &HeadlessBackend<L> {
        &self.layout_tree
    }

    /// Returns mutable access to the underlying [`HeadlessBackend`].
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

    /// Returns `true` when `id` is promoted to the compositor's top layer (popovers, dialogs,
    /// modals), where inherited ancestor paint clips stop applying.
    #[inline]
    #[must_use]
    pub fn is_node_top_layer(&self, id: NodeId) -> bool {
        self.scene
            .transform_for_node(id)
            .is_some_and(|tf| tf.is_top_layer())
    }

    /// Returns `(clips_children, effective_hidden, opacity_zero)` for `id` using authoritative
    /// compositor state (`display: none`, `EffectNode::effective_hidden`, `EffectNode::opacity`,
    /// and `ClipNode::clips_children`). Separating `effective_hidden` (which descendants can
    /// override via `Visibility::Visible`) from `opacity_zero` (which suppresses all non-top-layer
    /// descendants) keeps capture bounds consistent with CSS/compositor visibility.
    #[must_use]
    pub fn node_paint_state(&self, store: &NodeStore, id: NodeId) -> (bool, bool, bool) {
        if self.is_node_display_none_effective(store, id) {
            return (false, true, true);
        }
        let (effective_hidden, opacity_zero) = self
            .scene
            .effect_for_node(id)
            .map_or((false, false), |eff| (eff.effective_hidden, eff.opacity <= 0.001));
        let clips = self
            .scene
            .clip_for_node(id)
            .is_some_and(|c| c.clips_children);
        (clips, effective_hidden, opacity_zero)
    }

    /// Returns `Some(paragraph_node)` when `filter` excludes a logical inline descendant folded
    /// into a painted cached `DrawParagraph` chunk (so callers can reject or handle explicitly
    /// instead of silently painting excluded inline text).
    #[must_use]
    pub fn has_excluded_folded_inline_run(
        &self,
        filter: nativeview_compositor::ReplayFilter<'_>,
    ) -> Option<NodeId> {
        if filter.excluded.is_empty() || filter.store.is_none() {
            return None;
        }
        for meta in self.scene.chunks() {
            if !meta.is_live() || !filter.has_excluded_descendant(meta.node_id) {
                continue;
            }
            let has_para = self.scene.arenas().op_slice(meta).iter().any(|op| {
                matches!(op, nativeview_compositor::chunks::LocalPaintOp::DrawParagraph { .. })
            });
            if has_para && filter.should_paint_node(&self.scene, meta.node_id) {
                return Some(meta.node_id);
            }
        }
        None
    }

    /// Computes the visual (scroll-shifted, sticky-clamped, `Transform2D`-mapped,
    /// top-layer-adjusted) layout rectangle of `node_id` in logical viewport coordinates.
    pub fn visual_rect_of(&self, store: &NodeStore, node_id: NodeId) -> Option<LayoutRect> {
        self.frame_hooks.visual_rect(self.layout_tree.scene(), store, node_id)
    }

    /// Returns `true` when viewport-space `(x, y)` lies inside open top-layer overlay `ro`,
    /// incorporating live animated transforms from registered [`CompositorFrameHook`]s.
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
        nativeview_compositor::bump_plugin_epoch(&mut self.plugin_epochs, id);
    }

    /// Returns the monotonic plugin cache invalidation epoch for `id`.
    #[inline]
    pub fn plugin_epoch_of(&self, id: NodeId) -> u64 {
        nativeview_compositor::resolve_plugin_epoch(&self.plugin_epochs, self.base_plugin_epoch, id)
    }

    /// Renders the retained [`CompositorScene`] (without plugin dispatch) onto a one-shot Skia
    /// CPU raster surface sized like `buffer` and reads it back into `buffer`.
    pub fn rasterize(&self, buffer: &mut PixelBuffer, clear_color: ColorRgba) {
        retained::rasterize_onto(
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
        retained::rasterize_onto(
            &self.scene,
            &self.text_engine,
            self.viewport.scale_factor,
            buffer,
            clear_color,
            Some((store, &self.table_registry)),
        );
    }
}
