//! [`VirtualLayout`] implementation for [`super::GridLayout`].

use crate::layout::grid::{GridLayout, ItemSpanProvider};
use crate::layout::{
    Axis, InlineDirection, ItemCatalog, MultiColumnSync, NavDirection, PlacedItem, PositioningMode,
    ScrollAlign, ViewportGeometry, VirtualLayout, VisibleWindow, align_range_target,
    handle_multi_column_cross_resize, track_cross_rect,
};
use crate::px::{Px16, Px16Sum};
use crate::size_model::SizeModel;

impl VirtualLayout for GridLayout {
    #[inline(always)]
    fn axis(&self) -> Axis {
        self.config.axis
    }

    #[inline(always)]
    fn direction(&self) -> InlineDirection {
        self.config.direction
    }

    #[inline(always)]
    fn positioning(&self) -> PositioningMode {
        self.config.positioning
    }

    #[inline]
    fn total_extent(&self, sizes: &SizeModel) -> Px16Sum {
        let len = sizes.len();
        let padding = u64::from(self.config.padding_start_px16.raw())
            .saturating_add(u64::from(self.config.padding_end_px16.raw()));
        let num_rows = self.effective_row_count(len);
        if num_rows == 0 {
            return Px16Sum(padding);
        }
        let gaps = (num_rows.saturating_sub(1) as u64)
            .saturating_mul(u64::from(self.config.main_gap_px16.raw()));
        let rows_sum = if self.is_tree_synced(len) {
            self.row_tree.total_extent(sizes.default_estimate())
        } else {
            Px16Sum((num_rows as u64).saturating_mul(u64::from(sizes.default_estimate().raw())))
        };
        rows_sum
            .saturating_add(Px16Sum(gaps))
            .saturating_add(Px16Sum(padding))
    }

    fn item_frame(
        &self,
        index: usize,
        sizes: &SizeModel,
        catalog: &dyn ItemCatalog,
        viewport_cross_px16: Px16,
    ) -> Option<PlacedItem> {
        let len = sizes.len().min(catalog.len());
        let (row, col_start, col_span) = self.item_cell(index, len)?;
        let main_offset = self.row_offset(row, sizes);
        let main_size = self.row_height(row, sizes);
        let (cross_offset, cross_size) = track_cross_rect(
            col_start,
            col_span,
            self.active_columns,
            viewport_cross_px16,
            self.config.cross_gap_px16,
            self.config.cross_padding_start_px16,
            self.config.cross_padding_end_px16,
            self.config.axis,
            self.config.direction,
        );
        Some(PlacedItem {
            index,
            key: catalog.key(index),
            item_type: catalog.item_type(index),
            main_offset_px16: main_offset,
            cross_offset_px16: cross_offset,
            main_size_px16: main_size,
            cross_size_px16: cross_size,
            measured: sizes.is_measured(index),
        })
    }

    #[inline]
    fn item_start(&self, index: usize, sizes: &SizeModel) -> Option<Px16Sum> {
        let (row, ..) = self.item_cell(index, sizes.len())?;
        Some(self.row_offset(row, sizes))
    }

