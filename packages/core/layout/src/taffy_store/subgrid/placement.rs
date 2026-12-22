//! Zero-alloc CSS Grid auto-placement algorithm with CSS Grid Level 2 §2.1 subgrid clamping.

use taffy::geometry::{AbsoluteAxis, Line};
use taffy::style::GridAutoFlow;

use super::types::{
    MAX_OZ_LINE, MIN_OZ_LINE, OzPlacement, SubPlacement, TrackCounts, placement_indefinite_span,
    placement_is_definite, placement_resolve_definite,
};

const CELL_UNOCCUPIED: u8 = 0;
const CELL_DEFINITE: u8 = 1;
const CELL_AUTO: u8 = 2;

/// Flat reusable occupancy grid backed by two caller-owned `Vec<u8>` scratch buffers.
pub(super) struct OccupancyGrid<'a> {
    cells: &'a mut Vec<u8>,
    scratch: &'a mut Vec<u8>,
    pub(super) col_counts: TrackCounts,
    pub(super) row_counts: TrackCounts,
}

impl<'a> OccupancyGrid<'a> {
    pub(super) fn new(
        cells: &'a mut Vec<u8>,
        scratch: &'a mut Vec<u8>,
        col_counts: TrackCounts,
        row_counts: TrackCounts,
    ) -> Self {
        let total = col_counts.len().saturating_mul(row_counts.len());
        cells.clear();
        cells.resize(total, CELL_UNOCCUPIED);
        Self {
            cells,
            scratch,
            col_counts,
            row_counts,
        }
    }

    #[inline(always)]
    pub(super) fn track_counts(&self, axis: AbsoluteAxis) -> TrackCounts {
        match axis {
            AbsoluteAxis::Horizontal => self.col_counts,
            AbsoluteAxis::Vertical => self.row_counts,
        }
    }

    #[inline(always)]
    fn cols(&self) -> usize {
        self.col_counts.len()
    }

    #[inline(always)]
    fn rows(&self) -> usize {
        self.row_counts.len()
    }

    #[inline(always)]
    fn get(&self, row: usize, col: usize) -> u8 {
        self.cells[row * self.cols() + col]
    }

    #[inline(always)]
    fn set(&mut self, row: usize, col: usize, state: u8) {
        let cols = self.cols();
        self.cells[row * cols + col] = state;
    }

    pub(super) fn column_is_occupied(&self, col: usize) -> bool {
        let cols = self.cols();
        let rows = self.rows();
        if col >= cols {
            return false;
        }
        (0..rows).any(|r| self.cells[r * cols + col] != CELL_UNOCCUPIED)
    }

    pub(super) fn row_is_occupied(&self, row: usize) -> bool {
        let cols = self.cols();
        if row >= self.rows() {
            return false;
        }
        self.cells[row * cols..(row + 1) * cols]
            .iter()
            .any(|&c| c != CELL_UNOCCUPIED)
    }

    fn expand_to_fit(&mut self, col_span: Line<i16>, row_span: Line<i16>) {
        let add_neg_col = ((-col_span.start).max(0) as u16)
            .saturating_sub(self.col_counts.negative_implicit);
        let add_pos_col = ((col_span.end - self.col_counts.explicit as i16).max(0) as u16)
            .saturating_sub(self.col_counts.positive_implicit);
        let add_neg_row = ((-row_span.start).max(0) as u16)
            .saturating_sub(self.row_counts.negative_implicit);
        let add_pos_row = ((row_span.end - self.row_counts.explicit as i16).max(0) as u16)
            .saturating_sub(self.row_counts.positive_implicit);
        if add_neg_col == 0 && add_pos_col == 0 && add_neg_row == 0 && add_pos_row == 0 {
            return;
        }
        let old_cols = self.cols();
        let old_rows = self.rows();
        let new_col_counts = TrackCounts {
            negative_implicit: self.col_counts.negative_implicit + add_neg_col,
            explicit: self.col_counts.explicit,
            positive_implicit: self.col_counts.positive_implicit + add_pos_col,
        };
        let new_row_counts = TrackCounts {
            negative_implicit: self.row_counts.negative_implicit + add_neg_row,
            explicit: self.row_counts.explicit,
            positive_implicit: self.row_counts.positive_implicit + add_pos_row,
        };
        let new_cols = new_col_counts.len();
        let new_rows = new_row_counts.len();
        self.scratch.clear();
        self.scratch
            .resize(new_cols.saturating_mul(new_rows), CELL_UNOCCUPIED);
        let col_shift = add_neg_col as usize;
        let row_shift = add_neg_row as usize;
        for r in 0..old_rows {
            let src_start = r * old_cols;
            let dst_start = (r + row_shift) * new_cols + col_shift;
            self.scratch[dst_start..dst_start + old_cols]
                .copy_from_slice(&self.cells[src_start..src_start + old_cols]);
        }
        core::mem::swap(self.cells, self.scratch);
        self.col_counts = new_col_counts;
        self.row_counts = new_row_counts;
    }

