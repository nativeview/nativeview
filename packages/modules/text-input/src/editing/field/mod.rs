//! The text of one field as it stands on the screen ([`FieldText`]): what is drawn, how it is laid
//! out, and how far it is scrolled. Painting, pointer hits, and keys all read it, so that the caret
//! stands where the letters are.

mod rect;

use std::borrow::Cow;
use std::ops::Range;

use nativeview_engine::LayoutRect;
use nativeview_engine::editing::{
    TextFocusState, clamp_grapheme_boundary, grapheme_boundaries, grapheme_count,
    prev_grapheme_boundary,
};
use nativeview_layout::{CaretRect, EditCtx, StyledRange, TextLayout, TextLine, TextMeasurer, TextStyle};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::TextAlign;

use crate::{TextInput, painted_spans};

use super::geometry::{
    CARET_WIDTH, compute_text_input_inner_rect_for_measurer, is_multiline_node, is_secure_node,
};
use super::measure::{styled_ranges, text_style};

const BULLET: &str = "•";

/// One field's text, laid out. Offsets are bytes of the field's value unless they are said to be of
/// the text shown, which differs under a password mask and while an input method composes.
#[derive(Debug, Clone)]
pub struct FieldText<'a> {
    pub(super) value: &'a str,
    shown: Cow<'a, str>,
    /// Text of an input method that is not in the value yet, in the text shown.
    preedit: Option<Range<usize>>,
    /// Active IME preedit cursor/selection byte range relative to `preedit`, if reported by OS.
    preedit_cursor: Option<(usize, usize)>,
    secure: bool,
    multiline: bool,
    rtl: bool,
    cell_width: Option<f32>,
    style: TextStyle<&'a str>,
    ranges: Vec<StyledRange>,
    layout: TextLayout,
    rect: LayoutRect,
    scroll: (f32, f32),
    // Physical position of the viewport at the shaped line’s logical start.
    start_scroll: f32,
}

impl<'a> FieldText<'a> {
    // Every focused layout, including paint, queries and edits, starts with the viewport
    // resolved by the previous one. An unfocused field never changes that viewport.
    pub(super) fn tracked(
        store: &'a NodeStore,
        measurer: &dyn TextMeasurer,
        node: NodeId,
        rect: LayoutRect,
        state: &'a TextFocusState,
        scroll_x: &mut f32,
    ) -> Self {
        let focused = state.focused_node == Some(node);
        let value = super::effective_value_str_parts(state, store, node).unwrap_or_default();
        let focus = focused.then_some((state, *scroll_x));
        let field = Self::new(store, measurer, node, rect, value, focus);
        if focused {
            *scroll_x = field.inline_scroll();
        }
        field
    }

    pub(super) fn for_navigation(
        st: &'a mut super::TextInputEditState,
        ctx: &EditCtx<'a>,
        node: NodeId,
        rect: LayoutRect,
    ) -> Self {
        Self::tracked(ctx.store, ctx.text_measurer, node, rect, &st.focus, &mut st.scroll_x)
    }

