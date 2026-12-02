//! Cross-platform Skia [`StoreBackend`] targeting macOS, Windows, Linux, iOS, and Android.
//!
//! Consumes `(&NodeStore, &ChangeSet)` directly with zero copies, computes layout via any
//! [`StoreLayoutEngine`] (defaulting to [`TaffyStoreLayout`]), maintains a local-space retained
//! [`CompositorScene`] with flat `Copy` property trees, draws exclusively through the Skia API
//! (CPU raster surface, plus optional GPU `skia-metal` / `skia-vulkan` / `skia-d3d`), and
//! dispatches optional capability modules (`nve-svg-skia`, `nve-canvas-skia`, 3P plugins) through
//! [`SkiaTableRegistry`] with zero compile-time module dependencies.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod display_list;
pub mod font;
pub mod frame_hook;
pub mod gpu;
mod hit_test;
pub use nve_resources::image as image_cache;
mod paint_op;
mod pixel_buffer;
pub mod retained;
mod scroll;
mod scroll_physics;
pub mod table_system;
pub mod text;
mod text_cache;
mod text_input;
pub mod text_paragraph;

#[cfg(test)] mod tests;
#[cfg(test)] mod text_bidi_tests;
#[cfg(test)] mod text_tests;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use nve_abi::{ColorRgba, EventBatchBuf, NodeId, SurfaceId};
use nve_backend_headless::HeadlessBackend;
use nve_engine::{BackendApplyStats, BackendError, LayoutRect, StoreBackend, Viewport};
use nve_layout::{StoreLayoutEngine, TaffyStoreLayout, TextMeasurer};
use nve_store::{ChangeSet, NodeStore};

pub use nve_engine::InteractionTracker;

static NEXT_PLUGIN_EPOCH: AtomicU64 = AtomicU64::new(1);

/// Monotonic non-zero `u64` allocator that skips the `0` empty-slot sentinel on wrap-around.
#[inline]
pub(crate) fn next_nonzero_u64(counter: &AtomicU64) -> u64 {
    let mut cur = counter.load(Ordering::Relaxed);
    loop {
        let val = if cur == 0 { 1 } else { cur };
        let next = val.wrapping_add(1).max(1);
        match counter.compare_exchange_weak(cur, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return val,
            Err(actual) => cur = actual,
        }
    }
}

#[inline]
pub(crate) fn next_plugin_epoch() -> u64 {
    next_nonzero_u64(&NEXT_PLUGIN_EPOCH)
}


pub use nve_engine::editing::TextFocusState;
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
pub use gpu::{
    CpuSkiaSurface, GpuSurface, GpuSurfaceBackend, RendererCacheStats, SkiaCanvasRenderer,
};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
pub use gpu::{GaneshPresenter, NativeSwapchain};
pub use image_cache::{
    compute_decode_bucket, compute_image_placement, compute_image_placement_scaled,
    compute_scaled_dimensions, decode_encoded_bytes_scaled, decode_image_uri,
    decode_image_uri_scaled, decode_png, decode_png_scaled, encode_rgb_png, encode_rgba_png,
    peek_image_dimensions,
    peek_png_dimensions, quantize_decode_bucket, DecodeGeneration, DecodeMode, DecodedImage,
    ImageCache, ImageDecodeError, ImageDrawPlacement, ImageKeyHash, ImageLookup, ImageSlot,
    ImageSlotHandle, IMAGE_DECODE_BUCKETS,
};
pub use nve_tables::interaction::{CursorKind, FocusModality, InteractionState, StateStyleRule};
pub use nve_tables::layout_ext::{
    compute_sticky_offset, GridItemPlacement, GridLayout, GridLine, GridSingleTrack, GridTrack,
    GridTrackPlacement, GridTrackUnit, LayoutDirection, LayoutExt, LogicalInlineEdges,
    PositionInsets, PositionMode,
};
pub use nve_tables::paint::{
    lerp_color_premul, sample_gradient_stops, BackgroundFill, GradientStop, LinearGradient,
    RadialGradient,
};
pub use nve_tables::snapshots::{LayoutSnapshot, VisualSnapshot};
pub use nve_tables::tables::{BoxShadow, Display};
pub use nve_tables::transform::Transform2D;
pub use nve_tables::{RowPatch, StylePatchExt};
pub use paint_op::{DisplayList, PaintOp};
pub use pixel_buffer::PixelBuffer;
pub use retained::{CompositorScene, SceneDirtyKind, SceneSyncStats, SkiaStackingStyleSource};
pub use skia_safe::Canvas as SkiaCanvas;
pub use table_system::{
    retained_picture_bytes, ExternalTextureBinding, FramePaintLayers, PaintLayer, PluginCanvas,
    SkiaTableRegistry, SkiaTableSystem,
};
pub use text::{parse_font_weight, CosmicTextEngine, TextAlign, DEFAULT_FONT_WEIGHT};
pub use nve_engine::editing::{
    clamp_grapheme_boundary, grapheme_boundaries, grapheme_count, is_grapheme_boundary,
    next_grapheme_boundary, normalize_line_endings, paragraph_bounds_at, prev_grapheme_boundary,
    word_bounds_at, ShapedLineLayout, VisualGraphemeCluster,
};

