//! [`VirtualLayout`] queries and 2D spatial keyboard navigation for [`super::MasonryLayout`].

use crate::layout::grid::ItemSpanProvider;
use crate::layout::masonry::MasonryLayout;
use crate::layout::{
    Axis, InlineDirection, ItemCatalog, NavDirection, PlacedItem, PositioningMode, ScrollAlign,
    ViewportGeometry, VirtualLayout, VisibleWindow, align_range_target, track_cross_rect,
};
use crate::px::{Px16, Px16Sum};
use crate::size_model::SizeModel;

impl MasonryLayout {
    pub(super) fn find_nearest_in_column(
        &self,
        target_col: usize,
        target_mid: Px16Sum,
    ) -> Option<usize> {
        let mut best: Option<(usize, u64)> = None;
        let check_col = |col: usize, best: &mut Option<(usize, u64)>| {
            let entries = &self.col_entries[col];
            if entries.is_empty() {
                return;
            }
            let pos = entries.partition_point(|e| e.main_end <= target_mid);
            // Walk backward from `pos` until finding the first entry covering `target_col`
            // (or until distance can no longer improve on `best`).
            let mut back = pos;
            while back > 0 {
                back -= 1;
                let e = entries[back];
                if let Some((_, best_dist)) = *best
                    && e.main_end < target_mid
                    && target_mid.saturating_sub(e.main_end).raw() >= best_dist
                {
                    break;
                }
                let idx = e.item_index as usize;
                let rect = self.placements[idx];
                let c0 = rect.col_start as usize;
                let c1 = c0 + rect.col_span as usize;
                if target_col >= c0 && target_col < c1 {
                    let mid = e
                        .main_start
                        .saturating_add(Px16Sum(u64::from(rect.main_size_px16.raw()) / 2));
                    let dist = mid.abs_diff(target_mid).raw();
                    if best.is_none_or(|(_, d)| dist < d) {
                        *best = Some((idx, dist));
                    }
                    break;
                }
            }

            // Walk forward from `pos` until finding the first entry covering `target_col`
            // (or until distance can no longer improve on `best`).
            for e in &entries[pos..] {
                if let Some((_, best_dist)) = *best
                    && e.main_start > target_mid
                    && e.main_start.saturating_sub(target_mid).raw() >= best_dist
                {
                    break;
                }
                let idx = e.item_index as usize;
                let rect = self.placements[idx];
                let c0 = rect.col_start as usize;
                let c1 = c0 + rect.col_span as usize;
                if target_col >= c0 && target_col < c1 {
                    let mid = e.main_start.saturating_add(Px16Sum(
                        u64::from(rect.main_size_px16.raw()) / 2,
                    ));
                    let dist = mid.abs_diff(target_mid).raw();
                    if best.is_none_or(|(_, d)| dist < d) {
                        *best = Some((idx, dist));
                    }
                    break;
                }
            }
        };

        check_col(target_col, &mut best);
        if self.has_multi_span {
            for c in 0..target_col {
                check_col(c, &mut best);
            }
        }
        best.map(|(idx, _)| idx)
    }

    pub(super) fn find_prev_in_column(&self, cur_idx: usize, cur_col: usize) -> Option<usize> {
        let cur_rect = self.placements[cur_idx];
        let mut best: Option<(usize, Px16Sum)> = None;
        let consider_col = |col: usize, best: &mut Option<(usize, Px16Sum)>| {
            let entries = &self.col_entries[col];
            if entries.is_empty() {
                return;
            }
            let pos = entries.partition_point(|e| e.main_end <= cur_rect.main_offset_px16);
            let mut back = pos;
            while back > 0 {
                back -= 1;
                let e = entries[back];
                if let Some((_, best_end)) = *best
                    && e.main_end <= best_end
                {
                    break;
                }
                let idx = e.item_index as usize;
                if idx == cur_idx {
                    continue;
                }
                let rect = self.placements[idx];
                let c0 = rect.col_start as usize;
                let c1 = c0 + rect.col_span as usize;
                if cur_col >= c0 && cur_col < c1 {
                    if best.is_none_or(|(_, end)| e.main_end > end) {
                        *best = Some((idx, e.main_end));
                    }
                    break;
                }
            }
        };

        consider_col(cur_col, &mut best);
        if self.has_multi_span {
            for c in 0..cur_col {
                consider_col(c, &mut best);
            }
        }
        Some(best.map_or(cur_idx, |(idx, _)| idx))
    }