    fn compute_visible(
        &self,
        sizes: &SizeModel,
        catalog: &dyn ItemCatalog,
        viewport: &ViewportGeometry,
        out: &mut Vec<PlacedItem>,
    ) -> VisibleWindow {
        out.clear();
        let len = sizes.len().min(catalog.len());
        let total = self.total_extent(sizes);
        let pad_start = Px16Sum::from_px16(self.config.padding_start_px16);
        let num_rows = self.effective_row_count(len);

        if len == 0 || num_rows == 0 {
            let leading = pad_start.min(total);
            return VisibleWindow {
                start_index: 0,
                end_index: 0,
                leading_spacer_px16: leading,
                rendered_extent_px16: Px16Sum::ZERO,
                trailing_spacer_px16: total.saturating_sub(leading),
                total_extent_px16: total,
                positioning: self.config.positioning,
            };
        }

        let range_start = viewport
            .scroll_offset_px16
            .saturating_sub_px16(viewport.overscan_before_px16);
        let range_end = viewport
            .scroll_offset_px16
            .saturating_add_px16(viewport.viewport_main_px16)
            .saturating_add_px16(viewport.overscan_after_px16);

        let gap = self.config.main_gap_px16;
        let est = sizes.default_estimate();
        let search_start = range_start.saturating_sub(pad_start);
        let synced = self.is_tree_synced(len);

        let (mut row, mut raw_offset) = if synced {
            self.row_tree.lower_bound_with_gap(search_start, est, gap)
        } else {
            let stride = u64::from(est.raw())
                .saturating_add(u64::from(gap.raw()))
                .max(1);
            let r = usize::try_from(search_start.raw() / stride)
                .unwrap_or(usize::MAX)
                .min(num_rows);
            let off = (r as u64).saturating_mul(stride);
            (r, Px16Sum(off))
        };

        if row < num_rows {
            let row_h = if synced {
                self.row_tree.size_of(row, est)
            } else {
                self.compute_row_max_direct(row, sizes)
            };
            let row_end = pad_start
                .saturating_add(raw_offset)
                .saturating_add_px16(row_h);
            if row_end <= range_start && range_start > pad_start {
                raw_offset = raw_offset
                    .saturating_add_px16(row_h)
                    .saturating_add_px16(gap);
                row += 1;
            }
        }

        if row >= num_rows || pad_start.saturating_add(raw_offset) > range_end {
            let idx = if row >= num_rows {
                len
            } else {
                self.row_item_range(row, len).0
            };
            return VisibleWindow {
                start_index: idx,
                end_index: idx,
                leading_spacer_px16: total,
                rendered_extent_px16: Px16Sum::ZERO,
                trailing_spacer_px16: Px16Sum::ZERO,
                total_extent_px16: total,
                positioning: self.config.positioning,
            };
        }

        let start_row = row;
        let leading_spacer = pad_start.saturating_add(raw_offset);
        let mut cursor = leading_spacer;
        let mut last_end = leading_spacer;
        let mut start_index = len;
        let mut end_index = 0usize;

        while row < num_rows {
            if row > start_row && cursor >= range_end {
                break;
            }
            let row_h = if synced {
                self.row_tree.size_of(row, est)
            } else {
                self.compute_row_max_direct(row, sizes)
            };
            let row_end = cursor.saturating_add_px16(row_h);
            let (r_start, r_end) = self.row_item_range(row, len);
            if start_index == len {
                start_index = r_start;
            }
            end_index = r_end;

            for idx in r_start..r_end {
                let (_, col_start, col_span) =
                    self.item_cell(idx, len).unwrap_or((row, idx - r_start, 1));
                let (cross_offset, cross_size) = track_cross_rect(
                    col_start,
                    col_span,
                    self.active_columns,
                    viewport.viewport_cross_px16,
                    self.config.cross_gap_px16,
                    self.config.cross_padding_start_px16,
                    self.config.cross_padding_end_px16,
                    self.config.axis,
                    self.config.direction,
                );
                out.push(PlacedItem {
                    index: idx,
                    key: catalog.key(idx),
                    item_type: catalog.item_type(idx),
                    main_offset_px16: cursor,
                    cross_offset_px16: cross_offset,
                    main_size_px16: row_h,
                    cross_size_px16: cross_size,
                    measured: sizes.is_measured(idx),
                });
            }

            last_end = row_end;
            cursor = row_end.saturating_add_px16(gap);
            row += 1;
            if row_end >= range_end {
                break;
            }
        }

        let leading_spacer = leading_spacer.min(total);
        let rendered_extent = last_end.min(total).saturating_sub(leading_spacer);
        let trailing_spacer = total
            .saturating_sub(leading_spacer)
            .saturating_sub(rendered_extent);

        VisibleWindow {
            start_index: if start_index == len { 0 } else { start_index },
            end_index,
            leading_spacer_px16: leading_spacer,
            rendered_extent_px16: rendered_extent,
            trailing_spacer_px16: trailing_spacer,
            total_extent_px16: total,
            positioning: self.config.positioning,
        }
    }

    fn scroll_target_for_index(
        &self,
        index: usize,
        align: ScrollAlign,
        sizes: &SizeModel,
        viewport_main_px16: Px16,
        current_scroll_px16: Px16Sum,
    ) -> Option<Px16Sum> {
        let len = sizes.len();
        let (row, _, _) = self.item_cell(index, len)?;
        let row_start = self.row_offset(row, sizes);
        let row_h = self.row_height(row, sizes);
        let total = self.total_extent(sizes);
        Some(align_range_target(
            row_start,
            row_h,
            align,
            viewport_main_px16,
            current_scroll_px16,
            total,
            (self.config.padding_start_px16, self.config.padding_end_px16),
        ))
    }

