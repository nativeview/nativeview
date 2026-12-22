//! Enclosing 4-sided box border tracking and sub-cell vector bar/divider/dot painting for
//! [`super::CellReplaySink`].

use std::mem::MaybeUninit;

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::{blend_over, TermColor};
use crate::units::{CellMetrics, CellRect};

use super::helpers::is_cell_clipped_by_rounded;

const BORDER_STACK_CAP: usize = 64;

/// Exact geometric row where a vertically-centered single-line child (`height == cell_height`)
/// inside `rect` snaps under [`CellMetrics::snap_rect_signed`].
#[inline]
pub(super) fn compact_content_row(rect: LayoutRect, metrics: CellMetrics) -> i32 {
    ((rect.y + (rect.height - metrics.cell_height) * 0.5) / metrics.cell_height).round() as i32
}

#[inline]
pub(super) fn rect_contains(outer: LayoutRect, inner: LayoutRect, margin: f32) -> bool {
    inner.x >= outer.x + margin
        && inner.y >= outer.y + margin
        && inner.x + inner.width <= outer.x + outer.width - margin
        && inner.y + inner.height <= outer.y + outer.height - margin
}

/// Trims a multi-cell interval `[v0, v1)` against `[iv0, iv1)` when they overlap (`c0 < c1`).
/// Intentionally leaves non-overlapping 1-cell intervals unchanged so a zero-padding bordered
/// container's first child row is never shifted on top of its sibling row.
#[inline]
fn clamp_axis(v0: i32, v1: i32, iv0: i32, iv1: i32) -> (i32, i32) {
    if v1 <= v0 || iv1 <= iv0 {
        return (v0, v1);
    }
    let (c0, c1) = (v0.max(iv0), v1.min(iv1));
    if c0 < c1 {
        (c0, c1)
    } else {
        (v0, v1)
    }
}

type EnclosingBorderEntry = (u16, LayoutRect, (i32, i32, i32, i32));

/// Fixed-capacity stack of enclosing 4-sided box borders (`>= 3×3` cells) so children strictly
/// inside a bordered box in continuous coordinates never overwrite its 1-cell border perimeter
/// due to sub-cell rounding (e.g. a compact button inside a 3-row bar). Uses `MaybeUninit` so
/// unused slots incur zero per-frame memset cost.
pub(super) struct EnclosingBorders {
    /// Only indices `0..self.len` are initialized.
    entries: [MaybeUninit<EnclosingBorderEntry>; BORDER_STACK_CAP],
    len: usize,
}

impl EnclosingBorders {
    #[inline]
    pub(super) const fn new() -> Self {
        Self {
            entries: [MaybeUninit::uninit(); BORDER_STACK_CAP],
            len: 0,
        }
    }

    #[inline]
    fn get(&self, idx: usize) -> EnclosingBorderEntry {
        debug_assert!(idx < self.len);
        // SAFETY: `push` initializes `entries[len]` before incrementing `len`.
        unsafe { self.entries[idx].assume_init() }
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.len = 0;
    }

    #[inline]
    pub(super) fn pop_to_clip(&mut self, clip_len: usize) {
        while self.len > 0 && usize::from(self.get(self.len - 1).0) > clip_len {
            self.len -= 1;
        }
    }

    /// Returns the active 4-sided box border pushed at `clip_len`, if any.
    #[inline]
    pub(super) fn active_at_clip(
        &self,
        clip_len: usize,
    ) -> Option<(LayoutRect, (i32, i32, i32, i32))> {
        let top = self.len.checked_sub(1)?;
        let (entry_clip, world, snapped) = self.get(top);
        (usize::from(entry_clip) == clip_len).then_some((world, snapped))
    }

    #[inline]
    pub(super) fn push(&mut self, clip_len: usize, world: LayoutRect, snapped: (i32, i32, i32, i32)) {
        let depth = clip_len.min(usize::from(u16::MAX)) as u16;
        while self.len > 0 {
            let (entry_clip, entry_world, _) = self.get(self.len - 1);
            if entry_clip == depth && !rect_contains(entry_world, world, -0.5) {
                self.len -= 1;
            } else {
                break;
            }
        }
        if self.len < BORDER_STACK_CAP {
            self.entries[self.len].write((depth, world, snapped));
            self.len += 1;
        }
    }

    #[inline]
    pub(super) fn clamp_snapped(&self, world: LayoutRect, snapped: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
        let (mut x0, mut y0, mut x1, mut y1) = snapped;
        for i in (0..self.len).rev() {
            let (_, b_world, (bx0, by0, bx1, by1)) = self.get(i);
            if rect_contains(b_world, world, 0.5) {
                (x0, x1) = clamp_axis(x0, x1, bx0 + 1, bx1 - 1);
                (y0, y1) = clamp_axis(y0, y1, by0 + 1, by1 - 1);
            }
        }
        (x0, y0, x1, y1)
    }

    /// Clamps a single-cell point `(cx, cy)` (e.g. a sub-cell divider or circular dot strictly
    /// inside a bordered box) into every enclosing border's interior `[bx0+1..=bx1-2] × [by0+1..=by1-2]`.
    #[inline]
    pub(super) fn clamp_cell(&self, world: LayoutRect, mut cx: i32, mut cy: i32) -> (i32, i32) {
        for i in (0..self.len).rev() {
            let (_, b_world, (bx0, by0, bx1, by1)) = self.get(i);
            if rect_contains(b_world, world, 0.5) && bx0 + 1 < bx1 - 1 && by0 + 1 < by1 - 1 {
                cx = cx.clamp(bx0 + 1, bx1 - 2);
                cy = cy.clamp(by0 + 1, by1 - 2);
            }
        }
        (cx, cy)
    }

