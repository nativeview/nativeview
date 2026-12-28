//! Canonical touch drag handle geometry, bidi-accurate selection geometry on [`TextLayout`], and
//! keyboard selection motion helpers.

use core::ops::Range;

use nativeview_engine::editing::{
    clamp_grapheme_boundary, grapheme_count, grapheme_prefix, next_grapheme_boundary,
    next_word_end, prev_grapheme_boundary, prev_word_start,
};

use crate::text_layout::TextLayout;
use crate::text_metrics::CaretRect;

/// Canonical logical radius (in points) of a touch selection handle knob.
pub const SELECTION_HANDLE_KNOB_RADIUS: f32 = 5.5;
/// Canonical logical stroke width (in points) of a touch selection handle stem.
pub const SELECTION_HANDLE_STEM_WIDTH: f32 = 2.0;
/// Canonical logical touch hit-test radius (in points) around a selection handle knob/stem.
pub const SELECTION_HANDLE_HIT_RADIUS: f32 = 18.0;

/// Which endpoint a touch drag handle controls.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelectionHandleKind {
    /// Leading (start) endpoint handle (knob positioned above the line stem).
    Start = 0,
    /// Trailing (end) endpoint handle (knob positioned below the line stem).
    End = 1,
}

/// Content-box-local geometry of one touch selection drag handle (lollipop stem + circular knob).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectionHandleGeometry {
    /// Whether this is the start or end drag handle.
    pub kind: SelectionHandleKind,
    /// Horizontal center of the stem and knob in content-box local points.
    pub x: f32,
    /// Top Y coordinate of the vertical stem in content-box local points.
    pub top_y: f32,
    /// Bottom Y coordinate of the vertical stem in content-box local points.
    pub bottom_y: f32,
    /// Center X of the circular drag knob.
    pub knob_cx: f32,
    /// Center Y of the circular drag knob.
    pub knob_cy: f32,
    /// Radius of the circular drag knob in logical points.
    pub knob_radius: f32,
    /// Stroke width of the vertical stem in logical points.
    pub stem_width: f32,
    /// `true` when the anchored cluster runs right-to-left.
    pub rtl: bool,
}

/// Complete painted selection geometry for one highlight span: highlight rectangles plus optional
/// start/end touch drag handles.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SelectionGeometry {
    /// Ordered visual highlight rectangles (top-to-bottom, left-to-right per line).
    pub rects: Vec<CaretRect>,
    /// Start (leading) touch drag handle, when requested and non-empty.
    pub start_handle: Option<SelectionHandleGeometry>,
    /// End (trailing) touch drag handle, when requested and non-empty.
    pub end_handle: Option<SelectionHandleGeometry>,
}

/// Derives start and end touch drag handles from explicit logical endpoint anchor coordinates
/// `(start_x, start_top, start_bottom)` and `(end_x, end_top, end_bottom)` so mixed bidi
/// selections always attach handles to the exact logical start/end glyph edges independently of
/// visual box merge order.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn compute_selection_handles_at(
    start_x: f32,
    start_top: f32,
    start_bottom: f32,
    start_rtl: bool,
    end_x: f32,
    end_top: f32,
    end_bottom: f32,
    end_rtl: bool,
    show_start: bool,
    show_end: bool,
) -> (Option<SelectionHandleGeometry>, Option<SelectionHandleGeometry>) {
    let r = SELECTION_HANDLE_KNOB_RADIUS;
    let sw = SELECTION_HANDLE_STEM_WIDTH;
    let start_handle = show_start.then_some(SelectionHandleGeometry {
        kind: SelectionHandleKind::Start,
        x: start_x,
        top_y: start_top,
        bottom_y: start_bottom,
        knob_cx: start_x,
        knob_cy: start_top - r,
        knob_radius: r,
        stem_width: sw,
        rtl: start_rtl,
    });
    let end_handle = show_end.then_some(SelectionHandleGeometry {
        kind: SelectionHandleKind::End,
        x: end_x,
        top_y: end_top,
        bottom_y: end_bottom,
        knob_cx: end_x,
        knob_cy: end_bottom + r,
        knob_radius: r,
        stem_width: sw,
        rtl: end_rtl,
    });
    (start_handle, end_handle)
}

