//! Surface-space caret and selection bounding-rect queries over [`FieldText`].

use std::ops::Range;

use nativeview_engine::editing::clamp_grapheme_boundary;

use crate::editing::geometry::{sanitize_scale, snap_caret_rect};

use super::FieldText;

impl<'a> FieldText<'a> {
    /// Surface-space bounding rectangle covering `range` (collapsed caret when `start == end`,
    /// union bounding box across all visual lines when `start < end`), with `clipped`, `rtl`, and
    /// `composing` metadata. Reuses `boxes_scratch` so steady-state queries allocate zero heap
    /// memory.
    ///
    /// When `live_composing` is `true` and an IME preedit is active, collapsed queries honor the
    /// live `ime_preedit_cursor` inside the preedit span (falling back to the end of preedit).
    /// Explicit committed-text queries (`live_composing == false`) always measure committed buffer
    /// offsets even while a preedit is active.
    pub fn selection_rect_with_scratch(
        &self,
        range: Range<usize>,
        live_composing: bool,
        composing: bool,
        scale: f32,
        query_gen: u32,
        boxes_scratch: &mut Vec<nativeview_layout::CaretRect>,
    ) -> crate::TextSelectionRect {
        let start = clamp_grapheme_boundary(self.value, range.start);
        let end = clamp_grapheme_boundary(self.value, range.end);
        let (lo, hi) = if start <= end { (start, end) } else { (end, start) };
        let rtl = self.reads_from_right(end);
        let vp = self.rect;
        let vp_right = vp.x + vp.width;
        let vp_bottom = vp.y + vp.height;

        if lo == hi {
            if live_composing
                && let Some(p) = &self.preedit
                && let Some((cs, ce)) = self.preedit_cursor
            {
                let p_len = p.len();
                let c0 = clamp_grapheme_boundary(&self.shown[p.clone()], cs.min(p_len));
                let c1 = clamp_grapheme_boundary(&self.shown[p.clone()], ce.min(p_len));
                let (clo, chi) = if c0 <= c1 { (c0, c1) } else { (c1, c0) };
                if clo < chi {
                    return self.union_shown_range(
                        (p.start + clo)..(p.start + chi),
                        rtl,
                        composing,
                        scale,
                        query_gen,
                        boxes_scratch,
                    );
                }
                let raw = self.caret_in(p.start + chi);
                let clipped = raw.x < vp.x - 0.5
                    || raw.x + raw.width > vp_right + 0.5
                    || raw.y < vp.y - 0.5
                    || raw.y + raw.height > vp_bottom + 0.5;
                let placed = snap_caret_rect(raw, vp, sanitize_scale(scale));
                return crate::TextSelectionRect {
                    x: placed.x,
                    y: placed.y,
                    width: placed.width,
                    height: placed.height,
                    is_range: false,
                    clipped,
                    rtl,
                    composing,
                    query_gen,
                };
            }
            let raw = if live_composing {
                self.caret(hi)
            } else {
                self.caret_in(self.to_shown(hi))
            };
            let clipped = raw.x < vp.x - 0.5
                || raw.x + raw.width > vp_right + 0.5
                || raw.y < vp.y - 0.5
                || raw.y + raw.height > vp_bottom + 0.5;
            let placed = snap_caret_rect(raw, vp, sanitize_scale(scale));
            return crate::TextSelectionRect {
                x: placed.x,
                y: placed.y,
                width: placed.width,
                height: placed.height,
                is_range: false,
                clipped,
                rtl,
                composing,
                query_gen,
            };
        }

        let shown_lo = self.to_shown(lo);
        let shown_hi = self.to_shown(hi);
        self.union_shown_range(
            shown_lo..shown_hi,
            rtl,
            composing,
            scale,
            query_gen,
            boxes_scratch,
        )
    }

    fn union_shown_range(
        &self,
        shown_range: Range<usize>,
        rtl: bool,
        composing: bool,
        scale: f32,
        query_gen: u32,
        boxes_scratch: &mut Vec<nativeview_layout::CaretRect>,
    ) -> crate::TextSelectionRect {
        let fallback_shown = shown_range.end;
        let vp = self.rect;
        let vp_right = vp.x + vp.width;
        let vp_bottom = vp.y + vp.height;
        boxes_scratch.clear();
        self.layout.boxes_into(&self.shown, shown_range, boxes_scratch);
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut clipped = false;
        for &b in boxes_scratch.iter() {
            let x_shift = if self.layout.cells && self.rtl && self.scroll.0 == 0.0 {
                let line_ix = self
                    .layout
                    .lines
                    .iter()
                    .position(|l| (l.y - b.y).abs() < 0.5)
                    .unwrap_or(0);
                self.cell_line_rtl_pad(line_ix)
            } else {
                0.0
            };
            let placed = self.placed(b.x + x_shift, b.y, b.width, b.height);
            let r_end = placed.x + placed.width;
            let r_bot = placed.y + placed.height;
            if placed.x < vp.x - 0.5
                || r_end > vp_right + 0.5
                || placed.y < vp.y - 0.5
                || r_bot > vp_bottom + 0.5
            {
                clipped = true;
            }
            let cx0 = placed.x.max(vp.x);
            let cx1 = r_end.min(vp_right);
            let cy0 = placed.y.max(vp.y);
            let cy1 = r_bot.min(vp_bottom);
            if cx1 > cx0 && cy1 > cy0 {
                min_x = min_x.min(cx0);
                min_y = min_y.min(cy0);
                max_x = max_x.max(cx1);
                max_y = max_y.max(cy1);
            }
        }
        if !min_x.is_finite() {
            let fallback = snap_caret_rect(self.caret_in(fallback_shown), vp, sanitize_scale(scale));
            return crate::TextSelectionRect {
                x: fallback.x,
                y: fallback.y,
                width: fallback.width,
                height: fallback.height,
                is_range: true,
                clipped: true,
                rtl,
                composing,
                query_gen,
            };
        }
        crate::TextSelectionRect {
            x: min_x,
            y: min_y,
            width: (max_x - min_x).max(0.0),
            height: (max_y - min_y).max(0.0),
            is_range: true,
            clipped,
            rtl,
            composing,
            query_gen,
        }
    }

    /// Convenience wrapper over [`Self::selection_rect_with_scratch`] for one-shot callers.
    pub fn selection_rect(
        &self,
        range: Range<usize>,
        composing: bool,
        scale: f32,
        query_gen: u32,
    ) -> crate::TextSelectionRect {
        let mut scratch = Vec::new();
        self.selection_rect_with_scratch(
            range,
            composing && query_gen == 0,
            composing,
            scale,
            query_gen,
            &mut scratch,
        )
    }
}
