//! Waterfall / Pinterest [`MasonryLayout`] implementing [`crate::VirtualLayout`] with
//! O(C log(N/C)) zero-allocation visibility slicing, multi-column span items,
//! checkpointed incremental dirty recomputation, and 2D spatial keyboard navigation.

mod query;
pub mod types;

pub use types::{MasonryItemRect, MasonryLayoutConfig, MasonryPlacement};

use crate::layout::grid::types::MAX_GRID_COLUMNS;
use crate::layout::grid::{GridColumns, ItemSpanProvider};
use crate::px::{Px16, Px16Sum};
use crate::size_model::SizeModel;

const CHECKPOINT_STRIDE: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ColumnEntry {
    pub item_index: u32,
    pub main_start: Px16Sum,
    pub main_end: Px16Sum,
}

/// Waterfall multi-column virtual layout (`PositionedCanvas`) with per-column sorted indices
/// for O(C log(N/C)) zero-allocation visibility slicing and incremental dirty recompute.
#[derive(Clone, Debug)]
pub struct MasonryLayout {
    pub(super) config: MasonryLayoutConfig,
    pub(super) active_columns: usize,
    /// Per-item O(1) cached placements.
    pub(super) placements: Vec<MasonryItemRect>,
    /// Per-item requested column spans (empty when all items use span `1`).
    raw_spans: Vec<u16>,
    /// Optional pinned column assignments (`u16::MAX` = unpinned) for column-stable prepends.
    pinned_cols: Vec<u16>,
    /// Strictly monotonic non-overlapping item lists per primary column `0..active_columns`.
    pub(super) col_entries: Vec<Vec<ColumnEntry>>,
    /// Current bottom offset of each column at the active recompute frontier.
    col_bottoms: Vec<Px16Sum>,
    /// Whether each column has placed at least one item up to the frontier.
    col_has_item: Vec<bool>,
    /// Current sequential cursor at the active recompute frontier.
    seq_cursor: usize,
    /// Flattened checkpoint snapshots every `CHECKPOINT_STRIDE` items (`cp * active_columns + c`).
    cp_bottoms: Vec<Px16Sum>,
    cp_col_lens: Vec<u32>,
    cp_has_item: Vec<u8>,
    cp_seq_cursor: Vec<u16>,
    /// Earliest item index requiring recomputation (`None` when fully clean).
    dirty_from: Option<usize>,
    /// Next item index to process during an incremental chunked recompute.
    pub(super) recompute_cursor: usize,
    /// Whether an incremental chunked recompute is actively in progress.
    pub(super) recompute_in_progress: bool,
    /// Cached total extent (including `padding_start` and `padding_end`).
    pub(super) total_extent_px16: Px16Sum,
    /// Whether any multi-column span (`> 1`) is currently present.
    pub(super) has_multi_span: bool,
}

impl Default for MasonryLayout {
    fn default() -> Self {
        Self::new(MasonryLayoutConfig::default())
    }
}

impl MasonryLayout {
    /// Creates a [`MasonryLayout`] from `config`.
    pub fn new(config: MasonryLayoutConfig) -> Self {
        let cols = match config.columns {
            GridColumns::Fixed(n) => n.clamp(1, MAX_GRID_COLUMNS),
            GridColumns::AutoFit { .. } => 1,
        };
        let pad_total = Px16Sum::from_px16(config.padding_start_px16)
            .saturating_add_px16(config.padding_end_px16);
        Self {
            config,
            active_columns: cols,
            placements: Vec::new(),
            raw_spans: Vec::new(),
            pinned_cols: Vec::new(),
            col_entries: vec![Vec::new(); cols],
            col_bottoms: vec![Px16Sum::from_px16(config.padding_start_px16); cols],
            col_has_item: vec![false; cols],
            seq_cursor: 0,
            cp_bottoms: Vec::new(),
            cp_col_lens: Vec::new(),
            cp_has_item: Vec::new(),
            cp_seq_cursor: Vec::new(),
            dirty_from: None,
            recompute_cursor: 0,
            recompute_in_progress: false,
            total_extent_px16: pad_total,
            has_multi_span: false,
        }
    }

    /// Creates a [`MasonryLayout`] and lays out all items in `sizes` for `viewport_cross_px16`.
    pub fn synced(config: MasonryLayoutConfig, sizes: &SizeModel, viewport_cross_px16: Px16) -> Self {
        let mut layout = Self::new(config);
        layout.active_columns = layout.resolve_columns(viewport_cross_px16);
        layout.sync(sizes);
        layout
    }

    /// Active layout configuration.
    #[inline(always)]
    pub const fn config(&self) -> MasonryLayoutConfig {
        self.config
    }

