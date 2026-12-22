//! Zero-allocation compact 2-row control fill tracker for [`super::CellReplaySink`].
//!
//! Snapshots the spare row of a 2-row single-line control (e.g. a 30–36 pt button, segmented tab,
//! or capsule `Switch` track) using uninitialized inline storage so unused slots incur zero
//! per-frame memset overhead, and restores the spare row once a symmetrically centered single-row
//! text run or circular switch thumb paints cleanly on `content_row`.

use std::mem::MaybeUninit;

use nativeview_engine::LayoutRect;

use crate::cell::{Cell, CellGrid};
use crate::units::{CellMetrics, CellRect};

use super::enclosing::{compact_content_row, rect_contains};

const COMPACT_SLOT_CAP: usize = 4;
const COMPACT_CELL_CAP: usize = 256;

#[derive(Clone, Copy)]
struct CompactFillSlot {
    world: LayoutRect,
    clip_len: u16,
    content_row: u16,
    other_row: u16,
    sx: u16,
    ex: u16,
    saved_off: u16,
    is_pill: bool,
    tainted: bool,
}

impl CompactFillSlot {
    const EMPTY: Self = Self {
        world: LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        },
        clip_len: 0,
        content_row: 0,
        other_row: 0,
        sx: 0,
        ex: 0,
        saved_off: 0,
        is_pill: false,
        tainted: true,
    };
}

/// Zero-allocation stack collapsing the empty asymmetric second row of 2-row single-line controls
/// while preserving 2-line text, multi-row stacks, and solid non-text shapes.
pub(super) struct CompactFillTracker {
    slots: [CompactFillSlot; COMPACT_SLOT_CAP],
    len: usize,
    /// Only indices `0..self.saved_len` are initialized; avoids an 8 KiB memset per frame.
    saved: [MaybeUninit<Cell>; COMPACT_CELL_CAP],
    saved_len: usize,
}

impl CompactFillTracker {
    #[inline]
    pub(super) const fn new() -> Self {
        Self {
            slots: [CompactFillSlot::EMPTY; COMPACT_SLOT_CAP],
            len: 0,
            saved: [MaybeUninit::uninit(); COMPACT_CELL_CAP],
            saved_len: 0,
        }
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.len = 0;
        self.saved_len = 0;
    }

    #[inline]
    pub(super) fn pop_to_clip(&mut self, clip_len: usize) {
        while self.len > 0 && usize::from(self.slots[self.len - 1].clip_len) > clip_len {
            self.discard_top();
        }
    }

    /// Discards an uncollapsed slot; because its `other_row` remained painted, taints any
    /// overlapping ancestor slot so a later collapse cannot erase it.
    #[inline]
    fn discard_top(&mut self) {
        if self.len > 0 {
            self.len -= 1;
            let popped = self.slots[self.len];
            self.saved_len = usize::from(popped.saved_off);
            for s in &mut self.slots[..self.len] {
                if (s.other_row == popped.other_row || s.other_row == popped.content_row)
                    && popped.sx < s.ex
                    && popped.ex > s.sx
                {
                    s.tainted = true;
                }
            }
        }
    }

    #[inline]
    fn restore_slot(&mut self, grid: &mut CellGrid, slot: CompactFillSlot) {
        let off = usize::from(slot.saved_off);
        debug_assert!(off + usize::from(slot.ex - slot.sx) <= self.saved_len);
        for (idx, cx) in (slot.sx..slot.ex).enumerate() {
            // SAFETY: `begin_two_row_fill` initialized `saved[off..off + (ex - sx)]` before
            // pushing `slot`, and `saved_len` only shrinks when slots are popped in LIFO order.
            let cell = unsafe { self.saved[off + idx].assume_init() };
            grid.restore_cell(cx, slot.other_row, cell);
        }
        self.saved_len = off;
    }

    fn prune_non_enclosing(&mut self, world: LayoutRect) {
        while self.len > 0 && !rect_contains(self.slots[self.len - 1].world, world, -0.5) {
            self.discard_top();
        }
    }

    pub(super) fn taint_overlapping(
        &mut self,
        world: LayoutRect,
        sx: i32,
        sy: i32,
        ex: i32,
        ey: i32,
    ) {
        self.prune_non_enclosing(world);
        for s in &mut self.slots[..self.len] {
            let orow = i32::from(s.other_row);
            if sy <= orow && ey > orow && sx < i32::from(s.ex) && ex > i32::from(s.sx) {
                s.tainted = true;
            }
        }
    }