    /// Lays out the field `node` showing `value`. `focus` is the editing state when the field has
    /// the focus and its scroll distance from the start of the line. Composition and caret visibility
    /// are resolved against that viewport.
    pub fn new(
        store: &'a NodeStore,
        measurer: &dyn TextMeasurer,
        node: NodeId,
        visual_rect: LayoutRect,
        value: &'a str,
        focus: Option<(&TextFocusState, f32)>,
    ) -> Self {
        let previous_x = focus.map_or(0.0, |(_, x)| x);
        let focus = focus.map(|(state, _)| state);
        let secure = is_secure_node(store, node);
        let multiline = is_multiline_node(store, node) && !secure;
        let style = text_style(store, node, multiline);
        let r = visual_rect;
        let known = [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite());
        let visual_rect = if known { r } else { LayoutRect::default() };
        let rect = compute_text_input_inner_rect_for_measurer(
            measurer,
            store,
            node,
            visual_rect,
            style.font_size,
        );
        let rtl = nativeview_tables::tables::is_node_rtl(store, node);
        let cell_width = measurer
            .cell_grid_size()
            .map(|(w, _)| w)
            .filter(|w| w.is_finite() && *w > 0.0);
        let caret = focus.map(|f| clamp_grapheme_boundary(value, f.caret_byte_index.raw()));
        let mut shown = if secure {
            Cow::Owned(BULLET.repeat(grapheme_count(value)))
        } else {
            Cow::Borrowed(value)
        };
        let at = |offset: usize| {
            if secure {
                grapheme_count(&value[..offset]) * BULLET.len()
            } else {
                offset
            }
        };
        let preedit = focus
            .and_then(|f| f.ime_preedit.as_deref())
            .filter(|p| !p.is_empty())
            .zip(caret)
            .map(|(text, caret)| {
                let start = at(caret);
                shown.to_mut().insert_str(start, text);
                start..start + text.len()
            });
        let preedit_cursor = focus
            .and_then(|f| f.ime_preedit_cursor)
            .filter(|_| preedit.is_some());
        let spans = store
            .try_row::<TextInput>(node)
            .and_then(|row| painted_spans(store, row, secure));
        let ranges = styled_ranges(spans, preedit.as_ref());
        let layout = measurer.text_layout(&shown, &style, &ranges, multiline.then_some(rect.width));
        let mut out = Self {
            value,
            shown,
            preedit,
            preedit_cursor,
            secure,
            multiline,
            rtl,
            cell_width,
            style,
            ranges,
            layout,
            rect,
            scroll: (0.0, 0.0),
            start_scroll: 0.0,
        };
        if let Some(caret) = caret {
            out.scroll_to(caret, previous_x);
        } else {
            out.show_start();
        }
        out
    }

    fn show_start(&mut self) {
        if !self.multiline && !self.layout.cells
            && let Some(line) = self.layout.lines.first()
            && (self.rtl || line.rtl)
        {
            self.scroll.0 = (self.line_placement(line).1 - self.rect.width).max(0.0);
        }
    }

    // Only the distance from the start survives a change of text. In a right-to-left
    // line, inserting a glyph moves the left edge even if the viewport stays still.
    fn inline_scroll(&self) -> f32 {
        (self.scroll.0 - self.start_scroll).abs()
    }

    /// Resolved byte offset in `self.shown` for the live caret: honors `preedit_cursor` while
    /// composing (falling back to the end of preedit), else maps `offset` into `self.shown`.
    /// Shared across scrolling, painting (`caret`), and geometry reporting (`selection_rect`).
    fn resolved_caret_shown(&self, offset: usize) -> usize {
        if let Some(p) = &self.preedit {
            if let Some((_, ce)) = self.preedit_cursor {
                let c = clamp_grapheme_boundary(&self.shown[p.clone()], ce.min(p.len()));
                return p.start + c;
            }
            return p.end;
        }
        self.to_shown(offset)
    }

    /// Scrolls as little as shows the caret (or active preedit cursor).
    fn scroll_to(&mut self, caret: usize, previous_x: f32) {
        let shown = self.resolved_caret_shown(caret);
        let caret = self.layout.caret(&self.shown, shown);
        if self.multiline {
            self.scroll.1 = (caret.y + caret.height - self.rect.height.max(caret.height)).max(0.0);
        } else {
            let room = match self.cell_width {
                Some(cell) => {
                    let caret_gw = if self.preedit.is_some() || self.secure {
                        cell
                    } else {
                        self.layout
                            .clusters
                            .iter()
                            .find(|c| c.start <= shown && shown < c.end)
                            .map_or(cell, |c| c.width.max(cell))
                            .min(self.rect.width.max(cell))
                    };
                    self.rect.width - caret_gw
                }
                None => {
                    let Some(line) = self.layout.lines.first() else { return };
                    let (shift, width) = self.line_placement(line);
                    if width > self.rect.width {
                        let room = (self.rect.width - CARET_WIDTH).max(0.0);
                        let x = (caret.x + shift).clamp(0.0, width);
                        let previous = if previous_x.is_finite() { previous_x } else { 0.0 };
                        // Direction comes from shaping, independent of physical alignment.
                        // Leave the caret gutter at the logical end of the line.
                        self.start_scroll = if line.rtl { width - self.rect.width } else { 0.0 };
                        let limit = if line.rtl { self.start_scroll } else { width - room };
                        let left = if line.rtl { limit - previous } else { previous };
                        self.scroll.0 = left.clamp((x - room).max(0.0).min(limit), x.min(limit));
                        if let Some(preedit) = self.preedit.clone() {
                            self.reveal(preedit, shown);
                        }
                    }
                    return;
                }
            };
            let mut sx = (caret.x - room.max(0.0)).max(0.0);
            // Snap discrete cell-grid horizontal scroll onto a grapheme boundary so wide CJK/emoji
            // glyphs align identically with `tui/src/paint.rs`.
            if sx > 0.0 && self.layout.cells && !self.secure {
                for c in &self.layout.clusters {
                    if c.width > 0.0 && c.x < sx && c.x + c.width > sx {
                        let next_start = c.x + c.width;
                        if next_start <= caret.x && caret.x <= next_start + room.max(0.0) {
                            sx = next_start;
                        } else {
                            sx = c.x;
                        }
                        break;
                    }
                    if c.x >= sx {
                        break;
                    }
                }
            }
            self.scroll.0 = sx;
        }
    }