    /// Returns the intersected horizontal interior `[ix0, ix1)` of all enclosing borders strictly
    /// containing `world` (`margin = 0.5`), if any.
    #[inline]
    pub(super) fn interior_x(&self, world: LayoutRect) -> Option<(i32, i32)> {
        let mut out: Option<(i32, i32)> = None;
        for i in (0..self.len).rev() {
            let (_, b_world, (bx0, _, bx1, _)) = self.get(i);
            if rect_contains(b_world, world, 0.5) && bx0 + 1 < bx1 - 1 {
                let (ix0, ix1) = (bx0 + 1, bx1 - 1);
                out = Some(match out {
                    Some((a0, a1)) => (a0.max(ix0), a1.min(ix1)),
                    None => (ix0, ix1),
                });
            }
        }
        out.filter(|&(ix0, ix1)| ix0 < ix1)
    }
}

/// Paints sub-cell horizontal/vertical bars (`─`/`━`, `│`/`┃`) and tiny `1×1` circular dots (`●`)
/// so thin tracks/dividers (`1..5pt`) never vanish to 0 cells or inflate into full-row blocks.
/// Returns `Some((x0, y0, x1, y1))` with the painted cell bounds when handled.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_thin_bar_or_dot(
    grid: &mut CellGrid,
    metrics: CellMetrics,
    clip: CellRect,
    rounded_clips: &[Option<(LayoutRect, f32)>],
    borders: &EnclosingBorders,
    rect: LayoutRect,
    radius: f32,
    effective: ColorRgba,
    forced_dot_row: Option<i32>,
) -> Option<(i32, i32, i32, i32)> {
    if !rect.x.is_finite()
        || !rect.y.is_finite()
        || !rect.width.is_finite()
        || !rect.height.is_finite()
        || !radius.is_finite()
        || rect.width <= 0.0
        || rect.height <= 0.0
    {
        return None;
    }
    let min_dim = rect.width.min(rect.height);
    let (cw, ch) = (metrics.cell_width, metrics.cell_height);
    let put_glyph = |grid: &mut CellGrid, ux: u16, uy: u16, ch: char| {
        if !rounded_clips.is_empty() && is_cell_clipped_by_rounded(ux, uy, metrics, rounded_clips) {
            return;
        }
        let existing_bg = grid.get(ux, uy).map_or(TermColor::Reset, |c| c.bg);
        let fg = TermColor::from_rgba(blend_over(effective, grid.cell_bg_rgba(ux, uy)));
        grid.set_char(ux, uy, ch, fg, existing_bg, CellAttrs::NONE);
    };
    if rect.height <= ch * 0.35 && rect.width >= cw && rect.width > rect.height * 2.0 {
        let (x0, _, x1, _) = borders.clamp_snapped(rect, metrics.snap_rect_signed(rect));
        let raw_y = ((rect.y + rect.height * 0.5) / ch).floor() as i32;
        let (_, cy) = borders.clamp_cell(rect, x0, raw_y);
        let (sx, ex) = (x0.max(i32::from(clip.x)), x1.min(i32::from(clip.right())));
        if cy >= i32::from(clip.y) && cy < i32::from(clip.bottom()) && sx < ex {
            let glyph = if rect.height >= 2.5 { '━' } else { '─' };
            for cx in sx..ex {
                put_glyph(grid, cx as u16, cy as u16, glyph);
            }
            return Some((sx, cy, ex, cy + 1));
        }
        return Some((0, 0, 0, 0));
    }
    if rect.width <= cw * 0.45 && rect.height >= ch * 0.75 && rect.height > rect.width * 2.0 {
        let (_, mut y0, _, mut y1) = borders.clamp_snapped(rect, metrics.snap_rect_signed(rect));
        if y1 <= y0 {
            let my = ((rect.y + rect.height * 0.5) / ch).floor() as i32;
            let (_, clamped_y) = borders.clamp_cell(rect, 0, my);
            y0 = clamped_y;
            y1 = clamped_y + 1;
        }
        let raw_x = ((rect.x + rect.width * 0.5) / cw).floor() as i32;
        let (cx, _) = borders.clamp_cell(rect, raw_x, y0);
        let (sy, ey) = (y0.max(i32::from(clip.y)), y1.min(i32::from(clip.bottom())));
        if cx >= i32::from(clip.x) && cx < i32::from(clip.right()) && sy < ey {
            let glyph = if rect.width >= 2.5 { '┃' } else { '│' };
            for cy in sy..ey {
                put_glyph(grid, cx as u16, cy as u16, glyph);
            }
            return Some((cx, sy, cx + 1, ey));
        }
        return Some((0, 0, 0, 0));
    }
    if min_dim > 0.5 && radius >= min_dim * 0.45 && rect.width <= cw && rect.height <= ch * 0.6 {
        let raw_x = ((rect.x + rect.width * 0.5) / cw).floor() as i32;
        let raw_y = forced_dot_row.unwrap_or_else(|| ((rect.y + rect.height * 0.5) / ch).floor() as i32);
        let (cx, cy) = borders.clamp_cell(rect, raw_x, raw_y);
        if cx >= i32::from(clip.x)
            && cx < i32::from(clip.right())
            && cy >= i32::from(clip.y)
            && cy < i32::from(clip.bottom())
        {
            put_glyph(grid, cx as u16, cy as u16, '●');
            return Some((cx, cy, cx + 1, cy + 1));
        }
        return Some((0, 0, 0, 0));
    }
    None
}