    /// Snapshots `other_row` before painting a 2-row fill. Requires the **unclipped** rect to span
    /// exactly 2 rows (`y1 - y0 == 2 && y0 == sy && y1 == ey`) and `clip_overflow == 0` so
    /// vertically clipped 3-row boxes or deep-clip overflows are never misclassified.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn begin_two_row_fill(
        &mut self,
        grid: &CellGrid,
        clip_len: usize,
        clip_overflow: usize,
        world: LayoutRect,
        radius: f32,
        metrics: CellMetrics,
        y0: i32,
        y1: i32,
        sx: i32,
        sy: i32,
        ex: i32,
        ey: i32,
    ) {
        self.prune_non_enclosing(world);
        let ch = metrics.cell_height;
        if clip_overflow > 0
            || y1 - y0 != 2
            || y0 != sy
            || y1 != ey
            || sy < 0
            || sx < 0
            || sx >= ex
            || world.height <= ch * 0.5
            || world.height >= ch * 2.5
        {
            self.taint_overlapping(world, sx, sy, ex, ey);
            return;
        }
        let content_row = compact_content_row(world, metrics).clamp(sy, ey - 1) as u16;
        let other_row = if content_row == sy as u16 {
            (sy + 1) as u16
        } else {
            sy as u16
        };
        for s in &mut self.slots[..self.len] {
            let orow = i32::from(s.other_row);
            if (s.other_row != other_row || s.content_row != content_row)
                && sy <= orow
                && ey > orow
                && sx < i32::from(s.ex)
                && ex > i32::from(s.sx)
            {
                s.tainted = true;
            }
        }
        let span = (ex - sx) as usize;
        let (usx, uex) = (sx as u16, ex as u16);
        if self.len >= COMPACT_SLOT_CAP
            || self.saved_len + span > COMPACT_CELL_CAP
            || (usx..uex).any(|cx| {
                grid.get(cx, other_row)
                    .is_none_or(|c| c.is_continuation() || c.glyph.width() > 1)
            })
        {
            self.taint_overlapping(world, sx, sy, ex, ey);
            return;
        }
        let off = self.saved_len;
        for (idx, cx) in (usx..uex).enumerate() {
            if let Some(&cell) = grid.get(cx, other_row) {
                self.saved[off + idx].write(cell);
            }
        }
        self.saved_len = off + span;
        self.slots[self.len] = CompactFillSlot {
            world,
            clip_len: clip_len.min(usize::from(u16::MAX)) as u16,
            content_row,
            other_row,
            sx: usx,
            ex: uex,
            saved_off: off as u16,
            is_pill: radius.is_finite() && radius >= world.height * 0.45 && world.width > world.height,
            tainted: false,
        };
        self.len += 1;
    }

    /// Collapses a 2-row pill track (e.g. a `Switch` capsule) when a centered circular/pill thumb
    /// fills strictly inside it and `content_row` lies inside `clip`, returning the single
    /// `content_row` so track and thumb stay cleanly 1-row aligned with adjacent labels.
    pub(super) fn try_collapse_pill_child(
        &mut self,
        grid: &mut CellGrid,
        clip: CellRect,
        world: LayoutRect,
        radius: f32,
        ch: f32,
    ) -> Option<i32> {
        let min_dim = world.width.min(world.height);
        if !radius.is_finite()
            || !min_dim.is_finite()
            || min_dim <= 0.0
            || radius < min_dim * 0.45
            || world.height > ch * 1.4
        {
            return None;
        }
        self.prune_non_enclosing(world);
        let top = self.len.checked_sub(1)?;
        let s = self.slots[top];
        let row = i32::from(s.content_row);
        if row < i32::from(clip.y) || row >= i32::from(clip.bottom()) {
            return None;
        }
        let top_pad = world.y - s.world.y;
        let bot_pad = (s.world.y + s.world.height) - (world.y + world.height);
        if !s.is_pill
            || s.tainted
            || world.width >= s.world.width * 0.75
            || top_pad < 0.5
            || bot_pad < 0.5
            || (top_pad - bot_pad).abs() > 4.5
        {
            return None;
        }
        self.len = top;
        self.restore_slot(grid, s);
        Some(row)
    }

    pub(super) fn on_text_painted(
        &mut self,
        grid: &mut CellGrid,
        world: LayoutRect,
        tx0: i32,
        ty0: i32,
        tx1: i32,
        ty1: i32,
    ) {
        self.prune_non_enclosing(world);
        if self.len == 0 {
            return;
        }
        let single_row = ty1 - ty0 == 1;
        let mut restore_from = self.len;
        for i in (0..self.len).rev() {
            let s = &mut self.slots[i];
            let top_pad = world.y - s.world.y;
            let bot_pad = (s.world.y + s.world.height) - (world.y + world.height);
            if single_row
                && ty0 == i32::from(s.content_row)
                && !s.tainted
                && top_pad >= 0.5
                && bot_pad >= 0.5
                && (top_pad - bot_pad).abs() <= 4.5
            {
                restore_from = i;
            } else {
                let orow = i32::from(s.other_row);
                if !single_row
                    || (ty0 <= orow && ty1 > orow && tx0 < i32::from(s.ex) && tx1 > i32::from(s.sx))
                {
                    s.tainted = true;
                }
                break;
            }
        }
        while self.len > restore_from {
            self.len -= 1;
            let s = self.slots[self.len];
            self.restore_slot(grid, s);
        }
    }
}