    // Navigation does not change shaping. Reuse this layout for the new insertion point.
    pub(super) fn scroll_after(mut self, caret: usize) -> f32 {
        self.scroll_to(caret, self.inline_scroll());
        self.inline_scroll()
    }

    /// Keep a fitting insertion visible as well as its caret. At a bidi boundary the
    /// nearest caret can belong to a different run, so use the actual cluster extents.
    fn reveal(&mut self, range: Range<usize>, caret: usize) {
        let Some(line) = self.layout.lines.first() else { return };
        let (shift, width) = self.line_placement(line);
        if width <= self.rect.width || range.is_empty() {
            return;
        }
        let edge = self.layout.caret(&self.shown, caret).x + shift;
        let mut left = edge;
        let mut right = edge + CARET_WIDTH;
        for c in &self.layout.clusters[line.clusters.clone()] {
            if c.start < range.end && range.start < c.end {
                left = left.min(c.x + shift);
                right = right.max(c.x + shift + c.width);
            }
        }
        let lower = (right.min(width) - self.rect.width).max(0.0);
        if lower <= left {
            self.scroll.0 = self.scroll.0.clamp(lower, left);
        }
    }

    pub(super) fn scroll_after_insert(mut self, range: Range<usize>) -> f32 {
        let shown = self.to_shown(range.start)..self.to_shown(range.end);
        let end = shown.end;
        self.reveal(shown, end);
        self.inline_scroll()
    }

    /// The hint uses the same starting edge as a blurred value, with its own
    /// layout and no value spans, password masking or composition.
    pub fn placeholder(&self, measurer: &dyn TextMeasurer, text: &'a str) -> Self {
        let mut hint = Self {
            value: text,
            shown: Cow::Borrowed(text),
            layout: measurer.text_layout(text, &self.style, &[], self.wrap_width()),
            preedit: None,
            preedit_cursor: None,
            secure: false,
            ranges: Vec::new(),
            scroll: (0.0, 0.0),
            start_scroll: 0.0,
            ..*self
        };
        hint.show_start();
        hint
    }

    /// The text drawn: with bullets for a password, and with the text being composed.
    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// The text being composed, in bytes of [`Self::shown`].
    pub fn preedit(&self) -> Option<Range<usize>> {
        self.preedit.clone()
    }

    /// The box inside border and padding, in the coordinates of the field's rectangle.
    pub fn rect(&self) -> LayoutRect {
        self.rect
    }

    /// Where the text starts, moved by scrolling.
    pub fn origin(&self) -> (f32, f32) {
        (self.rect.x - self.scroll.0, self.rect.y - self.scroll.1)
    }

    /// The style of the text and the ranges that differ from it, as it was laid out: shaping
    /// [`Self::shown`] with them puts every letter where this says it is.
    pub fn style(&self) -> (&TextStyle<&'a str>, &[StyledRange]) {
        (&self.style, &self.ranges)
    }

    /// The width at which the text wraps; none for a single line.
    pub fn wrap_width(&self) -> Option<f32> {
        self.multiline.then_some(self.rect.width)
    }