    fn mark_area(&mut self, col_span: Line<i16>, row_span: Line<i16>, state: u8) {
        self.expand_to_fit(col_span, row_span);
        let c0 = (col_span.start + self.col_counts.negative_implicit as i16).max(0) as usize;
        let c1 = (col_span.end + self.col_counts.negative_implicit as i16).max(0) as usize;
        let r0 = (row_span.start + self.row_counts.negative_implicit as i16).max(0) as usize;
        let r1 = (row_span.end + self.row_counts.negative_implicit as i16).max(0) as usize;
        for r in r0..r1.min(self.rows()) {
            for c in c0..c1.min(self.cols()) {
                self.set(r, c, state);
            }
        }
    }

    fn auto_placement_cursor(&self, primary_axis: AbsoluteAxis, secondary_oz: i16) -> Option<i16> {
        let sec_counts = self.track_counts(primary_axis.other_axis());
        let sec_idx = secondary_oz + sec_counts.negative_implicit as i16;
        if sec_idx < 0 || (sec_idx as usize) >= sec_counts.len() {
            return None;
        }
        let sec_idx = sec_idx as usize;
        let pri_counts = self.track_counts(primary_axis);
        for p in (0..pri_counts.len()).rev() {
            let state = match primary_axis {
                AbsoluteAxis::Horizontal => self.get(sec_idx, p),
                AbsoluteAxis::Vertical => self.get(p, sec_idx),
            };
            if state == CELL_AUTO {
                return Some((p as i16) - (pri_counts.negative_implicit as i16) + 1);
            }
        }
        None
    }

    fn line_area_collision_jump(
        &self,
        primary_axis: AbsoluteAxis,
        primary_span: Line<i16>,
        secondary_span: Line<i16>,
    ) -> Option<i16> {
        let pri_counts = self.track_counts(primary_axis);
        let sec_counts = self.track_counts(primary_axis.other_axis());
        let p0 = (primary_span.start + pri_counts.negative_implicit as i16).max(0) as usize;
        let p1 = (primary_span.end + pri_counts.negative_implicit as i16)
            .max(0)
            .min(pri_counts.len() as i16) as usize;
        let s0 = (secondary_span.start + sec_counts.negative_implicit as i16).max(0) as usize;
        let s1 = (secondary_span.end + sec_counts.negative_implicit as i16)
            .max(0)
            .min(sec_counts.len() as i16) as usize;
        if p0 >= p1 || s0 >= s1 {
            return None;
        }
        for p in (p0..p1).rev() {
            for s in s0..s1 {
                let cell = match primary_axis {
                    AbsoluteAxis::Horizontal => self.get(s, p),
                    AbsoluteAxis::Vertical => self.get(p, s),
                };
                if cell != CELL_UNOCCUPIED {
                    return Some((p as i16) - (pri_counts.negative_implicit as i16) + 1);
                }
            }
        }
        None
    }

    fn occupied_track_jump(&self, axis: AbsoluteAxis, span: Line<i16>) -> Option<i16> {
        let counts = self.track_counts(axis);
        let t0 = (span.start + counts.negative_implicit as i16).max(0) as usize;
        let t1 = (span.end + counts.negative_implicit as i16)
            .max(0)
            .min(counts.len() as i16) as usize;
        if t0 >= t1 {
            return None;
        }
        for t in (t0..t1).rev() {
            let occupied = match axis {
                AbsoluteAxis::Horizontal => self.column_is_occupied(t),
                AbsoluteAxis::Vertical => self.row_is_occupied(t),
            };
            if occupied {
                return Some((t as i16) - (counts.negative_implicit as i16) + 1);
            }
        }
        None
    }
}

/// Clamps an OriginZero span to `[0, track_count]` preserving span `>= 1` (CSS Grid 2 §2.1).
#[inline]
pub(super) fn clamp_subgrid_span(span: Line<i16>, track_count: u16) -> Line<i16> {
    let max_line = track_count.max(1) as i16;
    let s = span.start.clamp(0, max_line - 1);
    let e = span.end.clamp(s + 1, max_line);
    Line { start: s, end: e }
}

#[inline]
fn clamp_limited_grid(span: Line<i16>) -> Line<i16> {
    let s = span.start.clamp(MIN_OZ_LINE, MAX_OZ_LINE - 1);
    let e = span.end.clamp(s + 1, MAX_OZ_LINE);
    Line { start: s, end: e }
}

