//! Terminal cell-grid rendering backend (`TuiBackend`) over [`LaidOutScene`] and
//! [`CompositorScene`].
//!
//! `nativeview-backend-tui` implements [`StoreBackend`](nativeview_engine::StoreBackend) directly
//! over `nativeview-layout` and `nativeview-compositor`, paints into a fixed-size `Copy`
//! double-buffered [`CellBuffer`] via [`CellReplaySink`] and [`CellTextMeasurer`] sharing one
//! zero-allocation line breaker ([`for_each_cell_line`]), and emits minimal ANSI escape sequences
//! into a reused `Vec<u8>` via [`AnsiFlusher`].
//!
//! ## Core Types
//!
//! - [`TuiBackend`]: `StoreBackend` over `LaidOutScene` + `CompositorScene` with cell-grid
//!   painting, focus traversal (`traverse_focus`), scroll updates (`scroll_by`), hit testing
//!   (`hit_test_cell`), ANSI flushing (`flush`), and plain-text grid snapshots (`snapshot_text`).
//! - [`CellMetrics`], [`CellRect`]: logical-point to terminal-cell mapping (default `8×16` points
//!   per cell) with cumulative edge snapping and non-zero border clamping.
//! - [`CellTextMeasurer`], [`for_each_cell_line`]: cell-grid text measurement sharing one
//!   line-breaking pass with [`CellReplaySink`].
//! - [`CellReplaySink`], [`BorderGlyphs`]: cell-grid `ReplaySink` handling filled rectangles,
//!   box-drawing borders, opacity blending, clip stacks, focus outlines, scrollbars, and text.
//! - [`Cell`], [`CellAttrs`], [`CellFlags`], [`CellGrid`], [`CellBuffer`]: fixed-size `Copy` cell
//!   grid with an inline grapheme fast path (`<= 12` UTF-8 bytes) and per-frame grapheme arena.
//! - [`AnsiFlusher`], [`HardwareCursor`], [`CursorShape`], [`ColorDepth`], [`TermColor`]: diffing
//!   ANSI writer with DEC mode 2026 sync framing, color downgrade, and OSC 8 hyperlinks.
//! - [`PixelPresenter`], [`PixelBuffer`], [`RasterProtocol`], [`RasterFallback`], [`RasterCaps`]:
//!   multi-protocol RGBA8 presenter for Kitty `U=1` (`t=s` shm / `t=d,o=z` chunks), iTerm2
//!   `OSC 1337`, optional Sixel (`feature = "sixel"`), and Unicode block/braille fallbacks.
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_backend_tui::TuiBackend;
//! use nativeview_engine::StoreBackend;
//! use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
//! use nativeview_tables::tables::{Layout, TextContent, Visual};
//!
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//! {
//!     let mut tx = store.tx();
//!     tx.edit::<Layout>(NodeId::ROOT)
//!         .width(Length::points(160.0))
//!         .height(Length::points(64.0));
//!     tx.edit::<Visual>(NodeId::ROOT)
//!         .background(Rgba::rgb(20, 24, 32))
//!         .border_width(1.0)
//!         .border_color(Rgba::rgb(120, 140, 180))
//!         .border_radius(6.0);
//!     let mut label = tx.spawn();
//!     label
//!         .edit::<Layout>()
//!         .width(Length::points(112.0))
//!         .height(Length::points(16.0));
//!     label.edit::<TextContent>().text("Hello TUI");
//!     let label_id = label.id();
//!     tx.set_children(NodeId::ROOT, &[label_id]);
//!     tx.commit_into(&mut changes);
//! }
//!
//! let mut backend = TuiBackend::new(20, 4);
//! backend.commit(&store, &changes).expect("commit");
//! let text = backend.snapshot_text();
//! assert!(text.contains("Hello TUI"));
//! ```
//!
//! ## Feature Flags
//!
//! - `sixel`: enables Sixel raster encoding via `icy_sixel`.
//!
//! ## Standalone Shell (`hosts/tui-shell`)
//!
//! ```sh
//! cargo run -p nativeview-tui-shell -- --demo
//! cargo run -p nativeview-tui-shell -- --demo --width 78 --height 22 --screenshot -
//! cargo run -p nativeview-tui-shell -- --dylib path/to/app.dylib --ws ws://127.0.0.1:8089
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::{ColorRgba, ColorScheme, NodeId};
use nativeview_compositor::{
    next_plugin_epoch, replay_scene_into, CompositorFrameHook, CompositorFrameHookList,
    CompositorScene, SceneDirtyKind, SceneSyncEnv,
};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, LeafMeasureHook, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_store::{NodeStore, TableSlot};

pub mod cell;
pub mod color;
pub mod flush;
pub mod paint;
pub mod raster;
pub mod table_system;
pub mod terminal;
pub mod text;
pub mod units;

