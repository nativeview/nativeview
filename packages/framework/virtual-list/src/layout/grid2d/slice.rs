//! Dual-axis O(log R + log C) visibility slicing for [`super::Grid2DLayout`].

use crate::fenwick::FenwickSizeTree;
use crate::layout::InlineDirection;
use crate::layout::grid2d::Grid2DLayout;
use crate::layout::grid2d::types::{
    AxisSlice, CellCoord, CellPin, Grid2DWindow, PlacedCell, Viewport2D, VisibleWindow2D,
};
use crate::px::{Px16, Px16Sum};

/// Maps a logical inline-start X offset (`logical_x`, width `width`) into physical canvas X
/// coordinates inside `0..total_width`, mirroring from the right edge in [`InlineDirection::Rtl`]
/// to match [`crate::layout::PlacedItem::visual_main_offset`].
#[inline(always)]
pub(super) const fn physical_x(
    direction: InlineDirection,
    total_width: Px16Sum,
    logical_x: Px16Sum,
    width: Px16,
) -> Px16Sum {
    match direction {
        InlineDirection::Ltr => logical_x,
        InlineDirection::Rtl => total_width
            .saturating_sub(logical_x)
            .saturating_sub_px16(width),
    }
}

impl Grid2DLayout {
    /// Computes the dual-axis visible row/column ranges, frozen extents, and conserved spacers in
    /// **O(log R + log C)** time with **zero heap allocations** (without materializing cells).
    pub fn compute_window(&self, viewport: &Viewport2D) -> Grid2DWindow {
        let fr = self.frozen_rows();
        let fc = self.frozen_cols();
        let frozen_h = self.frozen_rows_extent();
        let frozen_w = self.frozen_cols_extent();

        let row_slice = slice_axis(
            &self.row_tree,
            self.config.default_row_height_px16,
            self.config.row_gap_px16,
            self.config.padding_top_px16,
            self.config.padding_bottom_px16,
            fr,
            frozen_h,
            viewport.scroll_y_px16,
            viewport.viewport_height_px16,
            viewport.overscan_rows,
            viewport.extra_rows_before_px16,
            viewport.extra_rows_after_px16,
        );
        let col_slice = slice_axis(
            &self.col_tree,
            self.config.default_col_width_px16,
            self.config.col_gap_px16,
            self.config.padding_left_px16,
            self.config.padding_right_px16,
            fc,
            frozen_w,
            viewport.scroll_x_px16,
            viewport.viewport_width_px16,
            viewport.overscan_cols,
            viewport.extra_cols_before_px16,
            viewport.extra_cols_after_px16,
        );

        VisibleWindow2D {
            rows: row_slice,
            cols: col_slice,
            frozen_rows: fr,
            frozen_cols: fc,
            frozen_rows_extent_px16: frozen_h,
            frozen_cols_extent_px16: frozen_w,
        }
    }