#[inline]
fn clamp_axis_span(span: Line<i16>, clamp_count: Option<u16>) -> Line<i16> {
    match clamp_count {
        Some(n) => clamp_subgrid_span(span, n),
        None => clamp_limited_grid(span),
    }
}

#[inline]
fn resolve_indefinite_span(start: i16, span: u16) -> Line<i16> {
    let end = (start as i32 + span as i32).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    Line { start, end }
}

/// Estimates initial `TrackCounts` before placement, locking any subgridded axis to its adopted
/// explicit track count (`negative_implicit = 0, positive_implicit = 0`).
pub(super) fn estimate_track_counts(
    explicit_cols: u16,
    explicit_rows: u16,
    placements: &[SubPlacement],
    clamp_cols: Option<u16>,
    clamp_rows: Option<u16>,
) -> (TrackCounts, TrackCounts) {
    let col_counts = match clamp_cols {
        Some(n) => TrackCounts {
            negative_implicit: 0,
            explicit: n.max(1),
            positive_implicit: 0,
        },
        None => estimate_axis(explicit_cols, placements.iter().map(|p| p.col)),
    };
    let row_counts = match clamp_rows {
        Some(n) => TrackCounts {
            negative_implicit: 0,
            explicit: n.max(1),
            positive_implicit: 0,
        },
        None => estimate_axis(explicit_rows, placements.iter().map(|p| p.row)),
    };
    (col_counts, row_counts)
}

fn estimate_axis(explicit: u16, iter: impl Iterator<Item = Line<OzPlacement>>) -> TrackCounts {
    let mut neg: u16 = 0;
    let mut pos: u16 = 0;
    let mut max_indef: u16 = 0;
    for p in iter {
        if placement_is_definite(p) {
            let s = clamp_limited_grid(placement_resolve_definite(p));
            if s.start < 0 {
                neg = neg.max(s.start.unsigned_abs());
            }
            if s.end > explicit as i16 {
                pos = pos.max((s.end - explicit as i16) as u16);
            }
        } else {
            max_indef = max_indef.max(placement_indefinite_span(p));
        }
    }
    let total = (neg as usize) + (explicit as usize) + (pos as usize);
    if (max_indef as usize) > total {
        pos = pos.saturating_add((max_indef as usize - total) as u16);
    }
    TrackCounts {
        negative_implicit: neg,
        explicit,
        positive_implicit: pos,
    }
}