pub use nativeview_compositor::AppTickHooksCompositorHook;
pub use cell::{
    Cell, CellAttrs, CellBuffer, CellDiffIter, CellFlags, CellGrid, CellUpdate, GlyphRef,
    GraphemeArena, UriTable, INLINE_GLYPH_MAX_BYTES,
};
pub use color::{
    ansi16_to_rgb, apply_opacity, blend_over, contrast_ratio, contrasting_ink,
    ensure_focus_contrast, ensure_min_contrast, muted_glyph_color, relative_luminance,
    rgb_to_ansi16, rgb_to_xterm256, rgba_to_color, xterm256_to_rgb, ColorDepth, TermColor,
};
pub use flush::{
    AnsiFlusher, CursorShape, HardwareCursor, Osc94Indicator, ProgramResume, ProgramStatus,
    ProgramStatusKind, ProgramStatusState, ScreenMode, TerminalChrome,
};
use nativeview_compositor::RetainedTableRegistry;
pub use nativeview_compositor::{CompositorTableSystem, RetainedEditHost};
pub use nativeview_layout::{
    A11yEditOp, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
};
pub use paint::{stroke_box_border, BorderGlyphs, CellReplaySink};
pub use raster::{
    unpremultiply_rgba_in_place, unpremultiply_rgba_into, NodeScratchPool, PixelBuffer,
    PixelPresenter, PoolSlotLease, RasterCaps, RasterConfig, RasterFallback, RasterId,
    RasterProtocol, RasterStats, ScratchLease,
};
pub use table_system::{
    block_on, default_control_watched_slots, interactive_watched_slots, is_node_rtl,
    node_content_rect, paint_dropdown_trigger_chrome, paint_trigger_label, DropdownTriggerStyle,
    TriggerTextSlot, TuiMaskedSystemsIter, TuiPaintPhase, TuiPainter, TuiTableRegistry,
    TuiTableSystem, TuiTableSystemsIter,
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
    pub(crate) plugin_base_epoch_dirty: bool,
    pub(crate) plugin_dirty_scratch: Vec<NodeId>,
    pub(crate) motion_scratch: Vec<NodeId>,
    pub(crate) motion_paint_scratch: Vec<NodeId>,
    pub(crate) text_measurer: Arc<CellTextMeasurer>,
    pub(crate) buffer: CellBuffer,
    pub(crate) flusher: AnsiFlusher,
    pub(crate) presenter: PixelPresenter,
    pub(crate) metrics: CellMetrics,
    pub(crate) has_explicit_cell_pixels: bool,
    mode_2027: bool,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    pub(crate) term_rows: u16,
    pub(crate) viewport: Viewport,
    pub(crate) viewport_dirty: bool,
    pub(crate) auto_paint: bool,
    pub(crate) curr_painted: bool,
    pub(crate) focused_node: Option<NodeId>,
    pub(crate) last_caret: Option<(u16, u16)>,
    pub(crate) last_caret_color: Option<ColorRgba>,
    pub(crate) time_varying_nodes: Vec<NodeId>,
    pub(crate) time_varying_accum_s: f32,
    pub(crate) has_potential_time_varying_nodes: bool,
    pub(crate) time_varying_state_epoch: u64,
    pub(crate) last_dirty_kind: SceneDirtyKind,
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
        let (cols, rows) = terminal::tty::clamp_terminal_dims(cols, rows);
        let mode_2027 = true;
        let measurer = Arc::new(CellTextMeasurer::new(metrics, mode_2027));
        let mut layout_scene = LaidOutScene::with_text_measurer(
            layout,
            Arc::clone(&measurer) as Arc<dyn nativeview_layout::TextMeasurer>,
        );
        let viewport = metrics.viewport_for_cells(cols, rows);
        layout_scene.set_viewport(viewport);
        let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
        flusher.set_term_rows(rows);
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
            flusher,
            presenter: PixelPresenter::default(),
            metrics,
            has_explicit_cell_pixels: false,
            mode_2027,
            cols,
            rows,
            term_rows: rows,
            viewport,
            viewport_dirty: true,
            auto_paint: true,
            curr_painted: false,
            focused_node: None,
            last_caret: None,
            last_caret_color: None,
            time_varying_nodes: Vec::new(),
            time_varying_accum_s: 0.0,
            has_potential_time_varying_nodes: false,
            time_varying_state_epoch: 0,
            last_dirty_kind: SceneDirtyKind::LayoutOrTree,
        }
    }

    /// Controls whether [`nativeview_engine::StoreBackend::commit`] and
    /// [`Self::advance_animations`] paint `buffer.curr` eagerly (`true`, default) or mark
    /// `buffer.curr` dirty so callers can coalesce commits and animation steps into one
    /// [`Self::ensure_painted_with_store`] pass right before [`Self::flush`].
    #[inline]
    pub fn set_auto_paint(&mut self, enabled: bool) {
        self.auto_paint = enabled;
    }

    #[inline]
    pub(crate) fn with_compositor<R>(
        &mut self,
        store: &NodeStore,
        f: impl FnOnce(
            &mut CompositorScene,
            &SceneSyncEnv<'_, L, CompositorFrameHookList, RetainedTableRegistry<Arc<dyn TuiTableSystem>>>,
        ) -> R,
    ) -> R {
        let env = SceneSyncEnv {
            store,
            layout_scene: &self.layout_scene,
            focused_node: self.focused_node,
            frame_hooks: &self.frame_hooks,
            plugins: &*self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
        };
        f(&mut self.compositor, &env)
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
        self.resize_terminal(cols, rows);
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
        self.curr_painted = false;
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
        self.curr_painted = false;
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
        }
        self.curr_painted = false;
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
        self.curr_painted = false;
    }

    /// Configures cell metrics, color depth, synchronized output, Mode 2027, canvas background,
    /// and raster protocol from probed [`terminal::probe::TerminalCaps`] and [`terminal::tty::TerminalSize`].
    pub fn configure_from_caps(
        &mut self,
        caps: &terminal::probe::TerminalCaps,
        size: terminal::tty::TerminalSize,
    ) {
        let size = size.clamp_plausible();
        if let Some((w, h)) = caps.cell_pixels
            && terminal::metrics::derive_explicit_cell_metrics(w, h).is_some()
        {
            self.has_explicit_cell_pixels = true;
        }
        let metrics = caps.cell_metrics(size.cols, size.rows, size.pixel_width, size.pixel_height);
        if metrics != CellMetrics::default() {
            self.set_cell_metrics(metrics);
        }
        self.set_color_depth(caps.color_depth);
        self.set_sync_output(caps.sync_output);
        self.flusher.set_bce_supported(caps.bce_supported);
        self.set_mode_2027(caps.mode_2027);
        if let Some(bg) = caps.bg_color {
            self.set_default_bg(bg);
        }
        let mut raster_caps = RasterCaps::from_terminal_caps(caps);
        if let Some((w, h)) = raster_caps.cell_pixels
            && terminal::metrics::derive_explicit_cell_metrics(w, h).is_none()
        {
            raster_caps.cell_pixels = None;
        }
        if raster_caps.cell_pixels.is_none()
            && let Some((cw, ch, _)) = terminal::metrics::derive_window_cell_geometry(
                size.cols,
                size.rows,
                size.pixel_width,
                size.pixel_height,
            )
        {
            raster_caps.cell_pixels = Some((cw, ch));
        }
        self.configure_raster(&raster_caps);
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
        nativeview_compositor::bump_plugin_epoch(&mut self.plugin_epochs, node);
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
                blink: false,
                color: self.last_caret_color,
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
        self.last_caret_color = sink.last_caret_color();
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
        self.last_caret_color = sink.last_caret_color();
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
            .flush_with_rasters(&mut self.buffer, cursor, Some(&mut self.presenter), out);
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
            .flush_with_rasters(&mut self.buffer, cursor, Some(&mut self.presenter), out);
        self.buffer.commit_present();
        dirty
    }

    /// Renders the currently painted cell grid as plain UTF-8 text (for `--screenshot` and text
    /// goldens).
    pub fn snapshot_text(&self) -> String {
        self.buffer.curr().to_plain_text()
    }

    /// Renders the currently painted cell grid as a self-contained truecolor SVG snapshot.
    pub fn snapshot_svg(&self) -> String {
        self.buffer.curr().to_svg(self.media_env().dark_mode)
    }

    /// Hit-tests terminal cell `(col, row)` at its logical-point center.
    pub fn hit_test_cell(&self, store: &NodeStore, col: u16, row: u16) -> Option<NodeId> {
        let (x, y) = self.metrics.cell_center_points(col, row);
        self.layout_scene.hit_test(store, x, y)
    }

    /// Scrolls `scroll_id` by `(dx, dy)` logical points, reconciles open top-layer overlays,
    /// syncs the compositor scroll offset, and repaints the cell grid when the offset moved.
    pub fn scroll_by(&mut self, store: &NodeStore, scroll_id: NodeId, dx: f32, dy: f32) -> bool {
        let (clamped_x, clamped_y, changed) =
            self.layout_scene.apply_scroll_delta(store, scroll_id, dx, dy);
        if !changed {
            return false;
        }
        if !self.layout_scene.open_overlays().is_empty() {
            let hooks = &self.frame_hooks;
            self.layout_scene
                .reconcile_overlays_with_transform(store, |id, base| {
                    hooks.resolve_transform(id, base)
                });
        }
        self.with_compositor(store, |compositor, env| {
            let _ = compositor.update_scroll(env, scroll_id, clamped_x, clamped_y);
        });
        if self.auto_paint {
            self.paint_with_store(store);
        } else {
            self.curr_painted = false;
        }
        true
    }
}