    fn to_shown(&self, offset: usize) -> usize {
        let offset = clamp_grapheme_boundary(self.value, offset);
        let at = if self.secure {
            grapheme_count(&self.value[..offset]) * BULLET.len()
        } else {
            offset
        };
        match &self.preedit {
            Some(p) if at > p.start => at + p.len(),
            _ => at,
        }
    }

    fn to_value(&self, shown: usize) -> usize {
        let at = match &self.preedit {
            Some(p) if shown > p.start => shown.saturating_sub(p.len()).max(p.start),
            _ => shown,
        };
        if self.secure {
            let stops = grapheme_boundaries(self.value);
            stops
                .get(at / BULLET.len())
                .copied()
                .unwrap_or(self.value.len())
        } else {
            clamp_grapheme_boundary(self.value, at)
        }
    }

    fn placed(&self, x: f32, y: f32, width: f32, height: f32) -> LayoutRect {
        let (ox, oy) = self.origin();
        LayoutRect {
            x: ox + x,
            y: oy + y,
            width,
            height,
        }
    }

    /// Translation from the shaper's coordinates and the visual width of this line.
    /// The shaper can already have right-aligned an RTL run. Measure both visual edges,
    /// independently of byte order, before placing it in the field's writing direction.
    fn line_placement(&self, line: &TextLine) -> (f32, f32) {
        let clusters = &self.layout.clusters[line.clusters.clone()];
        let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
        for c in clusters {
            left = left.min(c.x);
            right = right.max(c.x + c.width);
        }
        if clusters.is_empty() {
            (left, right) = (0.0, 0.0);
        }
        let width = right - left;
        let free = (self.rect.width - width).max(0.0);
        let x = if self.layout.cells {
            // Terminal painting pads RTL lines by whole cells.
            if self.rtl && self.scroll.0 == 0.0 { free } else { 0.0 }
        } else {
            match self.style.text_align {
                TextAlign::Center => free * 0.5,
                TextAlign::Right => free,
                TextAlign::Start | TextAlign::Justify if self.rtl => free,
                TextAlign::End if !self.rtl => free,
                _ => 0.0,
            }
        };
        (x - left, width)
    }

    /// Visual lines paired with the horizontal shift to apply to their shaped glyphs.
    pub fn lines(&self) -> impl Iterator<Item = (&TextLine, f32)> {
        self.layout.lines.iter().map(|line| (line, self.line_placement(line).0))
    }

    fn line_at_y(&self, y: f32) -> usize {
        self.layout.lines.partition_point(|line| line.y + line.height <= y)
            .min(self.layout.lines.len().saturating_sub(1))
    }

    fn line_shift(&self, index: usize) -> f32 {
        self.layout.lines.get(index).map_or(0.0, |line| self.line_placement(line).0)
    }

    fn place_boxes(&self, range: Range<usize>, boxes: &mut [CaretRect]) {
        let (ox, oy) = self.origin();
        // The layout emits one group of fragments per selected line, in line order.
        // Match by index. Multiplying a fractional line height by n and adding it
        // n times can give different edges even when the lines touch.
        let first = self.layout.line_at(range.start);
        let selected = self.layout.lines.iter().skip(first)
            .take_while(|line| line.start < range.end)
            .filter(|line| {
                if line.start == line.end {
                    return range.start <= line.start;
                }
                self.layout.clusters[line.clusters.clone()].iter()
                    .any(|c| c.start.max(range.start) < c.end.min(range.end))
            });
        for (line, fragments) in selected.zip(boxes.chunk_by_mut(|a, b| a.y == b.y)) {
            let shift = self.line_placement(line).0;
            for b in fragments {
                b.x += shift;
                if line.start == line.end {
                    // A selected blank line has a synthetic marker with no glyph advance.
                    b.x = b.x.min((self.rect.width - b.width).max(0.0));
                }
                b.x += ox;
                b.y += oy;
            }
        }
    }

    fn insertion(&self, shown: usize) -> LayoutRect {
        let c = self.layout.caret(&self.shown, shown);
        let cw = self.cell_width.unwrap_or(CARET_WIDTH).min(self.rect.width);
        let x = c.x + self.line_shift(self.layout.line_at(shown));
        self.placed(x, c.y, cw, c.height)
    }

    /// The insertion edge, before fitting the painted bar into the viewport.
    pub(super) fn goal_x(&self, offset: usize) -> f32 {
        self.insertion(self.resolved_caret_shown(offset)).x
    }