/// Places grid items using CSS Grid auto-placement with optional subgrid clamping per axis.
pub(super) fn place_grid_items(
    grid: &mut OccupancyGrid<'_>,
    placements: &[SubPlacement],
    flow: GridAutoFlow,
    clamp_cols: Option<u16>,
    clamp_rows: Option<u16>,
    mut record: impl FnMut(usize, Line<i16>, Line<i16>),
) {
    let primary_axis = flow.primary_axis();
    let secondary_axis = primary_axis.other_axis();
    let clamp_pri = match primary_axis {
        AbsoluteAxis::Horizontal => clamp_cols,
        AbsoluteAxis::Vertical => clamp_rows,
    };
    let clamp_sec = match secondary_axis {
        AbsoluteAxis::Horizontal => clamp_cols,
        AbsoluteAxis::Vertical => clamp_rows,
    };
    let axis_p = |p: SubPlacement, axis: AbsoluteAxis| match axis {
        AbsoluteAxis::Horizontal => p.col,
        AbsoluteAxis::Vertical => p.row,
    };
    let mut commit = |grid: &mut OccupancyGrid<'_>,
                      idx: usize,
                      pri: Line<i16>,
                      sec: Line<i16>,
                      state: u8| {
        let pri = clamp_axis_span(pri, clamp_pri);
        let sec = clamp_axis_span(sec, clamp_sec);
        let (col, row) = match primary_axis {
            AbsoluteAxis::Horizontal => (pri, sec),
            AbsoluteAxis::Vertical => (sec, pri),
        };
        grid.mark_area(col, row, state);
        record(idx, col, row);
        (pri, sec)
    };

    // Step 1: Definite in both axes.
    for (i, &p) in placements.iter().enumerate() {
        if placement_is_definite(p.col) && placement_is_definite(p.row) {
            let pri = placement_resolve_definite(axis_p(p, primary_axis));
            let sec = placement_resolve_definite(axis_p(p, secondary_axis));
            commit(grid, i, pri, sec, CELL_DEFINITE);
        }
    }

    // Step 2: Definite in secondary axis only.
    for (i, &p) in placements.iter().enumerate() {
        let pri_p = axis_p(p, primary_axis);
        let sec_p = axis_p(p, secondary_axis);
        if !placement_is_definite(sec_p) || placement_is_definite(pri_p) {
            continue;
        }
        let sec_span = clamp_axis_span(placement_resolve_definite(sec_p), clamp_sec);
        let pri_start = grid.track_counts(primary_axis).implicit_start_line();
        let mut pos = if flow.is_dense() {
            pri_start
        } else {
            grid.auto_placement_cursor(primary_axis, sec_span.start)
                .unwrap_or(pri_start)
        };
        let pri_len = placement_indefinite_span(pri_p);
        let pri_span = loop {
            if let Some(max_pri) = clamp_pri
                && pos >= max_pri as i16
            {
                break clamp_subgrid_span(resolve_indefinite_span(pos, pri_len), max_pri);
            }
            let cand = resolve_indefinite_span(pos, pri_len);
            if let Some(max_pri) = clamp_pri
                && cand.end > max_pri as i16
            {
                break clamp_subgrid_span(cand, max_pri);
            }
            match grid.line_area_collision_jump(primary_axis, cand, sec_span) {
                None => break cand,
                Some(next) => pos = next,
            }
        };
        commit(grid, i, pri_span, sec_span, CELL_AUTO);
    }

    // Step 4: Remaining items.
    let start_cursor = (
        grid.track_counts(primary_axis).implicit_start_line(),
        grid.track_counts(secondary_axis).implicit_start_line(),
    );
    let mut cursor = start_cursor;

    for (i, &p) in placements.iter().enumerate() {
        let pri_p = axis_p(p, primary_axis);
        let sec_p = axis_p(p, secondary_axis);
        if placement_is_definite(sec_p) {
            continue;
        }
        let sec_len = placement_indefinite_span(sec_p);
        let pri_start_line = grid.track_counts(primary_axis).implicit_start_line();
        let pri_end_line = grid.track_counts(primary_axis).implicit_end_line();
        let sec_start_line = grid.track_counts(secondary_axis).implicit_start_line();
        let (mut pri_idx, mut sec_idx) = cursor;

        let (pri_span, sec_span) = if placement_is_definite(pri_p) {
            let pri_span = clamp_axis_span(placement_resolve_definite(pri_p), clamp_pri);
            sec_idx = if flow.is_dense() {
                sec_start_line
            } else if pri_span.start < pri_idx {
                sec_idx.saturating_add(1)
            } else {
                sec_idx
            };
            let sec_span = loop {
                if let Some(max_sec) = clamp_sec
                    && sec_idx >= max_sec as i16
                {
                    break clamp_subgrid_span(resolve_indefinite_span(sec_idx, sec_len), max_sec);
                }
                let cand = resolve_indefinite_span(sec_idx, sec_len);
                if let Some(max_sec) = clamp_sec
                    && cand.end > max_sec as i16
                {
                    break clamp_subgrid_span(cand, max_sec);
                }
                match grid.line_area_collision_jump(secondary_axis, cand, pri_span) {
                    None => break cand,
                    Some(next) => sec_idx = next,
                }
            };
            (pri_span, sec_span)
        } else {
            let pri_len = placement_indefinite_span(pri_p);
            let spans_all_pri = (pri_len as usize) >= grid.track_counts(primary_axis).len().max(1);
            loop {
                if let Some(max_sec) = clamp_sec
                    && sec_idx >= max_sec as i16
                {
                    let ps = clamp_axis_span(
                        resolve_indefinite_span(pri_start_line, pri_len),
                        clamp_pri,
                    );
                    let ss = clamp_subgrid_span(resolve_indefinite_span(sec_idx, sec_len), max_sec);
                    break (ps, ss);
                }
                let ps = resolve_indefinite_span(pri_idx, pri_len);
                let ss = resolve_indefinite_span(sec_idx, sec_len);
                if ps.end > pri_end_line {
                    if pri_idx == pri_start_line {
                        break (ps, ss);
                    }
                    sec_idx = sec_idx.saturating_add(1);
                    pri_idx = pri_start_line;
                    continue;
                }
                if let Some(max_sec) = clamp_sec
                    && ss.end > max_sec as i16
                {
                    break (ps, clamp_subgrid_span(ss, max_sec));
                }
                if spans_all_pri {
                    match grid.occupied_track_jump(secondary_axis, ss) {
                        Some(next) => {
                            sec_idx = next;
                            pri_idx = pri_start_line;
                            continue;
                        }
                        None => break (ps, ss),
                    }
                }
                match grid.line_area_collision_jump(primary_axis, ps, ss) {
                    Some(next) => {
                        pri_idx = next;
                        continue;
                    }
                    None => break (ps, ss),
                }
            }
        };

        let (committed_pri, committed_sec) = commit(grid, i, pri_span, sec_span, CELL_AUTO);
        cursor = if flow.is_dense() {
            start_cursor
        } else {
            (committed_pri.end, committed_sec.start)
        };
    }
}