pub(crate) const MAX_HIT_TEST_DEPTH: usize = 256;
pub const FOCUS_RING_COLOR: ColorRgba = ColorRgba::rgb(56, 189, 248);
pub const FOCUS_SELECTION_COLOR: ColorRgba = ColorRgba::rgba(56, 189, 248, 88);
pub const IME_PREEDIT_UNDERLINE_COLOR: ColorRgba = ColorRgba::rgb(56, 189, 248);
pub const SCROLLBAR_THUMB_COLOR: ColorRgba = ColorRgba::rgba(148, 163, 184, 150);


pub struct SkiaBackend<L: StoreLayoutEngine = TaffyStoreLayout> {
    pub(crate) layout_tree: HeadlessBackend<L>,
    pub(crate) display_list: DisplayList,
    pub(crate) scene: CompositorScene,
    pub(crate) viewport: Viewport,
    pub(crate) viewport_dirty: bool,
    pub(crate) text_engine: Arc<CosmicTextEngine>,
    pub(crate) focus: TextFocusState,
    pub(crate) frame_hooks: SkiaFrameHooks,
    pub(crate) table_registry: SkiaTableRegistry,
    pub(crate) table_events: EventBatchBuf,
    pub(crate) plugin_epochs: Vec<u64>,
    pub(crate) base_plugin_epoch: u64,
    pub(crate) plugin_base_epoch_dirty: bool,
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
        Self {
            layout_tree,
            display_list: DisplayList::default(),
            scene: CompositorScene::new(),
            viewport: Viewport::default(),
            viewport_dirty: true,
            text_engine,
            focus: TextFocusState::default(),
            frame_hooks: SkiaFrameHooks::default(),
            table_registry: SkiaTableRegistry::new(),
            table_events: EventBatchBuf::new(),
            plugin_epochs: Vec::new(),
            base_plugin_epoch: next_plugin_epoch(),
            plugin_base_epoch_dirty: false,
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
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = true;
        self
    }