    /// Computes visible scrollable cells (`out_cells`) and frozen header/column/corner cells
    /// (`out_frozen`) in **O(log R + log C + V_r × V_c)** with **zero heap allocations**.
    pub fn compute_visible(
        &self,
        viewport: &Viewport2D,
        out_cells: &mut Vec<PlacedCell>,
        out_frozen: &mut Vec<PlacedCell>,
    ) -> VisibleWindow2D {
        out_cells.clear();
        out_frozen.clear();

        let window = self.compute_window(viewport);
        let fr = window.frozen_rows;
        let fc = window.frozen_cols;
        let row_slice = window.rows;
        let col_slice = window.cols;

        let pad_t = Px16Sum::from_px16(self.config.padding_top_px16);
        let pad_l = Px16Sum::from_px16(self.config.padding_left_px16);
        let row_gap = self.config.row_gap_px16;
        let col_gap = self.config.col_gap_px16;
        let dir = self.config.direction;
        let total_w = col_slice.total_extent_px16;

        // 1. Frozen corner cells (0..fr × 0..fc).
        if fr > 0 && fc > 0 {
            let mut y = pad_t;
            for r in 0..fr {
                let rh = self.row_height(r);
                let rm = self.row_tree.is_measured(r);
                let py = if viewport.scroll_y_px16 > pad_t {
                    viewport.scroll_y_px16.saturating_add(y.saturating_sub(pad_t))
                } else {
                    y
                };
                let mut x = pad_l;
                for c in 0..fc {
                    let cw = self.col_width(c);
                    let cm = self.col_tree.is_measured(c);
                    let logical_px = if viewport.scroll_x_px16 > pad_l {
                        viewport.scroll_x_px16.saturating_add(x.saturating_sub(pad_l))
                    } else {
                        x
                    };
                    let phys_x = physical_x(dir, total_w, x, cw);
                    let phys_px = physical_x(dir, total_w, logical_px, cw);
                    out_frozen.push(PlacedCell {
                        coord: CellCoord::new(r, c),
                        pin: CellPin::FrozenCorner,
                        x_px16: phys_x,
                        y_px16: y,
                        pinned_x_px16: phys_px,
                        pinned_y_px16: py,
                        width_px16: cw,
                        height_px16: rh,
                        row_measured: rm,
                        col_measured: cm,
                    });
                    x = x.saturating_add_px16(cw).saturating_add_px16(col_gap);
                }
                y = y.saturating_add_px16(rh).saturating_add_px16(row_gap);
            }
        }

        // 2. Frozen leading header rows across visible scrollable columns.
        if fr > 0 && col_slice.start_index < col_slice.end_index {
            let mut y = pad_t;
            for r in 0..fr {
                let rh = self.row_height(r);
                let rm = self.row_tree.is_measured(r);
                let py = if viewport.scroll_y_px16 > pad_t {
                    viewport.scroll_y_px16.saturating_add(y.saturating_sub(pad_t))
                } else {
                    y
                };
                let mut x = col_slice.leading_spacer_px16;
                for c in col_slice.start_index..col_slice.end_index {
                    let cw = self.col_width(c);
                    let cm = self.col_tree.is_measured(c);
                    let phys_x = physical_x(dir, total_w, x, cw);
                    out_frozen.push(PlacedCell {
                        coord: CellCoord::new(r, c),
                        pin: CellPin::FrozenRow,
                        x_px16: phys_x,
                        y_px16: y,
                        pinned_x_px16: phys_x,
                        pinned_y_px16: py,
                        width_px16: cw,
                        height_px16: rh,
                        row_measured: rm,
                        col_measured: cm,
                    });
                    x = x.saturating_add_px16(cw).saturating_add_px16(col_gap);
                }
                y = y.saturating_add_px16(rh).saturating_add_px16(row_gap);
            }
        }

        // 3. Frozen leading columns across visible scrollable rows.
        if fc > 0 && row_slice.start_index < row_slice.end_index {
            let mut y = row_slice.leading_spacer_px16;
            for r in row_slice.start_index..row_slice.end_index {
                let rh = self.row_height(r);
                let rm = self.row_tree.is_measured(r);
                let mut x = pad_l;
                for c in 0..fc {
                    let cw = self.col_width(c);
                    let cm = self.col_tree.is_measured(c);
                    let logical_px = if viewport.scroll_x_px16 > pad_l {
                        viewport.scroll_x_px16.saturating_add(x.saturating_sub(pad_l))
                    } else {
                        x
                    };
                    let phys_x = physical_x(dir, total_w, x, cw);
                    let phys_px = physical_x(dir, total_w, logical_px, cw);
                    out_frozen.push(PlacedCell {
                        coord: CellCoord::new(r, c),
                        pin: CellPin::FrozenCol,
                        x_px16: phys_x,
                        y_px16: y,
                        pinned_x_px16: phys_px,
                        pinned_y_px16: y,
                        width_px16: cw,
                        height_px16: rh,
                        row_measured: rm,
                        col_measured: cm,
                    });
                    x = x.saturating_add_px16(cw).saturating_add_px16(col_gap);
                }
                y = y.saturating_add_px16(rh).saturating_add_px16(row_gap);
            }
        }

        // 4. Scrollable body cells (visible scrollable rows × visible scrollable cols).
        if row_slice.start_index < row_slice.end_index
            && col_slice.start_index < col_slice.end_index
        {
            let mut y = row_slice.leading_spacer_px16;
            for r in row_slice.start_index..row_slice.end_index {
                let rh = self.row_height(r);
                let rm = self.row_tree.is_measured(r);
                let mut x = col_slice.leading_spacer_px16;
                for c in col_slice.start_index..col_slice.end_index {
                    let cw = self.col_width(c);
                    let cm = self.col_tree.is_measured(c);
                    let phys_x = physical_x(dir, total_w, x, cw);
                    out_cells.push(PlacedCell {
                        coord: CellCoord::new(r, c),
                        pin: CellPin::Scrollable,
                        x_px16: phys_x,
                        y_px16: y,
                        pinned_x_px16: phys_x,
                        pinned_y_px16: y,
                        width_px16: cw,
                        height_px16: rh,
                        row_measured: rm,
                        col_measured: cm,
                    });
                    x = x.saturating_add_px16(cw).saturating_add_px16(col_gap);
                }
                y = y.saturating_add_px16(rh).saturating_add_px16(row_gap);
            }
        }

        window
    }
}

