//! Terminal cell-grid rendering backend (`TuiBackend`) over [`LaidOutScene`] and
//! [`CompositorScene`].
//!
//! Renders any [`NodeStore`] scene into a fixed-size `Copy` double-buffered [`CellBuffer`] using a
//! cell [`ReplaySink`](nativeview_compositor::ReplaySink) and cell [`CellTextMeasurer`] that share
//! one zero-allocation line breaker ([`for_each_cell_line`]), then emits minimal ANSI sequences via
//! [`AnsiFlusher`].

#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::{ColorRgba, EventBatchBuf, FocusMove, NodeId, SurfaceId};
use nativeview_compositor::{
    replay_scene_into, CompositorFrameHook, CompositorFrameHookList, CompositorScene,
    FrameCommitHooks, NoPlugins, SceneDirtyKind, SceneSyncEnv, SyncCommitParams,
};
use nativeview_engine::{BackendApplyStats, BackendError, LayoutRect, StoreBackend, Viewport};
use nativeview_layout::{FocusTraverseFlags, LaidOutScene, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_tables::FocusModality;
use nativeview_store::{ChangeSet, NodeStore};

pub mod cell;
pub mod color;
pub mod flush;
pub mod paint;
pub mod text;
pub mod units;

pub use cell::{
    Cell, CellAttrs, CellBuffer, CellDiffIter, CellFlags, CellGrid, CellUpdate, GlyphRef,
    GraphemeArena, UriTable, INLINE_GLYPH_MAX_BYTES,
};
pub use color::{
    ansi16_to_rgb, apply_opacity, blend_over, rgb_to_ansi16, rgb_to_xterm256, xterm256_to_rgb,
    ColorDepth, TermColor,
};
pub use flush::{AnsiFlusher, CursorShape, HardwareCursor};
pub use paint::{stroke_box_border, BorderGlyphs, CellReplaySink};
pub use text::{for_each_cell_line, grapheme_width, str_display_width, CellLine, CellTextMeasurer, WrapOptions};
pub use units::{CellMetrics, CellRect, DEFAULT_CELL_HEIGHT, DEFAULT_CELL_WIDTH};

/// Retained terminal rendering backend wrapping [`LaidOutScene`] and [`CompositorScene`].
pub struct TuiBackend<L: StoreLayoutEngine = TaffyStoreLayout> {
    layout_scene: LaidOutScene<L>,
    compositor: CompositorScene,
    frame_hooks: CompositorFrameHookList,
    buffer: CellBuffer,
    flusher: AnsiFlusher,
    metrics: CellMetrics,
    mode_2027: bool,
    cols: u16,
    rows: u16,
    viewport: Viewport,
    viewport_dirty: bool,
    focused_node: Option<NodeId>,
    last_caret: Option<(u16, u16)>,
    last_dirty_kind: SceneDirtyKind,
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
        let mut layout_scene = LaidOutScene::with_text_measurer(layout, measurer);
        let viewport = metrics.viewport_for_cells(cols, rows);
        layout_scene.set_viewport(viewport);
        Self {
            layout_scene,
            compositor: CompositorScene::new(),
            frame_hooks: CompositorFrameHookList::default(),
            buffer: CellBuffer::new(cols, rows),
            flusher: AnsiFlusher::new(ColorDepth::TrueColor),
            metrics,
            mode_2027,
            cols,
            rows,
            viewport,
            viewport_dirty: true,
            focused_node: None,
            last_caret: None,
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
    }

    /// Updates [`CellMetrics`] (e.g. from `CSI 16 t` or `TIOCGWINSZ`) and refreshes the text
    /// measurer and logical-point viewport.
    pub fn set_cell_metrics(&mut self, metrics: CellMetrics) {
        self.metrics = metrics;
        self.layout_scene
            .set_text_measurer(Arc::new(CellTextMeasurer::new(metrics, self.mode_2027)));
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
        self.layout_scene
            .set_text_measurer(Arc::new(CellTextMeasurer::new(self.metrics, enabled)));
        self.viewport_dirty = true;
        self.buffer.mark_full_redraw();
    }

    /// Sets the target terminal [`ColorDepth`] for [`AnsiFlusher`].
    #[inline]
    pub fn set_color_depth(&mut self, depth: ColorDepth) {
        self.flusher.set_color_depth(depth);
        self.buffer.mark_full_redraw();
    }

    /// Configures DEC mode 2026 synchronized output framing on [`AnsiFlusher`].
    #[inline]
    pub fn set_sync_output(&mut self, enabled: bool) {
        self.flusher.set_sync_output(enabled);
    }

    /// Sets the terminal canvas background color used for alpha-blending translucent paints.
    #[inline]
    pub fn set_default_bg(&mut self, bg: ColorRgba) {
        self.buffer.curr_mut().set_default_bg(bg);
    }

    /// Installs a renderer-neutral [`CompositorFrameHook`] on this backend.
    pub fn register_frame_hook<H: CompositorFrameHook>(&mut self, hook: H) -> &mut Self {
        hook.register_tables();
        self.frame_hooks.register(hook);
        self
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

    /// Computes the desired [`HardwareCursor`] for the current frame from the last painted caret
    /// or the currently focused node's top-left cell.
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

    /// Replays the retained [`CompositorScene`] into `buffer.curr` with zero heap allocations.
    pub fn paint(&mut self) {
        self.buffer.curr_mut().clear();
        let mut sink = CellReplaySink::new(self.buffer.curr_mut(), self.metrics, self.mode_2027);
        replay_scene_into(&self.compositor, &mut sink);
        self.last_caret = sink.last_caret();
    }

    /// Flushes the cell diff and optional hardware cursor into `out`, then swaps and clears the
    /// double buffer in place (zero heap allocations once warm).
    pub fn flush(&mut self, cursor: Option<HardwareCursor>, out: &mut Vec<u8>) -> usize {
        let dirty = self.flusher.flush(&self.buffer, cursor, out);
        self.buffer.finish_frame();
        dirty
    }

    /// Flushes the cell diff into `out` while retaining `self.grid()` readable for inspection.
    pub fn flush_retaining_grid(
        &mut self,
        cursor: Option<HardwareCursor>,
        out: &mut Vec<u8>,
    ) -> usize {
        let dirty = self.flusher.flush(&self.buffer, cursor, out);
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
            plugins: &NoPlugins,
            plugin_epochs: &[],
            base_plugin_epoch: 0,
        };
        let _ = self
            .compositor
            .update_scroll(&env, scroll_id, clamped_x, clamped_y);
        self.paint();
        true
    }

    /// Traverses keyboard focus (`Tab` / `Shift+Tab`), updates focus state rules and compositor
    /// focus rings, scrolls the newly focused node into view, and repaints.
    pub fn traverse_focus(&mut self, store: &NodeStore, direction: FocusMove) -> Option<NodeId> {
        let current = self.layout_scene.interaction_tracker().focused();
        let outcome = self.layout_scene.traverse_focus(
            store,
            current,
            direction,
            FocusTraverseFlags::SCROLL_INTO_VIEW,
        );
        let next = outcome.target;
        let _ = self
            .layout_scene
            .set_focus_in_store(store, next, FocusModality::Keyboard);
        self.focused_node = self.layout_scene.interaction_tracker().focused();

        let empty = ChangeSet::default();
        let env = SceneSyncEnv {
            store,
            layout_scene: &self.layout_scene,
            focused_node: self.focused_node,
            frame_hooks: &self.frame_hooks,
            plugins: &NoPlugins,
            plugin_epochs: &[],
            base_plugin_epoch: 0,
        };
        let params = SyncCommitParams {
            changes: &empty,
            viewport: self.viewport,
            viewport_dirty: true,
            layout_ran: true,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        };
        self.last_dirty_kind = self.compositor.sync_commit(&env, params, None);
        self.paint();
        self.focused_node
    }

    /// Sets explicit focus on `target` (e.g. on mouse press), syncing state rules and repainting.
    pub fn set_focus(
        &mut self,
        store: &NodeStore,
        target: Option<NodeId>,
        modality: FocusModality,
    ) {
        let _ = self.layout_scene.set_focus_in_store(store, target, modality);
        self.focused_node = self.layout_scene.interaction_tracker().focused();
        let empty = ChangeSet::default();
        let env = SceneSyncEnv {
            store,
            layout_scene: &self.layout_scene,
            focused_node: self.focused_node,
            frame_hooks: &self.frame_hooks,
            plugins: &NoPlugins,
            plugin_epochs: &[],
            base_plugin_epoch: 0,
        };
        let params = SyncCommitParams {
            changes: &empty,
            viewport: self.viewport,
            viewport_dirty: true,
            layout_ran: false,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        };
        self.last_dirty_kind = self.compositor.sync_commit(&env, params, None);
        self.paint();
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
        let outcome = self.layout_scene.commit_frame_with(
            store,
            changes,
            &mut FrameCommitHooks(&mut self.frame_hooks),
        );
        self.focused_node = self.layout_scene.interaction_tracker().focused();

        let env = SceneSyncEnv {
            store,
            layout_scene: &self.layout_scene,
            focused_node: self.focused_node,
            frame_hooks: &self.frame_hooks,
            plugins: &NoPlugins,
            plugin_epochs: &[],
            base_plugin_epoch: 0,
        };
        let params = SyncCommitParams {
            changes,
            viewport: self.viewport,
            viewport_dirty: self.viewport_dirty,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        };
        let dirty = self.compositor.sync_commit(&env, params, None);
        self.viewport_dirty = false;
        self.last_dirty_kind = dirty;

        if dirty != SceneDirtyKind::None || self.buffer.force_full() {
            self.paint();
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
        self.compositor.clear();
        self.layout_scene.reset();
        self.layout_scene.set_viewport(self.viewport);
        self.buffer.curr_mut().clear();
        self.buffer.mark_full_redraw();
        self.focused_node = None;
        self.last_caret = None;
        self.viewport_dirty = true;
        self.pending_events.clear();
    }
}