    pub(super) fn find_next_in_column(&self, cur_idx: usize, cur_col: usize) -> Option<usize> {
        let cur_rect = self.placements[cur_idx];
        let cur_end = cur_rect.main_end_px16();
        let mut best: Option<(usize, Px16Sum)> = None;
        let consider_col = |col: usize, best: &mut Option<(usize, Px16Sum)>| {
            let entries = &self.col_entries[col];
            if entries.is_empty() {
                return;
            }
            let pos = entries.partition_point(|e| e.main_start < cur_end);
            for e in &entries[pos..] {
                if let Some((_, best_start)) = *best
                    && e.main_start >= best_start
                {
                    break;
                }
                let idx = e.item_index as usize;
                if idx == cur_idx {
                    continue;
                }
                let rect = self.placements[idx];
                let c0 = rect.col_start as usize;
                let c1 = c0 + rect.col_span as usize;
                if cur_col >= c0 && cur_col < c1 {
                    if best.is_none_or(|(_, st)| e.main_start < st) {
                        *best = Some((idx, e.main_start));
                    }
                    break;
                }
            }
        };

        consider_col(cur_col, &mut best);
        if self.has_multi_span {
            for c in 0..cur_col {
                consider_col(c, &mut best);
            }
        }
        Some(best.map_or(cur_idx, |(idx, _)| idx))
    }
}

