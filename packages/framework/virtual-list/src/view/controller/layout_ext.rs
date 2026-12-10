//! Grid, masonry, span, chunked-recompute, and geometry inspection extensions for
//! [`super::VirtualListController`].

use nativeview_reactive::ReadSignal;

use crate::anchor::ReconcileTrigger;
use crate::layout::{GridLayout, GridLayoutConfig, MasonryLayout, MasonryLayoutConfig, PlacedItem};
use crate::view::config::VirtualListControllerConfig;
use crate::view::controller::VirtualListController;

impl VirtualListController {
    /// Creates a [`VirtualListController`] backed by a [`GridLayout`].
    pub fn for_grid(mut config: VirtualListControllerConfig, grid: GridLayoutConfig) -> Self {
        config.axis = grid.axis;
        config.direction = grid.direction;
        config.positioning = grid.positioning;
        config.gap = grid.main_gap_px16.to_f32();
        config.padding_start = grid.padding_start_px16.to_f32();
        config.padding_end = grid.padding_end_px16.to_f32();
        Self::with_layout(config, GridLayout::new(grid))
    }

    /// Creates a [`VirtualListController`] backed by a [`MasonryLayout`].
    pub fn for_masonry(
        mut config: VirtualListControllerConfig,
        masonry: MasonryLayoutConfig,
    ) -> Self {
        config.axis = masonry.axis;
        config.direction = masonry.direction;
        config.positioning = crate::layout::PositioningMode::PositionedCanvas;
        config.gap = masonry.main_gap_px16.to_f32();
        config.padding_start = masonry.padding_start_px16.to_f32();
        config.padding_end = masonry.padding_end_px16.to_f32();
        Self::with_layout(config, MasonryLayout::new(masonry))
    }

    /// Measured (or overridden) cross-axis viewport extent in logical pixels.
    #[inline]
    pub fn viewport_cross(self) -> ReadSignal<f32> {
        self.signals.viewport_cross.read_only()
    }

    /// Active column count (`1` for linear lists, responsive column count for grid/masonry).
    #[inline]
    pub fn active_columns(self) -> ReadSignal<usize> {
        self.signals.active_columns.read_only()
    }

    /// Updates the column span for `index` (`1..=active_columns`) on multi-column layouts.
    pub fn set_item_span(self, index: usize, span: usize) {
        let deferred = self.engine.with_mut(|eng| {
            eng.layout.set_item_span(index, span, &eng.sizes);
            let now = eng.now_or_step(0);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Mutation, now, false)
        });
        deferred.flush();
    }

    /// Re-queries the registered `get_col_span` callback and repacks rows/columns.
    pub fn refresh_spans(self) {
        let deferred = self.engine.with_mut(|eng| {
            eng.apply_col_spans();
            let now = eng.now_or_step(0);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Mutation, now, false)
        });
        deferred.flush();
    }

    /// Returns `true` when an incremental layout recompute (e.g. masonry) still has dirty chunks.
    pub fn is_layout_dirty(self) -> bool {
        self.engine.with(|eng| eng.layout.is_dirty())
    }

    /// Completes any pending incremental layout recomputation immediately and refreshes signals.
    pub fn flush_layout(self) {
        let deferred = self.engine.with_mut(|eng| {
            if !eng.layout.is_dirty() {
                return Default::default();
            }
            let _ = eng.layout.recompute_chunk(&eng.sizes, 0);
            let now = eng.now_or_step(0);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
        });
        deferred.flush();
    }

    /// Returns a snapshot of currently visible (and overscanned) [`PlacedItem`] placements.
    pub fn visible_items(self) -> Vec<PlacedItem> {
        self.flush_pending_measurements();
        self.engine.with(|eng| eng.visible_buf.clone())
    }

    /// Returns the exact computed [`PlacedItem`] frame of `index`, or `None` if out of bounds.
    pub fn item_frame(self, index: usize) -> Option<PlacedItem> {
        self.flush_pending_measurements();
        self.engine.with(|eng| {
            let catalog = eng.catalog();
            eng.layout
                .item_frame(index, &eng.sizes, &catalog, eng.viewport_cross_px16)
        })
    }
}