#[inline]
pub(super) fn axis_total_extent(
    tree: &FenwickSizeTree,
    default_est: Px16,
    gap: Px16,
    pad_start: Px16,
    pad_end: Px16,
) -> Px16Sum {
    let len = tree.len();
    let pad = u64::from(pad_start.raw()).saturating_add(u64::from(pad_end.raw()));
    if len == 0 {
        return Px16Sum(pad);
    }
    let gaps = (len.saturating_sub(1) as u64).saturating_mul(u64::from(gap.raw()));
    tree.total_extent(default_est)
        .saturating_add(Px16Sum(gaps))
        .saturating_add(Px16Sum(pad))
}

#[allow(clippy::too_many_arguments)]
fn slice_axis(
    tree: &FenwickSizeTree,
    default_est: Px16,
    gap: Px16,
    pad_start_px: Px16,
    pad_end_px: Px16,
    frozen_count: usize,
    frozen_extent: Px16Sum,
    scroll: Px16Sum,
    viewport_extent: Px16,
    overscan_count: usize,
    extra_before_px16: Px16,
    extra_after_px16: Px16,
) -> AxisSlice {
    let len = tree.len();
    let total = axis_total_extent(tree, default_est, gap, pad_start_px, pad_end_px);
    let pad_start = Px16Sum::from_px16(pad_start_px);
    let pad_end = Px16Sum::from_px16(pad_end_px);

    if len == 0 || frozen_count >= len {
        return AxisSlice {
            start_index: frozen_count.min(len),
            end_index: frozen_count.min(len),
            leading_spacer_px16: if len == 0 { pad_start } else { total },
            rendered_extent_px16: Px16Sum::ZERO,
            trailing_spacer_px16: if len == 0 { pad_end } else { Px16Sum::ZERO },
            total_extent_px16: total,
        };
    }

    let visible_start = if frozen_count > 0 {
        scroll.max(pad_start).saturating_add(frozen_extent)
    } else {
        scroll
    };
    let visible_end = scroll.saturating_add_px16(viewport_extent);

    if visible_end < visible_start || (visible_end == visible_start && frozen_count > 0) {
        return AxisSlice {
            start_index: frozen_count,
            end_index: frozen_count,
            leading_spacer_px16: total,
            rendered_extent_px16: Px16Sum::ZERO,
            trailing_spacer_px16: Px16Sum::ZERO,
            total_extent_px16: total,
        };
    }

    let search_start = visible_start.saturating_sub(pad_start);
    let (mut first, raw_off) = tree.lower_bound_with_gap(search_start, default_est, gap);
    if first < len {
        let end = pad_start
            .saturating_add(raw_off)
            .saturating_add_px16(tree.size_of(first, default_est));
        if end <= visible_start && visible_start > pad_start {
            first += 1;
        }
    }
    first = first.max(frozen_count);

    if visible_end <= pad_start && !(viewport_extent == Px16::ZERO && visible_end == pad_start && frozen_count == 0)
    {
        return AxisSlice {
            start_index: first.min(len),
            end_index: first.min(len),
            leading_spacer_px16: total,
            rendered_extent_px16: Px16Sum::ZERO,
            trailing_spacer_px16: Px16Sum::ZERO,
            total_extent_px16: total,
        };
    }

    let search_end = visible_end.saturating_sub(pad_start);
    let (mut last_excl, last_off) = tree.lower_bound_with_gap(search_end, default_est, gap);
    if last_excl < len && pad_start.saturating_add(last_off) < visible_end {
        last_excl += 1;
    }
    if viewport_extent == Px16::ZERO
        && frozen_count == 0
        && last_excl == first
        && first < len
    {
        let first_gap = (first as u64).saturating_mul(u64::from(gap.raw()));
        let first_start = pad_start
            .saturating_add(tree.offset_of(first, default_est))
            .saturating_add(Px16Sum(first_gap));
        if first_start <= visible_end {
            last_excl = (first + 1).min(len);
        }
    }

    if first >= len || first >= last_excl {
        return AxisSlice {
            start_index: first.min(len),
            end_index: first.min(len),
            leading_spacer_px16: total,
            rendered_extent_px16: Px16Sum::ZERO,
            trailing_spacer_px16: Px16Sum::ZERO,
            total_extent_px16: total,
        };
    }

    let mut start_index = first.saturating_sub(overscan_count).max(frozen_count);
    let mut end_index = last_excl.saturating_add(overscan_count).min(len);
    if extra_before_px16.raw() > 0 && start_index > frozen_count {
        let ext_start = visible_start.saturating_sub_px16(extra_before_px16);
        let s_start = ext_start.saturating_sub(pad_start);
        let (mut p_first, p_off) = tree.lower_bound_with_gap(s_start, default_est, gap);
        if p_first < len {
            let end = pad_start
                .saturating_add(p_off)
                .saturating_add_px16(tree.size_of(p_first, default_est));
            if end <= ext_start && ext_start > pad_start {
                p_first += 1;
            }
        }
        start_index = start_index.min(p_first.max(frozen_count));
    }
    if extra_after_px16.raw() > 0 && end_index < len {
        let ext_end = visible_end.saturating_add_px16(extra_after_px16);
        if ext_end > pad_start {
            let s_end = ext_end.saturating_sub(pad_start);
            let (mut p_last, p_off) = tree.lower_bound_with_gap(s_end, default_est, gap);
            if p_last < len && pad_start.saturating_add(p_off) < ext_end {
                p_last += 1;
            }
            end_index = end_index.max(p_last.min(len));
        }
    }

    let leading_gap = (start_index as u64).saturating_mul(u64::from(gap.raw()));
    let leading_spacer = pad_start
        .saturating_add(tree.offset_of(start_index, default_est))
        .saturating_add(Px16Sum(leading_gap));

    let last_idx = end_index - 1;
    let last_gap = (last_idx as u64).saturating_mul(u64::from(gap.raw()));
    let last_end = pad_start
        .saturating_add(tree.offset_of(last_idx, default_est))
        .saturating_add(Px16Sum(last_gap))
        .saturating_add_px16(tree.size_of(last_idx, default_est));

    let rendered_extent = last_end.saturating_sub(leading_spacer);
    let trailing_spacer = total
        .saturating_sub(leading_spacer)
        .saturating_sub(rendered_extent);

    AxisSlice {
        start_index,
        end_index,
        leading_spacer_px16: leading_spacer,
        rendered_extent_px16: rendered_extent,
        trailing_spacer_px16: trailing_spacer,
        total_extent_px16: total,
    }
}