impl VirtualLayout for MasonryLayout {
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
        PositioningMode::PositionedCanvas
    }

    #[inline(always)]
    fn total_extent(&self, _sizes: &SizeModel) -> Px16Sum {
        self.total_extent_px16
    }

    fn item_frame(
        &self,
        index: usize,
        sizes: &SizeModel,
        catalog: &dyn ItemCatalog,
        viewport_cross_px16: Px16,
    ) -> Option<PlacedItem> {
        let len = self.placements.len().min(sizes.len()).min(catalog.len());
        if index >= len {
            return None;
        }
        let rect = self.item_rect(index)?;
        let (cross_offset, cross_size) = track_cross_rect(
            rect.col_start as usize,
            rect.col_span as usize,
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
            main_offset_px16: rect.main_offset_px16,
            cross_offset_px16: cross_offset,
            main_size_px16: rect.main_size_px16,
            cross_size_px16: cross_size,
            measured: sizes.is_measured(index),
        })
    }

    #[inline]
    fn item_start(&self, index: usize, sizes: &SizeModel) -> Option<Px16Sum> {
        (index < sizes.len()).then(|| self.item_rect(index))?.map(|rect| rect.main_offset_px16)
    }

    fn compute_visible(
        &self,
        sizes: &SizeModel,
        catalog: &dyn ItemCatalog,
        viewport: &ViewportGeometry,
        out: &mut Vec<PlacedItem>,
    ) -> VisibleWindow {
        out.clear();
        let len = self.placements.len().min(sizes.len()).min(catalog.len());
        let total = self.total_extent_px16;
        let pad_start = Px16Sum::from_px16(self.config.padding_start_px16);

        if len == 0 {
            let leading = pad_start.min(total);
            return VisibleWindow {
                start_index: 0,
                end_index: 0,
                leading_spacer_px16: leading,
                rendered_extent_px16: Px16Sum::ZERO,
                trailing_spacer_px16: total.saturating_sub(leading),
                total_extent_px16: total,
                positioning: PositioningMode::PositionedCanvas,
            };
        }

        let range_start = viewport
            .scroll_offset_px16
            .saturating_sub_px16(viewport.overscan_before_px16);
        let range_end = viewport
            .scroll_offset_px16
            .saturating_add_px16(viewport.viewport_main_px16)
            .saturating_add_px16(viewport.overscan_after_px16);
        let empty_range = range_start == range_end;

        let mut min_start = Px16Sum::MAX;
        let mut max_end = Px16Sum::ZERO;

        for entries in &self.col_entries {
            if entries.is_empty() {
                continue;
            }
            let first = if empty_range {
                entries.partition_point(|e| e.main_end < range_start)
            } else {
                entries.partition_point(|e| e.main_end <= range_start)
            };

            for e in &entries[first..] {
                if empty_range {
                    if e.main_start > range_end {
                        break;
                    }
                } else if e.main_start >= range_end {
                    break;
                }
                let idx = e.item_index as usize;
                if idx >= len {
                    continue;
                }
                let rect = self.placements[idx];
                let (cross_offset, cross_size) = track_cross_rect(
                    rect.col_start as usize,
                    rect.col_span as usize,
                    self.active_columns,
                    viewport.viewport_cross_px16,
                    self.config.cross_gap_px16,
                    self.config.cross_padding_start_px16,
                    self.config.cross_padding_end_px16,
                    self.config.axis,
                    self.config.direction,
                );
                min_start = min_start.min(e.main_start);
                max_end = max_end.max(e.main_end);
                out.push(PlacedItem {
                    index: idx,
                    key: catalog.key(idx),
                    item_type: catalog.item_type(idx),
                    main_offset_px16: rect.main_offset_px16,
                    cross_offset_px16: cross_offset,
                    main_size_px16: rect.main_size_px16,
                    cross_size_px16: cross_size,
                    measured: sizes.is_measured(idx),
                });
            }
        }

        // During an incremental chunked recompute, `col_entries` covers `[0..recompute_cursor)`
        // strictly monotonically while `placements[recompute_cursor..len]` retains previous valid
        // placements for items not yet reached by the frontier. Scanning that disjoint tail keeps
        // visibility consistent without duplicates or blank frames; zero cost when clean.
        if self.recompute_in_progress && self.recompute_cursor < len {
            for idx in self.recompute_cursor..len {
                let rect = self.placements[idx];
                if rect.col_span == 0 {
                    continue;
                }
                let main_start = rect.main_offset_px16;
                let main_end = rect.main_end_px16();
                let c0 = (rect.col_start as usize).min(self.active_columns.saturating_sub(1));
                let c1 = c0.saturating_add(rect.col_span as usize).min(self.active_columns);
                if (c0..c1).any(|c| self.col_has_item[c] && main_start < self.col_bottoms[c]) {
                    continue;
                }
                let intersects = if empty_range {
                    main_end >= range_start && main_start <= range_end
                } else {
                    main_end > range_start && main_start < range_end
                };
                if !intersects {
                    continue;
                }
                let (cross_offset, cross_size) = track_cross_rect(
                    rect.col_start as usize,
                    rect.col_span as usize,
                    self.active_columns,
                    viewport.viewport_cross_px16,
                    self.config.cross_gap_px16,
                    self.config.cross_padding_start_px16,
                    self.config.cross_padding_end_px16,
                    self.config.axis,
                    self.config.direction,
                );
                min_start = min_start.min(main_start);
                max_end = max_end.max(main_end);
                out.push(PlacedItem {
                    index: idx,
                    key: catalog.key(idx),
                    item_type: catalog.item_type(idx),
                    main_offset_px16: main_start,
                    cross_offset_px16: cross_offset,
                    main_size_px16: rect.main_size_px16,
                    cross_size_px16: cross_size,
                    measured: sizes.is_measured(idx),
                });
            }
        }

        if out.is_empty() {
            return VisibleWindow {
                start_index: 0,
                end_index: 0,
                leading_spacer_px16: total,
                rendered_extent_px16: Px16Sum::ZERO,
                trailing_spacer_px16: Px16Sum::ZERO,
                total_extent_px16: total,
                positioning: PositioningMode::PositionedCanvas,
            };
        }

        // Unstable sort is strictly in-place (zero heap allocations).
        out.sort_unstable_by_key(|p| p.index);
        let start_index = out.first().map_or(0, |p| p.index);
        let end_index = out.last().map_or(0, |p| p.index + 1);

        let leading_spacer = min_start.min(total);
        let rendered_extent = max_end.min(total).saturating_sub(leading_spacer);
        let trailing_spacer = total
            .saturating_sub(leading_spacer)
            .saturating_sub(rendered_extent);

        VisibleWindow {
            start_index,
            end_index,
            leading_spacer_px16: leading_spacer,
            rendered_extent_px16: rendered_extent,
            trailing_spacer_px16: trailing_spacer,
            total_extent_px16: total,
            positioning: PositioningMode::PositionedCanvas,
        }
    }

    fn scroll_target_for_index(
        &self,
        index: usize,
        align: ScrollAlign,
        _sizes: &SizeModel,
        viewport_main_px16: Px16,
        current_scroll_px16: Px16Sum,
    ) -> Option<Px16Sum> {
        let rect = self.item_rect(index)?;
        Some(align_range_target(
            rect.main_offset_px16,
            rect.main_size_px16,
            align,
            viewport_main_px16,
            current_scroll_px16,
            self.total_extent_px16,
            (self.config.padding_start_px16, self.config.padding_end_px16),
        ))
    }

    fn navigate(
        &self,
        current_index: usize,
        direction: NavDirection,
        _sizes: &SizeModel,
        viewport_main_px16: Px16,
    ) -> Option<usize> {
        let len = self.placements.len();
        if len == 0 {
            return None;
        }
        let cur = current_index.min(len - 1);
        let rect = self.item_rect(cur)?;
        let cur_col = (rect.col_start as usize).min(self.active_columns.saturating_sub(1));
        let cur_span = (rect.col_span as usize).clamp(1, self.active_columns - cur_col);
        let cur_mid = rect
            .main_offset_px16
            .saturating_add(Px16Sum(u64::from(rect.main_size_px16.raw()) / 2));

        enum MasonryMove {
            PrevInCol,
            NextInCol,
            ColLower,
            ColHigher,
            PagePrev,
            PageNext,
            Home,
            End,
        }

        let mv = match direction {
            NavDirection::Home => MasonryMove::Home,
            NavDirection::End => MasonryMove::End,
            NavDirection::PageUp => MasonryMove::PagePrev,
            NavDirection::PageDown => MasonryMove::PageNext,
            NavDirection::Up => match self.config.axis {
                Axis::Vertical => MasonryMove::PrevInCol,
                Axis::Horizontal => MasonryMove::ColLower,
            },
            NavDirection::Down => match self.config.axis {
                Axis::Vertical => MasonryMove::NextInCol,
                Axis::Horizontal => MasonryMove::ColHigher,
            },
            NavDirection::Left => match (self.config.axis, self.config.direction) {
                (Axis::Vertical, InlineDirection::Ltr) => MasonryMove::ColLower,
                (Axis::Vertical, InlineDirection::Rtl) => MasonryMove::ColHigher,
                (Axis::Horizontal, InlineDirection::Ltr) => MasonryMove::PrevInCol,
                (Axis::Horizontal, InlineDirection::Rtl) => MasonryMove::NextInCol,
            },
            NavDirection::Right => match (self.config.axis, self.config.direction) {
                (Axis::Vertical, InlineDirection::Ltr) => MasonryMove::ColHigher,
                (Axis::Vertical, InlineDirection::Rtl) => MasonryMove::ColLower,
                (Axis::Horizontal, InlineDirection::Ltr) => MasonryMove::NextInCol,
                (Axis::Horizontal, InlineDirection::Rtl) => MasonryMove::PrevInCol,
            },
        };

        match mv {
            MasonryMove::Home => Some(0),
            MasonryMove::End => Some(len - 1),
            MasonryMove::PrevInCol => {
                let mut res = self.find_prev_in_column(cur, cur_col)?;
                if res == cur && cur_span > 1 {
                    for c in (cur_col + 1)..(cur_col + cur_span) {
                        if let Some(cand) = self.find_prev_in_column(cur, c)
                            && cand != cur
                        {
                            res = cand;
                            break;
                        }
                    }
                }
                Some(res)
            }
            MasonryMove::NextInCol => {
                let mut res = self.find_next_in_column(cur, cur_col)?;
                if res == cur && cur_span > 1 {
                    for c in (cur_col + 1)..(cur_col + cur_span) {
                        if let Some(cand) = self.find_next_in_column(cur, c)
                            && cand != cur
                        {
                            res = cand;
                            break;
                        }
                    }
                }
                Some(res)
            }
            MasonryMove::ColLower => {
                for target_col in (0..cur_col).rev() {
                    if let Some(found) = self.find_nearest_in_column(target_col, cur_mid) {
                        return Some(found);
                    }
                }
                Some(cur)
            }
            MasonryMove::ColHigher => {
                for target_col in (cur_col + cur_span)..self.active_columns {
                    if let Some(found) = self.find_nearest_in_column(target_col, cur_mid) {
                        return Some(found);
                    }
                }
                Some(cur)
            }
            MasonryMove::PagePrev => {
                let target = cur_mid.saturating_sub_px16(viewport_main_px16);
                let cand = self.find_nearest_in_column(cur_col, target).unwrap_or(cur);
                if cand == cur {
                    self.find_prev_in_column(cur, cur_col)
                } else {
                    Some(cand)
                }
            }
            MasonryMove::PageNext => {
                let target = cur_mid.saturating_add_px16(viewport_main_px16);
                let cand = self.find_nearest_in_column(cur_col, target).unwrap_or(cur);
                if cand == cur {
                    self.find_next_in_column(cur, cur_col)
                } else {
                    Some(cand)
                }
            }
        }
    }

    #[inline(always)]
    fn active_columns(&self) -> usize {
        self.active_columns
    }

    #[inline(always)]
    fn is_dirty(&self) -> bool {
        MasonryLayout::is_dirty(self)
    }

    #[inline]
    fn sync_sizes(&mut self, sizes: &SizeModel) {
        self.sync(sizes);
    }

    #[inline]
    fn on_item_measured(&mut self, index: usize, sizes: &SizeModel, max_chunk: usize) -> bool {
        if max_chunk == 0 {
            MasonryLayout::on_item_measured(self, index, sizes);
            true
        } else {
            self.on_item_measured_chunked(index, sizes, max_chunk)
        }
    }

    #[inline]
    fn mark_item_measured(&mut self, index: usize, sizes: &SizeModel) {
        if self.placements.len() != sizes.len() {
            self.placements.resize(sizes.len(), super::MasonryItemRect::default());
            self.mark_dirty_from(0);
        } else if index < sizes.len()
            && (self.is_dirty() || self.placements[index].main_size_px16 != sizes.size_of(index))
        {
            self.mark_dirty_from(index);
        }
    }

    #[inline]
    fn recompute_chunk(&mut self, sizes: &SizeModel, max_chunk: usize) -> bool {
        if max_chunk == 0 {
            self.flush_dirty(sizes);
            true
        } else {
            MasonryLayout::recompute_chunk(self, sizes, max_chunk)
        }
    }

    #[inline]
    fn on_prepend(&mut self, count: usize, sizes: &SizeModel) {
        self.prepend_preserving_columns(count, sizes);
    }

    #[inline]
    fn on_insert_at(&mut self, index: usize, count: usize, sizes: &SizeModel) {
        self.insert_at(index, count, sizes);
    }

    #[inline]
    fn on_remove_at(&mut self, index: usize, count: usize, sizes: &SizeModel) {
        self.remove_at(index, count, sizes);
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
        crate::layout::handle_multi_column_cross_resize(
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
        MasonryLayout::set_item_span(self, index, span, sizes);
    }

    #[inline]
    fn set_spans_from_provider(&mut self, provider: &dyn ItemSpanProvider, sizes: &SizeModel) {
        MasonryLayout::set_spans_from_provider(self, provider, sizes);
    }

    #[inline]
    fn clear_spans(&mut self, sizes: &SizeModel) {
        struct UnitSpan;
        impl ItemSpanProvider for UnitSpan {
            fn col_span(&self, _index: usize, _columns: usize) -> usize {
                1
            }
        }
        MasonryLayout::set_spans_from_provider(self, &UnitSpan, sizes);
    }
}
