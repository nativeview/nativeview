//! Terminal cell-grid rendering backend (`TuiBackend`) over [`LaidOutScene`] and
//! [`CompositorScene`].
//!
//! Renders any [`NodeStore`] scene into a fixed-size `Copy` double-buffered [`CellBuffer`] using a
//! cell [`ReplaySink`](nativeview_compositor::ReplaySink) and cell [`CellTextMeasurer`] that share
//! one zero-allocation line breaker ([`for_each_cell_line`]), then emits minimal ANSI sequences via
//! [`AnsiFlusher`].

#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::{ColorRgba, ColorScheme, EventBatchBuf, NodeId, SurfaceId};
use nativeview_compositor::{
    next_plugin_epoch, replay_scene_into, CompositorFrameHook, CompositorFrameHookList,
    CompositorScene, FrameCommitHooks, SceneDirtyKind, SceneSyncEnv, SyncCommitParams,
};
use nativeview_engine::{BackendApplyStats, BackendError, LayoutRect, StoreBackend, Viewport};
use nativeview_layout::{LaidOutScene, LeafMeasureHook, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_store::{ChangeSet, NodeStore, TableSlot};

pub mod cell;
pub mod color;
pub mod flush;
pub mod paint;
pub mod raster;
pub mod table_system;
pub mod terminal;
pub mod text;
pub mod units;

pub use cell::{
    Cell, CellAttrs, CellBuffer, CellDiffIter, CellFlags, CellGrid, CellUpdate, GlyphRef,
    GraphemeArena, UriTable, INLINE_GLYPH_MAX_BYTES,
};
pub use color::{
    ansi16_to_rgb, apply_opacity, blend_over, contrast_ratio, contrasting_ink,
    ensure_focus_contrast, ensure_min_contrast, muted_glyph_color, relative_luminance,
    rgb_to_ansi16, rgb_to_xterm256, rgba_to_color, scale_alpha, xterm256_to_rgb, ColorDepth,
    TermColor,
};
pub use flush::{AnsiFlusher, CursorShape, HardwareCursor};
pub use nativeview_layout::{
    A11yEditOp, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
};
pub use paint::{stroke_box_border, BorderGlyphs, CellReplaySink};
pub use raster::{
    demultiply_premul_rgba_in_place, demultiply_premul_rgba_into, NodeScratchPool, PixelBuffer,
    PixelPresenter, RasterCaps, RasterConfig, RasterFallback, RasterId, RasterProtocol,
    RasterStats,
};
pub use table_system::{
    block_on, default_control_watched_slots, interactive_watched_slots, is_node_rtl,
    paint_dropdown_trigger_chrome, paint_trigger_label, DropdownTriggerStyle, TriggerTextSlot,
    TuiMaskedSystemsIter, TuiPaintPhase, TuiPainter, TuiTableRegistry, TuiTableSystem,
    TuiTableSystemsIter,
};
pub use text::{
    for_each_cell_line, grapheme_width, measure_cell_metrics, measure_single_line_cols,
    str_display_width, truncate_to_display_cols, CellLine, CellTextMeasurer, WrapOptions,
};
pub use units::{
    CellMetrics, CellRect, SignedCellRect, DEFAULT_CELL_HEIGHT, DEFAULT_CELL_WIDTH,
};

/// Retained terminal rendering backend wrapping [`LaidOutScene`] and [`CompositorScene`].
pub struct TuiBackend<L: StoreLayoutEngine = TaffyStoreLayout> {
    pub(crate) layout_scene: LaidOutScene<L>,
    pub(crate) compositor: CompositorScene,
    pub(crate) frame_hooks: CompositorFrameHookList,
    pub(crate) table_registry: TuiTableRegistry,
    pub(crate) plugin_epochs: Vec<u64>,
    pub(crate) base_plugin_epoch: u64,
    plugin_base_epoch_dirty: bool,
    pub(crate) plugin_dirty_scratch: Vec<NodeId>,
    pub(crate) motion_scratch: Vec<NodeId>,
    pub(crate) motion_paint_scratch: Vec<NodeId>,
    pub(crate) text_measurer: Arc<CellTextMeasurer>,
    pub(crate) buffer: CellBuffer,
    flusher: AnsiFlusher,
    pub(crate) presenter: PixelPresenter,
    metrics: CellMetrics,
    mode_2027: bool,
    cols: u16,
    rows: u16,
    pub(crate) viewport: Viewport,
    viewport_dirty: bool,
    pub(crate) curr_painted: bool,
    pub(crate) focused_node: Option<NodeId>,
    last_caret: Option<(u16, u16)>,
    pub(crate) time_varying_nodes: Vec<NodeId>,
    pub(crate) time_varying_accum_s: f32,
    pub(crate) has_potential_time_varying_nodes: bool,
    pub(crate) time_varying_state_epoch: u64,
    pub(crate) last_dirty_kind: SceneDirtyKind,
    pending_events: EventBatchBuf,
}

impl TuiBackend<TaffyStoreLayout> {
    /// Creates a new [`TuiBackend`] using [`TaffyStoreLayout`] and default `8×16` cell metrics.
    pub fn new(cols: u16, rows: u16) -> Self {
        Self::with_layout(TaffyStoreLayout::new(), cols, rows, CellMetrics::default())
    }
}

impl<L: StoreLayoutEngine> TuiBackend<L> {
    /// Creates a new [`TuiBackend`] over `layout` with explicit cell grid dimensions and metrics.
    pub fn with_layout(layout: L, cols: u16, rows: u16, metrics: CellMetrics) -> Self {
        let mode_2027 = true;
        let measurer = Arc::new(CellTextMeasurer::new(metrics, mode_2027));
        let mut layout_scene = LaidOutScene::with_text_measurer(
            layout,
            Arc::clone(&measurer) as Arc<dyn nativeview_layout::TextMeasurer>,
        );
        let viewport = metrics.viewport_for_cells(cols, rows);
        layout_scene.set_viewport(viewport);
        Self {
            layout_scene,
            compositor: CompositorScene::new(),
            frame_hooks: CompositorFrameHookList::default(),
            table_registry: TuiTableRegistry::new(),
            plugin_epochs: Vec::new(),
            base_plugin_epoch: next_plugin_epoch(),
            plugin_base_epoch_dirty: false,
            plugin_dirty_scratch: Vec::new(),
            motion_scratch: Vec::new(),
            motion_paint_scratch: Vec::new(),
            text_measurer: measurer,
            buffer: CellBuffer::new(cols, rows),
            flusher: AnsiFlusher::new(ColorDepth::TrueColor),
            presenter: PixelPresenter::default(),
            metrics,
            mode_2027,
            cols,
            rows,
            viewport,
            viewport_dirty: true,
            curr_painted: false,
            focused_node: None,
            last_caret: None,
            time_varying_nodes: Vec::new(),
            time_varying_accum_s: 0.0,
            has_potential_time_varying_nodes: false,
            time_varying_state_epoch: 0,
            last_dirty_kind: SceneDirtyKind::LayoutOrTree,
            pending_events: EventBatchBuf::new(),
        }
    }

    /// Active terminal width in columns.
    #[inline]
    pub const fn cols(&self) -> u16 {
        self.cols
    }

    /// Active terminal height in rows.
    #[inline]
    pub const fn rows(&self) -> u16 {
        self.rows
    }

    /// Active [`CellMetrics`].
    #[inline]
    pub const fn metrics(&self) -> CellMetrics {
        self.metrics
    }

    /// Active logical-point [`Viewport`].
    #[inline]
    pub const fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Resizes the terminal cell grid and updates the logical-point viewport.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        if self.cols == cols && self.rows == rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        self.buffer.resize(cols, rows);
        let vp = self.metrics.viewport_for_cells(cols, rows);
        self.viewport = vp;
        self.layout_scene.set_viewport(vp);
        self.viewport_dirty = true;
        self.curr_painted = false;
    }

    /// Updates [`CellMetrics`] (e.g. from `CSI 16 t` or `TIOCGWINSZ`) and refreshes the text
    /// measurer and logical-point viewport.
    pub fn set_cell_metrics(&mut self, metrics: CellMetrics) {
        self.metrics = metrics;
        let measurer = Arc::new(CellTextMeasurer::new(metrics, self.mode_2027));
        self.text_measurer = Arc::clone(&measurer);
        self.layout_scene.set_text_measurer(measurer);
        let vp = metrics.viewport_for_cells(self.cols, self.rows);
        self.viewport = vp;
        self.layout_scene.set_viewport(vp);
        self.viewport_dirty = true;
        self.buffer.mark_full_redraw();
    }

    /// Enables or disables DEC mode 2027 grapheme width rules.
    pub fn set_mode_2027(&mut self, enabled: bool) {
        if self.mode_2027 == enabled {
            return;
        }
        self.mode_2027 = enabled;
        let measurer = Arc::new(CellTextMeasurer::new(self.metrics, enabled));
        self.text_measurer = Arc::clone(&measurer);
        self.layout_scene.set_text_measurer(measurer);
        self.viewport_dirty = true;
        self.buffer.mark_full_redraw();
    }

    /// Sets the target terminal [`ColorDepth`] for [`AnsiFlusher`], downgrading Kitty/iTerm2
    /// raster protocols to pure-Unicode blocks when `depth != ColorDepth::TrueColor`.
    #[inline]
    pub fn set_color_depth(&mut self, depth: ColorDepth) {
        self.flusher.set_color_depth(depth);
        if depth != ColorDepth::TrueColor
            && matches!(
                self.presenter.protocol(),
                RasterProtocol::KittyShm | RasterProtocol::KittyDirect | RasterProtocol::Iterm2
            )
        {
            self.presenter
                .set_protocol(RasterProtocol::Unicode(self.presenter.fallback()));
            self.curr_painted = false;
        }
        self.buffer.mark_full_redraw();
    }

    /// Configures DEC mode 2026 synchronized output framing on [`AnsiFlusher`].
    #[inline]
    pub fn set_sync_output(&mut self, enabled: bool) {
        self.flusher.set_sync_output(enabled);
    }

    /// Sets the terminal canvas background color on both front and back buffers used for
    /// alpha-blending translucent paints.
    #[inline]
    pub fn set_default_bg(&mut self, bg: ColorRgba) {
        self.buffer.set_default_bg(bg);
    }

    /// Returns the currently active `@media` environment (`MediaEnv`).
    #[inline]
    pub fn media_env(&self) -> nativeview_tables::media::MediaEnv {
        self.layout_scene.media_env()
    }

    /// Updates the active `@media` environment (e.g. `dark_mode` for `prefers-color-scheme`) and
    /// invalidates compositor chunks and plugins when changed so the next commit repaints live.
    pub fn set_media_env(&mut self, env: nativeview_tables::media::MediaEnv) -> bool {
        if !self.layout_scene.set_media_env(env) {
            return false;
        }
        self.viewport_dirty = true;
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = true;
        self.curr_painted = false;
        self.buffer.mark_full_redraw();
        true
    }

    /// Updates `MediaEnv::dark_mode` from a terminal [`ColorScheme`] (`Dark` / `Light`), returning
    /// `true` when the polarity changed.
    pub fn set_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        let mut env = self.layout_scene.media_env();
        env.dark_mode = scheme.is_dark();
        self.set_media_env(env)
    }

    /// Installs a renderer-neutral [`CompositorFrameHook`] on this backend.
    pub fn register_frame_hook<H: CompositorFrameHook>(&mut self, hook: H) -> &mut Self {
        hook.register_tables();
        self.frame_hooks.register(hook);
        self
    }

    /// Registers a [`TuiTableSystem`] plugin on this backend's [`TuiTableRegistry`].
    pub fn register_table_system<S: TuiTableSystem>(&mut self, system: S) -> &mut Self {
        self.table_registry.register(system);
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = true;
        self
    }

    /// Registers a [`LeafMeasureHook`] on this backend's layout scene for `slot`.
    pub fn register_measure_hook(
        &mut self,
        slot: TableSlot,
        hook: Arc<dyn LeafMeasureHook>,
    ) -> &mut Self {
        self.layout_scene.register_measure_hook(slot, hook);
        self
    }

    /// Returns the registered [`TuiTableRegistry`].
    #[inline]
    pub fn table_registry(&self) -> &TuiTableRegistry {
        &self.table_registry
    }

    /// Returns mutable access to [`TuiTableRegistry`] and invalidates cached plugin epochs.
    #[inline]
    pub fn table_registry_mut(&mut self) -> &mut TuiTableRegistry {
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = true;
        &mut self.table_registry
    }

    #[inline]
    pub(crate) fn bump_plugin_epoch(&mut self, node: NodeId) {
        let idx = node.index();
        if idx >= self.plugin_epochs.len() {
            self.plugin_epochs.resize(idx + 1, 0);
        }
        self.plugin_epochs[idx] = next_plugin_epoch();
    }

    /// Returns the underlying [`LaidOutScene`].
    #[inline]
    pub fn scene(&self) -> &LaidOutScene<L> {
        &self.layout_scene
    }

    /// Returns mutable access to the underlying [`LaidOutScene`].
    #[inline]
    pub fn scene_mut(&mut self) -> &mut LaidOutScene<L> {
        &mut self.layout_scene
    }

    /// Returns the retained [`CompositorScene`].
    #[inline]
    pub fn compositor(&self) -> &CompositorScene {
        &self.compositor
    }

    /// Returns the currently painted [`CellGrid`].
    #[inline]
    pub fn grid(&self) -> &CellGrid {
        self.buffer.curr()
    }

    /// Returns the underlying double-buffered [`CellBuffer`].
    #[inline]
    pub fn buffer(&self) -> &CellBuffer {
        &self.buffer
    }

    /// Returns the mutable [`AnsiFlusher`].
    #[inline]
    pub fn flusher_mut(&mut self) -> &mut AnsiFlusher {
        &mut self.flusher
    }

    /// Returns the dirty tier produced by the latest commit.
    #[inline]
    pub const fn last_dirty_kind(&self) -> SceneDirtyKind {
        self.last_dirty_kind
    }

    /// Returns the currently focused node, if any.
    #[inline]
    pub const fn focused_node(&self) -> Option<NodeId> {
        self.focused_node
    }

    /// Returns the last painted caret cell position (`(col, row)`), if any.
    #[inline]
    pub const fn last_caret(&self) -> Option<(u16, u16)> {
        self.last_caret
    }

    /// Computes the desired [`HardwareCursor`] for the current frame from the last painted text
    /// caret (`FillSnappedRect`), returning `None` when no caret is active so non-text focus rings
    /// stay unobstructed.
    pub fn hardware_cursor(&self) -> Option<HardwareCursor> {
        if let Some((col, row)) = self.last_caret {
            return Some(HardwareCursor {
                col: col.min(self.cols.saturating_sub(1)),
                row: row.min(self.rows.saturating_sub(1)),
                visible: true,
                shape: CursorShape::Bar,
            });
        }
        None
    }

    /// Replays the retained [`CompositorScene`] into `buffer.curr` without plugin dispatch.
    pub fn paint(&mut self) {
        self.buffer.curr_mut().clear();
        let mut sink = CellReplaySink::new(self.buffer.curr_mut(), self.metrics, self.mode_2027);
        replay_scene_into(&self.compositor, &mut sink);
        self.last_caret = sink.last_caret();
        self.curr_painted = true;
    }

    /// Replays the retained [`CompositorScene`] into `buffer.curr` with [`TuiTableSystem`] plugin
    /// dispatch over `store` (zero heap allocations once warm).
    pub fn paint_with_store(&mut self, store: &NodeStore) {
        self.buffer.curr_mut().clear();
        self.presenter.begin_frame();
        let mut sink = CellReplaySink::with_plugins_and_presenter(
            self.buffer.curr_mut(),
            self.metrics,
            self.mode_2027,
            store,
            &self.table_registry,
            self.focused_node,
            self.layout_scene.interaction_tracker(),
            Some(&mut self.presenter),
        );
        replay_scene_into(&self.compositor, &mut sink);
        self.last_caret = sink.last_caret();
        self.curr_painted = true;
    }

    /// Paints into `buffer.curr` via [`Self::paint_with_store`] only when `buffer.curr` has not
    /// already been painted since the last [`Self::flush`], avoiding double painting per frame.
    #[inline]
    pub fn ensure_painted_with_store(&mut self, store: &NodeStore) {
        if !self.curr_painted {
            self.paint_with_store(store);
        }
    }

    /// Flushes the cell diff and optional hardware cursor into `out`, then swaps and clears the
    /// double buffer in place (zero heap allocations once warm).
    pub fn flush(&mut self, cursor: Option<HardwareCursor>, out: &mut Vec<u8>) -> usize {
        let dirty = self
            .flusher
            .flush_with_rasters(&self.buffer, cursor, Some(&mut self.presenter), out);
        self.buffer.finish_frame();
        self.curr_painted = false;
        dirty
    }

    /// Flushes the cell diff into `out` while retaining `self.grid()` readable for inspection.
    pub fn flush_retaining_grid(
        &mut self,
        cursor: Option<HardwareCursor>,
        out: &mut Vec<u8>,
    ) -> usize {
        let dirty = self
            .flusher
            .flush_with_rasters(&self.buffer, cursor, Some(&mut self.presenter), out);
        self.buffer.commit_present();
        dirty
    }

    /// Renders the currently painted cell grid as plain UTF-8 text (for `--screenshot` and text
    /// goldens).
    pub fn snapshot_text(&self) -> String {
        self.buffer.curr().to_plain_text()
    }

    /// Hit-tests terminal cell `(col, row)` at its logical-point center.
    pub fn hit_test_cell(&self, store: &NodeStore, col: u16, row: u16) -> Option<NodeId> {
        let (x, y) = self.metrics.cell_center_points(col, row);
        self.layout_scene.hit_test(store, x, y)
    }

    /// Scrolls `scroll_id` by `(dx, dy)` logical points, syncs the compositor scroll offset, and
    /// repaints the cell grid when the offset moved.
    pub fn scroll_by(&mut self, store: &NodeStore, scroll_id: NodeId, dx: f32, dy: f32) -> bool {
        let (clamped_x, clamped_y, changed) =
            self.layout_scene.apply_scroll_delta(store, scroll_id, dx, dy);
        if !changed {
            return false;
        }
        let env = SceneSyncEnv {
            store,
            layout_scene: &self.layout_scene,
            focused_node: self.focused_node,
            frame_hooks: &self.frame_hooks,
            plugins: &self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
        };
        let _ = self
            .compositor
            .update_scroll(&env, scroll_id, clamped_x, clamped_y);
        self.paint_with_store(store);
        true
    }

}