    #[inline] pub fn table_registry(&self) -> &SkiaTableRegistry { &self.table_registry }
    #[inline] pub fn table_registry_mut(&mut self) -> &mut SkiaTableRegistry { self.base_plugin_epoch = next_plugin_epoch(); self.plugin_base_epoch_dirty = true; &mut self.table_registry }
    #[inline] pub fn external_frames(&self) -> &Arc<nve_resources::external_frame::ExternalFrameRegistry> { self.table_registry.external_frames() }
    #[inline] pub fn register_external_frame_source(&self, source: Arc<dyn nve_resources::external_frame::ExternalFrameSource>) -> nve_resources::external_frame::ExternalSourceHandle { self.table_registry.register_external_frame_source(source) }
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
            focus: self.focus,
            frame_hooks: self.frame_hooks,
            table_registry: self.table_registry,
            table_events: self.table_events,
            plugin_epochs: self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
            plugin_base_epoch_dirty: self.plugin_base_epoch_dirty,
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
    pub fn set_media_env(&mut self, env: nve_tables::media::MediaEnv) -> bool {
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
    /// overrides and `InputKind::Hidden`).
    #[inline]
    pub fn is_node_display_none_effective(&self, store: &NodeStore, id: NodeId) -> bool {
        display_list::is_node_display_none_effective(store, &self.layout_tree, id)
    }

    /// Returns `true` if `id` itself is effectively `display: contents` (including `StateRules`
    /// overrides) and is neither root nor `InputKind::Hidden`.
    #[inline]
    pub fn is_node_display_contents_effective(&self, store: &NodeStore, id: NodeId) -> bool {
        display_list::is_node_display_contents_effective(store, &self.layout_tree, id)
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
        ro: nve_layout::ResolvedOverlay,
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
        if !self.table_registry.iter().is_empty() {
            for &id in changes.created.iter().chain(changes.removed.iter()) {
                self.bump_plugin_epoch(id);
                plugin_dirty.push(id);
            }
            for &id in &changes.removed {
                self.table_registry.remove_node(id);
            }
            let slots_len = self.table_registry.iter().len();
            let total_res_changed =
                changes.resources_defined.len() + changes.resources_released.len();
            let changed_res_set = (total_res_changed > 4).then(|| {
                let mut set = std::collections::HashSet::with_capacity_and_hasher(
                    total_res_changed,
                    nve_store::lru::FastBuildHasher,
                );
                set.extend(changes.resources_defined.iter().copied());
                set.extend(changes.resources_released.iter().copied());
                set
            });
            for i in 0..slots_len {
                let slot = self.table_registry.iter()[i].slot();
                if let Some(tc) = changes.table(slot) {
                    for &id in tc.nodes.iter().chain(tc.detached.iter()) {
                        self.bump_plugin_epoch(id);
                        plugin_dirty.push(id);
                    }
                    for &id in &tc.detached {
                        self.table_registry.iter()[i].remove_node(id);
                    }
                }
                if total_res_changed > 0 {
                    self.bump_plugin_nodes_referencing_changed_resources(
                        store,
                        slot,
                        changes,
                        changed_res_set.as_ref(),
                        &mut plugin_dirty,
                    );
                }
            }
            for tc in changes.tables() {
                for i in 0..slots_len {
                    let (own, watch) = { let s = &self.table_registry.iter()[i]; (s.slot(), s.slot() != tc.slot && s.watches_slot(tc.slot)) };
                    if watch {
                        for &id in tc.nodes.iter().chain(tc.detached.iter()) {
                            if store.is_live(id) && store.has_slot(id, own) { self.bump_plugin_epoch(id); plugin_dirty.push(id); }
                        }
                    }
                }
            }
            for i in 0..slots_len {
                let (own, watch) = { let s = &self.table_registry.iter()[i]; (s.slot(), !changes.children.is_empty() && s.invalidates_on_children()) };
                if watch {
                    for &id in &changes.children {
                        if store.is_live(id) && store.has_slot(id, own) { self.bump_plugin_epoch(id); plugin_dirty.push(id); }
                    }
                }
            }
        }
        for cmd in &changes.commands {
            self.bump_plugin_epoch(cmd.node);
            plugin_dirty.push(cmd.node);
            let _ = self.table_registry.dispatch_command(
                store,
                cmd.node,
                cmd.table,
                cmd.op,
                changes.command_payload(cmd),
                &mut self.table_events,
            );
        }
        let base_dirty = std::mem::replace(&mut self.plugin_base_epoch_dirty, false);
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
        stats.mount_us = t_mount.elapsed().as_micros() as u64;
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
        self.focus = TextFocusState::default();
        self.frame_hooks.reset();
        self.table_registry.reset();
        self.table_events.clear();
        self.plugin_epochs.clear();
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = false;
    }
}