    fn caret_in(&self, shown: usize) -> LayoutRect {
        let mut rect = self.insertion(shown);
        let right = self.rect.x + self.rect.width;
        if rect.x <= right + f32::EPSILON * right.abs() {
            rect.x = rect.x.min(right - rect.width);
        }
        rect
    }

    /// The caret at `offset`; while composing, at the active preedit cursor (else preedit end).
    pub fn caret(&self, offset: usize) -> LayoutRect {
        self.caret_in(self.resolved_caret_shown(offset))
    }

    /// Where an input method puts its window: the first line of the text being composed, else the
    /// caret.
    pub fn ime_rect(&self, offset: usize) -> LayoutRect {
        self.preedit_boxes()
            .first()
            .copied()
            .unwrap_or_else(|| self.caret(offset))
    }

    fn boxes_in(&self, shown: Range<usize>) -> Vec<LayoutRect> {
        let (left, right) = (self.rect.x, self.rect.x + self.rect.width);
        let mut boxes = self.layout.boxes(&self.shown, shown.clone());
        self.place_boxes(shown, &mut boxes);
        boxes.into_iter()
            .filter_map(|b| {
                let mut b = LayoutRect { x: b.x, y: b.y, width: b.width, height: b.height };
                let end = (b.x + b.width).min(right);
                b.x = b.x.max(left);
                b.width = end - b.x;
                (b.width > 0.0).then_some(b)
            })
            .collect()
    }

    /// The boxes of a selection, line by line, cut at the sides of the field.
    pub fn boxes(&self, range: Range<usize>) -> Vec<LayoutRect> {
        self.boxes_in(self.to_shown(range.start)..self.to_shown(range.end))
    }

    /// The boxes under the text being composed.
    pub fn preedit_boxes(&self) -> Vec<LayoutRect> {
        self.preedit
            .clone()
            .map_or_else(Vec::new, |p| self.boxes_in(p))
    }

    /// The place in the value nearest to a point.
    pub fn hit(&self, x: f32, y: f32) -> usize {
        let (ox, oy) = self.origin();
        // A single line is hit wherever above or below it the pointer is.
        let y = if self.multiline { y - oy } else { 0.0 };
        let shift = self.line_shift(self.line_at_y(y));
        self.to_value(self.layout.hit(&self.shown, x - ox - shift, y).byte_offset)
    }

    /// The place one line below (or above) `offset` nearest to `x`, a viewport coordinate; none
    /// past the last (first) line.
    pub fn next_line(&self, offset: usize, down: bool, x: f32) -> Option<usize> {
        let line = self.layout.line_at(self.to_shown(offset));
        let next = if down { line + 1 } else { line.checked_sub(1)? };
        let target = self.layout.lines.get(next)?;
        let hit = self
            .layout
            .hit_line(&self.shown, next, x - self.origin().0 - self.line_shift(next))
            .byte_offset;
        Some(self.to_value(self.on_line(target.start, target.end, next, hit)))
    }

    /// `offset` moved off the end of a wrapped line, where the caret would stand on the next one.
    fn on_line(&self, start: usize, end: usize, line: usize, offset: usize) -> usize {
        let wraps = self
            .layout
            .lines
            .get(line + 1)
            .is_some_and(|next| next.start == end);
        if wraps && offset >= end {
            prev_grapheme_boundary(&self.shown, end).max(start)
        } else {
            offset
        }
    }

    /// Whether the line that `offset` stands on reads from right to left.
    pub fn reads_from_right(&self, offset: usize) -> bool {
        let line = self.layout.line_at(self.to_shown(offset));
        self.layout.lines.get(line).is_some_and(|line| line.rtl) || (self.layout.cells && self.rtl)
    }

    /// Start and end of the visual line that `offset` stands on.
    pub fn line_bounds(&self, offset: usize) -> (usize, usize) {
        let ix = self.layout.line_at(self.to_shown(offset));
        let Some(line) = self.layout.lines.get(ix) else {
            return (0, self.value.len());
        };
        let end = self.on_line(line.start, line.end, ix, line.end);
        (self.to_value(line.start), self.to_value(end))
    }
}