    /// Active column count (`>= 1`).
    #[inline(always)]
    pub const fn active_columns(&self) -> usize {
        self.active_columns
    }

    /// Number of laid-out items currently tracked.
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.placements.len()
    }

    /// Returns `true` when zero items are laid out.
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.placements.is_empty()
    }

    /// Returns `true` if any items await dirty recomputation.
    #[inline(always)]
    pub const fn is_dirty(&self) -> bool {
        self.dirty_from.is_some() || self.recompute_in_progress
    }

    /// Earliest dirty item index, if any.
    #[inline(always)]
    pub const fn dirty_from(&self) -> Option<usize> {
        self.dirty_from
    }

    /// Resolves column count for `viewport_cross_px16`.
    #[inline]
    pub fn resolve_columns(&self, viewport_cross_px16: Px16) -> usize {
        let avail = viewport_cross_px16
            .saturating_sub(self.config.cross_padding_start_px16)
            .saturating_sub(self.config.cross_padding_end_px16);
        self.config
            .columns
            .columns_for_width(avail, self.config.cross_gap_px16)
    }

    /// O(1) lookup of an item's cached placement rectangle.
    #[inline(always)]
    pub fn item_rect(&self, index: usize) -> Option<MasonryItemRect> {
        self.placements.get(index).copied().filter(|r| r.col_span > 0)
    }

    /// Updates layout configuration and resynchronizes with `sizes`.
    pub fn set_config(&mut self, config: MasonryLayoutConfig, sizes: &SizeModel) {
        self.config = config;
        if let GridColumns::Fixed(n) = config.columns {
            self.active_columns = n.clamp(1, MAX_GRID_COLUMNS);
        }
        self.pinned_cols.clear();
        self.sync(sizes);
    }

    /// Updates active columns for `viewport_cross_px16`. Returns `true` if column count changed.
    pub fn set_columns_for_width(&mut self, viewport_cross_px16: Px16, sizes: &SizeModel) -> bool {
        let prev_cols = self.active_columns;
        let next_cols = self.resolve_columns(viewport_cross_px16);
        if next_cols == prev_cols && self.placements.len() == sizes.len() && !self.is_dirty() {
            return false;
        }
        self.active_columns = next_cols;
        self.pinned_cols.clear();
        self.sync(sizes);
        next_cols != prev_cols
    }

    /// Handles cross-axis resize and returns the updated scroll offset preserving `anchor_index`.
    pub fn resize_cross_axis(
        &mut self,
        new_viewport_cross_px16: Px16,
        sizes: &SizeModel,
        anchor_index: usize,
        anchor_edge_offset_px16: i64,
        viewport_main_px16: Px16,
    ) -> Option<Px16Sum> {
        let changed = self.set_columns_for_width(new_viewport_cross_px16, sizes);
        if !changed {
            return None;
        }
        let rect = self.item_rect(anchor_index)?;
        let desired = rect
            .main_offset_px16
            .apply_signed_delta(anchor_edge_offset_px16.saturating_neg());
        let max_scroll = self
            .total_extent_px16
            .saturating_sub_px16(viewport_main_px16);
        Some(desired.min(max_scroll))
    }

    /// Sets a multi-column span (`1..=active_columns`) for `index` and marks dirty from `index`.
    pub fn set_item_span(&mut self, index: usize, span: usize, sizes: &SizeModel) {
        let len = sizes.len();
        if index >= len {
            return;
        }
        if self.raw_spans.len() < len {
            self.raw_spans.resize(len, 1);
        }
        let clamped = span.clamp(1, u16::MAX as usize) as u16;
        self.raw_spans[index] = clamped;
        if clamped > 1 {
            self.has_multi_span = true;
        }
        self.mark_dirty_from(index);
        self.flush_dirty(sizes);
    }

    /// Loads per-item spans from `provider` and recomputes layout.
    pub fn set_spans_from_provider(
        &mut self,
        provider: &dyn ItemSpanProvider,
        sizes: &SizeModel,
    ) {
        let len = sizes.len();
        let cols = self.active_columns.max(1);
        self.raw_spans.clear();
        self.raw_spans.reserve(len);
        let mut multi = false;
        for i in 0..len {
            let s = provider.col_span(i, cols).clamp(1, u16::MAX as usize) as u16;
            if s > 1 {
                multi = true;
            }
            self.raw_spans.push(s);
        }
        self.has_multi_span = multi;
        if !multi {
            self.raw_spans.clear();
        }
        self.sync(sizes);
    }

    /// Full synchronization with `sizes` (reuses existing buffers).
    pub fn sync(&mut self, sizes: &SizeModel) {
        let len = sizes.len();
        let cols = self.active_columns.max(1);
        if self.col_entries.len() != cols {
            self.col_entries.resize_with(cols, Vec::new);
            self.col_bottoms.resize(cols, Px16Sum::ZERO);
            self.col_has_item.resize(cols, false);
        }
        if !self.raw_spans.is_empty() && self.raw_spans.len() != len {
            self.raw_spans.resize(len, 1);
        }
        if !self.pinned_cols.is_empty() && self.pinned_cols.len() != len {
            self.pinned_cols.resize(len, u16::MAX);
        }
        self.placements.resize(len, MasonryItemRect::default());
        self.dirty_from = Some(0);
        self.recompute_in_progress = false;
        self.recompute_cursor = 0;
        self.flush_dirty(sizes);
    }

    /// Prepends `count` items at index `0` while keeping existing items pinned to their previous
    /// columns so visible cards do not jump horizontally across columns.
    pub fn prepend_preserving_columns(&mut self, count: usize, sizes: &SizeModel) {
        if count == 0 {
            return;
        }
        let old_len = self.placements.len();
        let new_len = sizes.len();
        if !self.raw_spans.is_empty() {
            if self.raw_spans.len() < old_len {
                self.raw_spans.resize(old_len, 1);
            }
            let prefix = count.min(new_len);
            self.raw_spans.splice(0..0, core::iter::repeat_n(1u16, prefix));
            self.raw_spans.truncate(new_len);
        }
        let mut pins = vec![u16::MAX; new_len];
        for old_i in 0..old_len {
            if let Some(new_i) = old_i.checked_add(count)
                && new_i < new_len
                && self.placements[old_i].col_span > 0
            {
                pins[new_i] = self.placements[old_i].col_start;
            }
        }
        self.pinned_cols = pins;
        self.sync(sizes);
    }

    /// Prepends `count` items at index `0` and recomputes layout cleanly.
    pub fn prepend(&mut self, count: usize, sizes: &SizeModel) {
        if count == 0 {
            return;
        }
        if !self.raw_spans.is_empty() {
            let prefix = count.min(sizes.len());
            self.raw_spans.splice(0..0, core::iter::repeat_n(1u16, prefix));
            self.raw_spans.truncate(sizes.len());
        }
        self.pinned_cols.clear();
        self.sync(sizes);
    }

    /// Inserts `count` items at `index` and incrementally recomputes from `index`.
    pub fn insert_at(&mut self, index: usize, count: usize, sizes: &SizeModel) {
        if count == 0 {
            return;
        }
        let old_len = self.placements.len();
        let pos = index.min(old_len);
        if !self.raw_spans.is_empty() {
            if self.raw_spans.len() < old_len {
                self.raw_spans.resize(old_len, 1);
            }
            let insert_cnt = count.min(sizes.len().saturating_sub(pos));
            self.raw_spans
                .splice(pos..pos, core::iter::repeat_n(1u16, insert_cnt));
            self.raw_spans.truncate(sizes.len());
        }
        self.pinned_cols.clear();
        self.placements.resize(sizes.len(), MasonryItemRect::default());
        self.mark_dirty_from(pos);
        self.flush_dirty(sizes);
    }

    /// Removes `count` items starting at `index` and incrementally recomputes from `index`.
    pub fn remove_at(&mut self, index: usize, count: usize, sizes: &SizeModel) {
        let old_len = self.placements.len();
        if count == 0 || index >= old_len {
            return;
        }
        let actual = count.min(old_len - index);
        if !self.raw_spans.is_empty() {
            if self.raw_spans.len() < old_len {
                self.raw_spans.resize(old_len, 1);
            }
            let drain_end = (index + actual).min(self.raw_spans.len());
            if index < drain_end {
                self.raw_spans.drain(index..drain_end);
            }
            self.raw_spans.truncate(sizes.len());
        }
        self.pinned_cols.clear();
        self.placements.truncate(sizes.len());
        self.mark_dirty_from(index);
        self.flush_dirty(sizes);
    }

    /// Marks layout dirty starting at `index` without immediately recomputing (O(1), 0 allocs).
    #[inline]
    pub fn mark_dirty_from(&mut self, index: usize) {
        let clamped = index.min(self.placements.len());
        self.dirty_from = Some(match self.dirty_from {
            Some(prev) => prev.min(clamped),
            None => clamped,
        });
        if self.recompute_in_progress && clamped < self.recompute_cursor {
            self.recompute_in_progress = false;
        }
    }

    /// Records a height change at `index` and incrementally recomputes from `index` onward.
    ///
    /// Performs **zero heap allocations** when capacities are warm. Short-circuits in O(1) if the
    /// item's effective height did not change.
    pub fn on_item_measured(&mut self, index: usize, sizes: &SizeModel) {
        if self.placements.len() != sizes.len() {
            self.sync(sizes);
            return;
        }
        if index >= sizes.len() {
            return;
        }
        if !self.is_dirty() && self.placements[index].main_size_px16 == sizes.size_of(index) {
            return;
        }
        self.mark_dirty_from(index);
        self.flush_dirty(sizes);
    }

    /// Records a height change at `index` and runs at most `max_items` of incremental recompute.
    ///
    /// Returns `true` when the entire layout is clean, `false` when additional chunks remain.
    pub fn on_item_measured_chunked(
        &mut self,
        index: usize,
        sizes: &SizeModel,
        max_items: usize,
    ) -> bool {
        if self.placements.len() != sizes.len() {
            self.placements.resize(sizes.len(), MasonryItemRect::default());
            self.mark_dirty_from(0);
        } else if index < sizes.len()
            && (self.is_dirty() || self.placements[index].main_size_px16 != sizes.size_of(index))
        {
            self.mark_dirty_from(index);
        }
        self.recompute_chunk(sizes, max_items)
    }

    /// Advances dirty recomputation by at most `max_items`, reusing existing buffers with **zero
    /// steady-state heap allocations**. Returns `true` when all dirty items are clean.
    pub fn recompute_chunk(&mut self, sizes: &SizeModel, max_items: usize) -> bool {
        let len = sizes.len();
        if self.placements.len() != len {
            self.placements.resize(len, MasonryItemRect::default());
            if !self.raw_spans.is_empty() {
                self.raw_spans.resize(len, 1);
            }
            if !self.pinned_cols.is_empty() {
                self.pinned_cols.resize(len, u16::MAX);
            }
            self.mark_dirty_from(0);
        }
        let cols = self.active_columns.max(1);
        if self.col_entries.len() != cols {
            self.col_entries.resize_with(cols, Vec::new);
            self.col_bottoms.resize(cols, Px16Sum::ZERO);
            self.col_has_item.resize(cols, false);
            self.mark_dirty_from(0);
        }

        if !self.recompute_in_progress {
            let Some(dirty_start) = self.dirty_from else {
                return true;
            };
            self.restore_checkpoint_before(dirty_start);
            self.recompute_in_progress = true;
            self.dirty_from = None;
        }

        let pad_start = Px16Sum::from_px16(self.config.padding_start_px16);
        let pad_end = Px16Sum::from_px16(self.config.padding_end_px16);
        let main_gap = self.config.main_gap_px16;

        if len == 0 {
            self.total_extent_px16 = pad_start.saturating_add(pad_end);
            self.recompute_in_progress = false;
            self.dirty_from = None;
            return true;
        }

        let budget = max_items.max(1);
        let stop = self.recompute_cursor.saturating_add(budget).min(len);
        let mut i = self.recompute_cursor;

        while i < stop {
            if i.is_multiple_of(CHECKPOINT_STRIDE) {
                self.store_checkpoint(i / CHECKPOINT_STRIDE);
            }
            let span = self.span_of(i, cols);
            let size = sizes.size_of(i);
            let (col_start, main_start) = self.choose_slot(i, span, cols, main_gap);
            let main_end = main_start.saturating_add_px16(size);

            self.placements[i] = MasonryItemRect {
                main_offset_px16: main_start,
                main_size_px16: size,
                col_start: col_start as u16,
                col_span: span as u16,
            };
            self.col_entries[col_start].push(ColumnEntry {
                item_index: i as u32,
                main_start,
                main_end,
            });
            for c in col_start..(col_start + span) {
                self.col_bottoms[c] = main_end;
                self.col_has_item[c] = true;
            }
            i += 1;
        }

        self.recompute_cursor = i;
        if let Some(df) = self.dirty_from
            && self.recompute_cursor > df
        {
            self.dirty_from = None;
        }
        let max_bottom = self
            .col_bottoms
            .iter()
            .copied()
            .max()
            .unwrap_or(pad_start);

        if self.recompute_cursor >= len {
            self.total_extent_px16 = max_bottom.saturating_add(pad_end);
            self.recompute_in_progress = false;
            self.dirty_from = None;
            true
        } else {
            self.total_extent_px16 = self
                .total_extent_px16
                .max(max_bottom.saturating_add(pad_end));
            false
        }
    }

    /// Completes all pending dirty recomputation immediately.
    #[inline]
    pub fn flush_dirty(&mut self, sizes: &SizeModel) {
        let len = sizes.len().max(1);
        self.recompute_chunk(sizes, len);
    }

    #[inline(always)]
    fn span_of(&self, index: usize, cols: usize) -> usize {
        if self.raw_spans.is_empty() {
            1
        } else {
            (self.raw_spans.get(index).copied().unwrap_or(1) as usize).clamp(1, cols)
        }
    }

    #[inline]
    fn effective_col_start(&self, c: usize, main_gap: Px16) -> Px16Sum {
        if self.col_has_item[c] {
            self.col_bottoms[c].saturating_add_px16(main_gap)
        } else {
            self.col_bottoms[c]
        }
    }

    #[inline]
    fn span_window_start(&self, start_col: usize, span: usize, main_gap: Px16) -> Px16Sum {
        let mut best = self.effective_col_start(start_col, main_gap);
        for c in (start_col + 1)..(start_col + span) {
            best = best.max(self.effective_col_start(c, main_gap));
        }
        best
    }

    #[inline]
    fn choose_slot(
        &mut self,
        index: usize,
        span: usize,
        cols: usize,
        main_gap: Px16,
    ) -> (usize, Px16Sum) {
        if let Some(&pin) = self.pinned_cols.get(index)
            && pin != u16::MAX
        {
            let col = (pin as usize).min(cols.saturating_sub(span));
            let start = self.span_window_start(col, span, main_gap);
            self.seq_cursor = (col + span) % cols;
            return (col, start);
        }

        match self.config.placement {
            MasonryPlacement::ShortestColumn => {
                let mut best_col = 0usize;
                let mut best_start = self.span_window_start(0, span, main_gap);
                for cand in 1..=(cols - span) {
                    let s = self.span_window_start(cand, span, main_gap);
                    if s < best_start {
                        best_start = s;
                        best_col = cand;
                    }
                }
                (best_col, best_start)
            }
            MasonryPlacement::Sequential => {
                let col = if self.seq_cursor + span <= cols {
                    self.seq_cursor
                } else {
                    0
                };
                let start = self.span_window_start(col, span, main_gap);
                self.seq_cursor = (col + span) % cols;
                (col, start)
            }
        }
    }

    fn restore_checkpoint_before(&mut self, dirty_start: usize) {
        let cols = self.active_columns.max(1);
        let pad_start = Px16Sum::from_px16(self.config.padding_start_px16);
        let cp_idx = dirty_start / CHECKPOINT_STRIDE;
        let max_valid_cp = self.cp_seq_cursor.len();

        if cp_idx > 0 && cp_idx < max_valid_cp {
            let base = cp_idx * cols;
            for c in 0..cols {
                self.col_bottoms[c] = self.cp_bottoms[base + c];
                self.col_has_item[c] = self.cp_has_item[base + c] != 0;
                self.col_entries[c].truncate(self.cp_col_lens[base + c] as usize);
            }
            self.seq_cursor = (self.cp_seq_cursor[cp_idx] as usize) % cols;
            self.recompute_cursor = cp_idx * CHECKPOINT_STRIDE;
            self.cp_bottoms.truncate(base);
            self.cp_col_lens.truncate(base);
            self.cp_has_item.truncate(base);
            self.cp_seq_cursor.truncate(cp_idx);
        } else {
            for c in 0..cols {
                self.col_entries[c].clear();
                self.col_bottoms[c] = pad_start;
                self.col_has_item[c] = false;
            }
            self.seq_cursor = 0;
            self.recompute_cursor = 0;
            self.cp_bottoms.clear();
            self.cp_col_lens.clear();
            self.cp_has_item.clear();
            self.cp_seq_cursor.clear();
        }
    }

    fn store_checkpoint(&mut self, cp_idx: usize) {
        let cols = self.active_columns.max(1);
        let base = cp_idx * cols;
        if cp_idx < self.cp_seq_cursor.len() {
            for c in 0..cols {
                self.cp_bottoms[base + c] = self.col_bottoms[c];
                self.cp_col_lens[base + c] = self.col_entries[c].len() as u32;
                self.cp_has_item[base + c] = u8::from(self.col_has_item[c]);
            }
            self.cp_seq_cursor[cp_idx] = self.seq_cursor as u16;
        } else {
            for c in 0..cols {
                self.cp_bottoms.push(self.col_bottoms[c]);
                self.cp_col_lens.push(self.col_entries[c].len() as u32);
                self.cp_has_item.push(u8::from(self.col_has_item[c]));
            }
            self.cp_seq_cursor.push(self.seq_cursor as u16);
        }
    }
}