/// Derives canonical start and end touch drag handles from a non-empty, line-ordered slice of
/// selection rectangles and the writing directions (`start_rtl`, `end_rtl`) of the endpoints.
#[inline]
pub fn compute_selection_handles(
    rects: &[CaretRect],
    start_rtl: bool,
    end_rtl: bool,
    show_start: bool,
    show_end: bool,
) -> (Option<SelectionHandleGeometry>, Option<SelectionHandleGeometry>) {
    let (Some(first), Some(last)) = (rects.first(), rects.last()) else {
        return (None, None);
    };
    let sx = if start_rtl { first.x + first.width } else { first.x };
    let ex = if end_rtl { last.x } else { last.x + last.width };
    compute_selection_handles_at(
        sx,
        first.y,
        first.y + first.height,
        start_rtl,
        ex,
        last.y,
        last.y + last.height,
        end_rtl,
        show_start,
        show_end,
    )
}

/// Returns `true` when content-local `(local_x, local_y)` lands within touch-slop distance of
/// `handle`'s knob or stem.
#[inline]
pub fn hit_test_selection_handle(
    handle: &SelectionHandleGeometry,
    local_x: f32,
    local_y: f32,
) -> bool {
    if !local_x.is_finite() || !local_y.is_finite() {
        return false;
    }
    let dx = local_x - handle.knob_cx;
    let dy = local_y - handle.knob_cy;
    if dx * dx + dy * dy <= SELECTION_HANDLE_HIT_RADIUS * SELECTION_HANDLE_HIT_RADIUS {
        return true;
    }
    let stem_dx = (local_x - handle.x).abs();
    let clamped_y = local_y.clamp(handle.top_y, handle.bottom_y);
    let stem_dy = (local_y - clamped_y).abs();
    stem_dx <= SELECTION_HANDLE_HIT_RADIUS * 0.65 && stem_dy <= SELECTION_HANDLE_HIT_RADIUS * 0.5
}

impl TextLayout {
    /// Returns `true` when the shaped cluster covering `offset` (or the line itself when empty)
    /// runs right-to-left.
    pub fn cluster_is_rtl(&self, offset: usize) -> bool {
        let Some(line) = self.lines.get(self.line_at(offset)) else {
            return false;
        };
        let clusters = &self.clusters[line.clusters.clone()];
        if let Some(c) = clusters.iter().find(|c| offset >= c.start && offset < c.end) {
            return c.rtl;
        }
        if let Some(c) = clusters.iter().rev().find(|c| offset >= c.start) {
            return c.rtl;
        }
        line.rtl
    }

    /// Computes exact leading or trailing visual edge `(x, top_y, bottom_y, rtl)` of logical
    /// cluster boundary `offset` (`trailing = true` targets the end edge of the cluster ending at
    /// `offset`, so mixed bidi selections anchor start/end handles on the exact logical glyph edge).
    fn endpoint_anchor(&self, text: &str, offset: usize, trailing: bool) -> Option<(f32, f32, f32, bool)> {
        let probe = if trailing { offset.saturating_sub(1) } else { offset };
        let line = self.lines.get(self.line_at(probe))?;
        let clusters = &self.clusters[line.clusters.clone()];
        let cluster = if trailing {
            clusters.iter().rev().find(|c| c.start < offset && offset <= c.end)
        } else {
            clusters.iter().find(|c| c.start <= offset && offset < c.end)
        };
        if let Some(c) = cluster {
            let x = if trailing {
                if offset >= c.end {
                    if c.rtl { c.x } else { c.x + c.width }
                } else {
                    self.caret(text, offset).x
                }
            } else if offset <= c.start {
                if c.rtl { c.x + c.width } else { c.x }
            } else {
                self.caret(text, offset).x
            };
            return Some((x, line.y, line.y + line.height, c.rtl));
        }
        let c = self.caret(text, offset);
        Some((c.x, c.y, c.y + c.height, line.rtl))
    }

    /// Computes exact multi-line/bidi/RTL selection highlight rectangles into `rects_out` (reusing
    /// its capacity for 0 steady-state allocations) and returns canonical bidi-accurate start/end
    /// touch drag handles derived directly from logical endpoint clusters.
    pub fn selection_geometry_into(
        &self,
        text: &str,
        range: Range<usize>,
        show_start_handle: bool,
        show_end_handle: bool,
        rects_out: &mut Vec<CaretRect>,
    ) -> (Option<SelectionHandleGeometry>, Option<SelectionHandleGeometry>) {
        self.boxes_into(text, range.clone(), rects_out);
        if rects_out.is_empty() || (!show_start_handle && !show_end_handle) {
            return (None, None);
        }
        let start_off = clamp_grapheme_boundary(text, range.start);
        let end_off = clamp_grapheme_boundary(text, range.end);
        let first = rects_out[0];
        let last = rects_out[rects_out.len() - 1];
        let (sx, st, sb, s_rtl) = self
            .endpoint_anchor(text, start_off, false)
            .unwrap_or((first.x, first.y, first.y + first.height, false));
        let (ex, et, eb, e_rtl) = self
            .endpoint_anchor(text, end_off, true)
            .unwrap_or((last.x + last.width, last.y, last.y + last.height, false));
        compute_selection_handles_at(
            sx,
            st,
            sb,
            s_rtl,
            ex,
            et,
            eb,
            e_rtl,
            show_start_handle,
            show_end_handle,
        )
    }