impl<L: StoreLayoutEngine> StoreBackend for TuiBackend<L> {
    fn name(&self) -> &'static str {
        "tui"
    }

    fn set_viewport(&mut self, _surface_id: SurfaceId, viewport: Viewport) {
        let cols = (viewport.width / self.metrics.cell_width)
            .round()
            .clamp(1.0, f32::from(u16::MAX)) as u16;
        let rows = (viewport.height / self.metrics.cell_height)
            .round()
            .clamp(1.0, f32::from(u16::MAX)) as u16;
        if self.cols != cols || self.rows != rows {
            self.cols = cols;
            self.rows = rows;
            self.buffer.resize(cols, rows);
        }
        self.viewport = viewport;
        if self.layout_scene.set_viewport(viewport) {
            self.viewport_dirty = true;
        }
    }

    fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        let prev_focused = self.focused_node;
        let outcome = self.layout_scene.commit_frame_with(
            store,
            changes,
            &mut FrameCommitHooks(&mut self.frame_hooks),
        );
        self.focused_node = self.layout_scene.interaction_tracker().focused();
        if prev_focused != self.focused_node {
            self.table_registry.for_each_edit_handler(|h| {
                h.on_focus_changed(store, prev_focused, self.focused_node);
            });
            for id in [prev_focused, self.focused_node].into_iter().flatten() {
                self.bump_plugin_epoch(id);
            }
        }
        if let Some(fid) = self.focused_node {
            self.table_registry
                .for_each_edit_handler(|h| h.on_commit_sync(store, fid));
        }

        let mut plugin_dirty = std::mem::take(&mut self.plugin_dirty_scratch);
        plugin_dirty.clear();
        if !self.table_registry.is_empty() {
            for &removed in &changes.removed {
                self.table_registry.remove_node(removed);
            }
            for tc in changes.tables() {
                let slot = tc.slot;
                if let Some(sys) = self.table_registry.get(slot) {
                    sys.prepare_batch(store, &tc.nodes, &tc.detached);
                    for &nid in tc.nodes.iter().chain(tc.detached.iter()) {
                        self.bump_plugin_epoch(nid);
                        plugin_dirty.push(nid);
                    }
                }
                let watchers = self.table_registry.watchers_of(slot);
                if watchers != 0 {
                    for &nid in tc.nodes.iter().chain(tc.detached.iter()) {
                        if store.is_live(nid) && (store.node_tables(nid).raw() & watchers) != 0 {
                            self.bump_plugin_epoch(nid);
                            plugin_dirty.push(nid);
                        }
                    }
                }
            }
            let child_mask = self.table_registry.invalidates_on_children_mask();
            if child_mask != 0 {
                for &nid in &changes.children {
                    if store.is_live(nid) && (store.node_tables(nid).raw() & child_mask) != 0 {
                        self.bump_plugin_epoch(nid);
                        plugin_dirty.push(nid);
                    }
                }
            }
        }
        let base_changed = self.plugin_base_epoch_dirty;
        self.plugin_base_epoch_dirty = false;
        self.refresh_time_varying_nodes(store);

        let env = SceneSyncEnv {
            store,
            layout_scene: &self.layout_scene,
            focused_node: self.focused_node,
            frame_hooks: &self.frame_hooks,
            plugins: &self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
        };
        let params = SyncCommitParams {
            changes,
            viewport: self.viewport,
            viewport_dirty: self.viewport_dirty,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &plugin_dirty,
            plugin_base_epoch_changed: base_changed,
        };
        let dirty = self.compositor.sync_commit(&env, params, None);
        self.plugin_dirty_scratch = plugin_dirty;
        self.viewport_dirty = false;
        self.last_dirty_kind = dirty;

        if dirty != SceneDirtyKind::None || self.buffer.force_full() {
            self.paint_with_store(store);
        }

        let mutation_count = if dirty != SceneDirtyKind::None { 1 } else { 0 };
        Ok(BackendApplyStats {
            mutation_count,
            ..BackendApplyStats::default()
        })
    }

    fn drain_events(&mut self, out: &mut EventBatchBuf) {
        if !self.pending_events.is_empty() {
            for ev in self.pending_events.as_validated().iter() {
                out.push_validated(ev);
            }
            self.pending_events.clear();
        }
    }

    fn layout_of(&self, node_id: NodeId) -> Option<LayoutRect> {
        self.layout_scene.layout_of(node_id)
    }

    fn reset(&mut self) {
        self.frame_hooks.reset();
        self.table_registry.reset();
        self.plugin_epochs.clear();
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = false;
        self.compositor.clear();
        self.layout_scene.reset();
        self.layout_scene.set_viewport(self.viewport);
        self.buffer.curr_mut().clear();
        self.buffer.mark_full_redraw();
        self.presenter.reset();
        self.focused_node = None;
        self.last_caret = None;
        self.time_varying_nodes.clear();
        self.time_varying_accum_s = 0.0;
        self.has_potential_time_varying_nodes = false;
        self.time_varying_state_epoch = 0;
        self.flusher.reset_cursor_state();
        self.viewport_dirty = true;
        self.curr_painted = false;
        self.pending_events.clear();
    }
}