    fn navigate(
        &self,
        current_index: usize,
        direction: NavDirection,
        sizes: &SizeModel,
        viewport_main_px16: Px16,
    ) -> Option<usize> {
        let len = sizes.len();
        if len == 0 {
            return None;
        }
        let cur = current_index.min(len - 1);
        let (cur_row, cur_col, _) = self.item_cell(cur, len)?;
        let num_rows = self.effective_row_count(len);

        enum GridMove {
            PrevRow,
            NextRow,
            PrevInRow,
            NextInRow,
            PagePrev,
            PageNext,
            Home,
            End,
        }

        let mv = match direction {
            NavDirection::Home => GridMove::Home,
            NavDirection::End => GridMove::End,
            NavDirection::PageUp => GridMove::PagePrev,
            NavDirection::PageDown => GridMove::PageNext,
            NavDirection::Up => match self.config.axis {
                Axis::Vertical => GridMove::PrevRow,
                Axis::Horizontal => GridMove::PrevInRow,
            },
            NavDirection::Down => match self.config.axis {
                Axis::Vertical => GridMove::NextRow,
                Axis::Horizontal => GridMove::NextInRow,
            },
            NavDirection::Left => match (self.config.axis, self.config.direction) {
                (Axis::Vertical, InlineDirection::Ltr) => GridMove::PrevInRow,
                (Axis::Vertical, InlineDirection::Rtl) => GridMove::NextInRow,
                (Axis::Horizontal, InlineDirection::Ltr) => GridMove::PrevRow,
                (Axis::Horizontal, InlineDirection::Rtl) => GridMove::NextRow,
            },
            NavDirection::Right => match (self.config.axis, self.config.direction) {
                (Axis::Vertical, InlineDirection::Ltr) => GridMove::NextInRow,
                (Axis::Vertical, InlineDirection::Rtl) => GridMove::PrevInRow,
                (Axis::Horizontal, InlineDirection::Ltr) => GridMove::NextRow,
                (Axis::Horizontal, InlineDirection::Rtl) => GridMove::PrevRow,
            },
        };

        match mv {
            GridMove::Home => Some(0),
            GridMove::End => Some(len - 1),
            GridMove::PrevInRow => {
                let (r_start, _) = self.row_item_range(cur_row, len);
                Some(if cur > r_start { cur - 1 } else { cur })
            }
            GridMove::NextInRow => {
                let (_, r_end) = self.row_item_range(cur_row, len);
                Some(if cur + 1 < r_end { cur + 1 } else { cur })
            }
            GridMove::PrevRow => {
                let target_row = cur_row.saturating_sub(1);
                self.item_in_row_for_col(target_row, cur_col, len)
            }
            GridMove::NextRow => {
                let target_row = (cur_row + 1).min(num_rows.saturating_sub(1));
                self.item_in_row_for_col(target_row, cur_col, len)
            }
            GridMove::PagePrev => {
                let cur_off = self.row_offset(cur_row, sizes);
                let target_off = cur_off.saturating_sub_px16(viewport_main_px16);
                let mut target_row = self.row_at_offset(target_off, sizes);
                if target_row == cur_row {
                    target_row = cur_row.saturating_sub(1);
                }
                self.item_in_row_for_col(target_row, cur_col, len)
            }
            GridMove::PageNext => {
                let cur_off = self.row_offset(cur_row, sizes);
                let target_off = cur_off.saturating_add_px16(viewport_main_px16);
                let mut target_row = self.row_at_offset(target_off, sizes);
                if target_row == cur_row {
                    target_row = (cur_row + 1).min(num_rows.saturating_sub(1));
                }
                self.item_in_row_for_col(target_row, cur_col, len)
            }
        }
    }

    #[inline(always)]
    fn active_columns(&self) -> usize {
        self.active_columns
    }

    #[inline]
    fn sync_sizes(&mut self, sizes: &SizeModel) {
        self.sync(sizes);
    }

    #[inline]
    fn on_item_measured(&mut self, index: usize, sizes: &SizeModel, _max_chunk: usize) -> bool {
        GridLayout::on_item_measured(self, index, sizes);
        true
    }

    #[inline]
    fn on_cross_axis_resize(
        &mut self,
        new_cross_px16: Px16,
        sizes: &SizeModel,
        anchor_index: Option<usize>,
        anchor_edge_offset_px16: i64,
        viewport_main_px16: Px16,
    ) -> (bool, Option<Px16Sum>) {
        handle_multi_column_cross_resize(
            self,
            new_cross_px16,
            sizes,
            anchor_index,
            anchor_edge_offset_px16,
            viewport_main_px16,
        )
    }

    #[inline]
    fn set_item_span(&mut self, index: usize, span: usize, sizes: &SizeModel) {
        GridLayout::set_item_span(self, index, span, sizes);
    }

    #[inline]
    fn set_spans_from_provider(&mut self, provider: &dyn ItemSpanProvider, sizes: &SizeModel) {
        GridLayout::set_spans_from_provider(self, provider, sizes);
    }

    #[inline]
    fn clear_spans(&mut self, sizes: &SizeModel) {
        GridLayout::clear_spans(self, sizes);
    }
}

impl MultiColumnSync for GridLayout {
    #[inline(always)]
    fn active_columns_val(&self) -> usize {
        self.active_columns
    }

    #[inline(always)]
    fn set_active_columns_val(&mut self, cols: usize) {
        self.active_columns = cols;
    }

    #[inline]
    fn resolve_columns_for(&self, viewport_cross_px16: Px16) -> usize {
        self.resolve_columns(viewport_cross_px16)
    }

    #[inline]
    fn sync_to_sizes(&mut self, sizes: &SizeModel) {
        self.sync(sizes);
    }

    #[inline]
    fn set_columns_for_viewport(&mut self, viewport_cross_px16: Px16, sizes: &SizeModel) -> bool {
        self.set_columns_for_width(viewport_cross_px16, sizes)
    }

    #[inline]
    fn resize_cross_axis_anchored(
        &mut self,
        new_cross_px16: Px16,
        sizes: &SizeModel,
        anchor_index: usize,
        anchor_edge_offset_px16: i64,
        viewport_main_px16: Px16,
    ) -> Option<Px16Sum> {
        self.resize_cross_axis(
            new_cross_px16,
            sizes,
            anchor_index,
            anchor_edge_offset_px16,
            viewport_main_px16,
        )
    }
}