    /// Computes a full [`SelectionGeometry`] (highlight rectangles + optional touch handles) for
    /// `range` inside `text`.
    pub fn selection_geometry(
        &self,
        text: &str,
        range: Range<usize>,
        show_start_handle: bool,
        show_end_handle: bool,
    ) -> SelectionGeometry {
        let mut rects = Vec::new();
        let (start_handle, end_handle) = self.selection_geometry_into(
            text,
            range,
            show_start_handle,
            show_end_handle,
            &mut rects,
        );
        SelectionGeometry {
            rects,
            start_handle,
            end_handle,
        }
    }
}

/// Movement granularity for keyboard selection extension (`Shift+Arrow`, `Option/Ctrl+Shift+Arrow`,
/// `Shift+Home/End`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelectionMoveUnit {
    /// One Unicode extended grapheme cluster.
    Grapheme,
    /// One word boundary (`Alt/Ctrl+Shift+ArrowLeft/Right`).
    Word,
    /// One visual line up or down (`Shift+ArrowUp/Down`).
    Line,
    /// Start or end of the current visual line (`Cmd+Shift+ArrowLeft/Right`, `Shift+Home/End`).
    LineBoundary,
}

/// Advances a UTF-8 byte `offset` within `text` by `delta` (`< 0` backward, `> 0` forward) using
/// `unit`, optionally leveraging a shaped [`TextLayout`] for wrapped visual-line navigation.
pub fn step_selection_offset(
    text: &str,
    layout: Option<&TextLayout>,
    offset: usize,
    delta: isize,
    unit: SelectionMoveUnit,
) -> usize {
    if text.is_empty() || delta == 0 {
        return 0;
    }
    let cur = clamp_grapheme_boundary(text, offset);
    match unit {
        SelectionMoveUnit::Grapheme => {
            let mut pos = cur;
            let steps = delta.unsigned_abs();
            if delta < 0 {
                for _ in 0..steps {
                    pos = prev_grapheme_boundary(text, pos);
                }
            } else {
                for _ in 0..steps {
                    pos = next_grapheme_boundary(text, pos);
                }
            }
            pos
        }
        SelectionMoveUnit::Word => {
            if delta < 0 {
                prev_word_start(text, cur)
            } else {
                next_word_end(text, cur)
            }
        }
        SelectionMoveUnit::Line => {
            if let Some(tl) = layout
                && !tl.lines.is_empty()
            {
                let cur_line = tl.line_at(cur);
                let caret = tl.caret(text, cur);
                let target_line = if delta < 0 {
                    cur_line.saturating_sub(delta.unsigned_abs())
                } else {
                    (cur_line + delta as usize).min(tl.lines.len() - 1)
                };
                if target_line == cur_line {
                    return if delta < 0 { 0 } else { text.len() };
                }
                return tl.hit_line(text, target_line, caret.x).byte_offset;
            }
            let line_start = text[..cur].rfind('\n').map_or(0, |i| i + 1);
            let col_graphemes = grapheme_count(&text[line_start..cur]);
            if delta < 0 {
                if line_start == 0 {
                    return 0;
                }
                let prev_end = line_start - 1;
                let prev_start = text[..prev_end].rfind('\n').map_or(0, |i| i + 1);
                grapheme_prefix(&text[prev_start..prev_end], col_graphemes).len() + prev_start
            } else {
                let Some(rel_nl) = text[cur..].find('\n') else {
                    return text.len();
                };
                let next_start = cur + rel_nl + 1;
                let next_end = text[next_start..]
                    .find('\n')
                    .map_or(text.len(), |r| next_start + r);
                grapheme_prefix(&text[next_start..next_end], col_graphemes).len() + next_start
            }
        }
        SelectionMoveUnit::LineBoundary => {
            if let Some(tl) = layout
                && let Some(line) = tl.lines.get(tl.line_at(cur))
            {
                return if delta < 0 { line.start } else { line.end };
            }
            if delta < 0 {
                text[..cur].rfind('\n').map_or(0, |i| i + 1)
            } else {
                text[cur..].find('\n').map_or(text.len(), |r| cur + r)
            }
        }
    }
}
