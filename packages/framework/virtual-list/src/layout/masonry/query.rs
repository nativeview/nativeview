//! [`VirtualLayout`] queries and 2D spatial keyboard navigation for [`super::MasonryLayout`].

use crate::layout::masonry::MasonryLayout;
use crate::layout::{
    Axis, Direction, ItemCatalog, NavDirection, PlacedItem, PositioningMode, ScrollAlign,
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
            for cand_pos in [pos.saturating_sub(1), pos] {
                if let Some(e) = entries.get(cand_pos) {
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
                    }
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
            if pos > 0 {
                let e = entries[pos - 1];
                let idx = e.item_index as usize;
                let rect = self.placements[idx];
                let c0 = rect.col_start as usize;
                let c1 = c0 + rect.col_span as usize;
                if cur_col >= c0
                    && cur_col < c1
                    && best.is_none_or(|(_, end)| e.main_end > end)
                {
                    *best = Some((idx, e.main_end));
                }
            }
        };

        consider_col(cur_col, &mut best);
        if self.has_multi_span {
            for c in 0..self.active_columns {
                if c != cur_col {
                    consider_col(c, &mut best);
                }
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
            if let Some(e) = entries.get(pos) {
                let idx = e.item_index as usize;
                let rect = self.placements[idx];
                let c0 = rect.col_start as usize;
                let c1 = c0 + rect.col_span as usize;
                if cur_col >= c0
                    && cur_col < c1
                    && best.is_none_or(|(_, st)| e.main_start < st)
                {
                    *best = Some((idx, e.main_start));
                }
            }
        };

        consider_col(cur_col, &mut best);
        if self.has_multi_span {
            for c in 0..self.active_columns {
                if c != cur_col {
                    consider_col(c, &mut best);
                }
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
    fn direction(&self) -> Direction {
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
        let rect = self.placements[index];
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
        let pad_end = Px16Sum::from_px16(self.config.padding_end_px16);

        if len == 0 {
            return VisibleWindow {
                start_index: 0,
                end_index: 0,
                leading_spacer_px16: pad_start,
                rendered_extent_px16: Px16Sum::ZERO,
                trailing_spacer_px16: pad_end,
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
        let rect = self.placements.get(index)?;
        Some(align_range_target(
            rect.main_offset_px16,
            rect.main_size_px16,
            align,
            viewport_main_px16,
            current_scroll_px16,
            self.total_extent_px16,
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
        let rect = self.placements[cur];
        let cur_col = rect.col_start as usize;
        let cur_span = rect.col_span as usize;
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
                (Axis::Vertical, Direction::Ltr) => MasonryMove::ColLower,
                (Axis::Vertical, Direction::Rtl) => MasonryMove::ColHigher,
                (Axis::Horizontal, Direction::Ltr) => MasonryMove::PrevInCol,
                (Axis::Horizontal, Direction::Rtl) => MasonryMove::NextInCol,
            },
            NavDirection::Right => match (self.config.axis, self.config.direction) {
                (Axis::Vertical, Direction::Ltr) => MasonryMove::ColHigher,
                (Axis::Vertical, Direction::Rtl) => MasonryMove::ColLower,
                (Axis::Horizontal, Direction::Ltr) => MasonryMove::NextInCol,
                (Axis::Horizontal, Direction::Rtl) => MasonryMove::PrevInCol,
            },
        };

        match mv {
            MasonryMove::Home => Some(0),
            MasonryMove::End => Some(len - 1),
            MasonryMove::PrevInCol => self.find_prev_in_column(cur, cur_col),
            MasonryMove::NextInCol => self.find_next_in_column(cur, cur_col),
            MasonryMove::ColLower => {
                if cur_col == 0 {
                    Some(cur)
                } else {
                    self.find_nearest_in_column(cur_col - 1, cur_mid)
                        .or(Some(cur))
                }
            }
            MasonryMove::ColHigher => {
                let target_col = cur_col + cur_span;
                if target_col >= self.active_columns {
                    Some(cur)
                } else {
                    self.find_nearest_in_column(target_col, cur_mid)
                        .or(Some(cur))
                }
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
}
