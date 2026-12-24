//! The text of one field as it stands on the screen ([`FieldText`]): what is drawn, how it is laid
//! out, and how far it is scrolled. Painting, pointer hits, and keys all read it, so that the caret
//! stands where the letters are.

use std::borrow::Cow;
use std::ops::Range;

use nativeview_engine::LayoutRect;
use nativeview_engine::editing::{
    TextFocusState, clamp_grapheme_boundary, grapheme_boundaries, grapheme_count,
    prev_grapheme_boundary,
};
use nativeview_layout::{StyledRange, TextLayout, TextMeasurer, TextStyle};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{FontStyle, OverflowWrap, WhiteSpace};

use crate::{TextInput, TextInputSpan, TextInputSpansView, painted_spans};

use super::geometry::{
    CARET_WIDTH, compute_text_input_inner_rect_for_measurer, is_multiline_node, is_secure_node,
    resolved_font_family, resolved_typography,
};

const BULLET: &str = "•";

/// One field's text, laid out. Offsets are bytes of the field's value unless they are said to be of
/// the text shown, which differs under a password mask and while an input method composes.
#[derive(Debug, Clone)]
pub struct FieldText<'a> {
    value: &'a str,
    shown: Cow<'a, str>,
    /// Text of an input method that is not in the value yet, in the text shown.
    preedit: Option<Range<usize>>,
    secure: bool,
    multiline: bool,
    style: TextStyle<&'a str>,
    ranges: Vec<StyledRange>,
    layout: TextLayout,
    rect: LayoutRect,
    scroll: (f32, f32),
}

/// The ranges that take another width than the rest of the text, moved behind a preedit.
fn styled_ranges(
    spans: Option<TextInputSpansView<'_>>,
    preedit: Option<&Range<usize>>,
) -> Vec<StyledRange> {
    let mut out = Vec::new();
    for span in spans.iter().flat_map(|view| view.iter()) {
        let TextInputSpan {
            start_byte,
            end_byte,
            font_weight,
            flags,
            ..
        } = span;
        if font_weight == 0 && !flags.italic() && !flags.monospace() {
            continue;
        }
        let mut add = |start: usize, end: usize| {
            if start < end {
                out.push(StyledRange {
                    start,
                    end,
                    font_weight,
                    italic: flags.italic(),
                    monospace: flags.monospace(),
                });
            }
        };
        let (start, end) = (start_byte as usize, end_byte as usize);
        match preedit {
            None => add(start, end),
            Some(p) => {
                add(start, end.min(p.start));
                add(start.max(p.start) + p.len(), end + p.len());
            }
        }
    }
    out
}

impl<'a> FieldText<'a> {
    /// Lays out the field `node` showing `value`. `focus` is the editing state when the field has
    /// the focus: it adds the text being composed and scrolls the caret into view.
    pub fn new(
        store: &'a NodeStore,
        measurer: &dyn TextMeasurer,
        node: NodeId,
        visual_rect: LayoutRect,
        value: &'a str,
        focus: Option<&TextFocusState>,
    ) -> Self {
        let (font_size, font_weight) = resolved_typography(store, node);
        let r = visual_rect;
        let known = [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite());
        let visual_rect = if known { r } else { LayoutRect::default() };
        let rect = compute_text_input_inner_rect_for_measurer(
            measurer,
            store,
            node,
            visual_rect,
            font_size,
        );
        let secure = is_secure_node(store, node);
        let multiline = is_multiline_node(store, node) && !secure;
        let caret = focus.map(|f| clamp_grapheme_boundary(value, f.caret_byte_index));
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
        let spans = store
            .try_row::<TextInput>(node)
            .and_then(|row| painted_spans(store, row, secure));
        let style = TextStyle {
            font_family: resolved_font_family(store, node),
            font_size,
            font_weight,
            font_style: FontStyle::Normal,
            white_space: if multiline {
                WhiteSpace::PreWrap
            } else {
                WhiteSpace::NoWrap
            },
            overflow_wrap: OverflowWrap::BreakWord,
            ..TextStyle::default()
        };
        let ranges = styled_ranges(spans, preedit.as_ref());
        let layout = measurer.text_layout(&shown, &style, &ranges, multiline.then_some(rect.width));
        let mut out = Self {
            value,
            shown,
            preedit,
            secure,
            multiline,
            style,
            ranges,
            layout,
            rect,
            scroll: (0.0, 0.0),
        };
        if let Some(caret) = caret {
            out.scroll_to(measurer, caret);
        }
        out
    }

    /// Scrolls as little as shows the caret (or the end of the text being composed).
    fn scroll_to(&mut self, measurer: &dyn TextMeasurer, caret: usize) {
        let shown = self
            .preedit
            .as_ref()
            .map_or_else(|| self.to_shown(caret), |p| p.end);
        let caret = self.layout.caret(&self.shown, shown);
        if self.multiline {
            self.scroll.1 = (caret.y + caret.height - self.rect.height.max(caret.height)).max(0.0);
        } else {
            let room = match measurer.cell_grid_size() {
                Some((cell, _)) if cell.is_finite() && cell > 0.0 => self.rect.width - cell,
                _ => (self.rect.width - CARET_WIDTH - 2.0).max(1.0),
            };
            self.scroll.0 = (caret.x - room.max(0.0)).max(0.0);
        }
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

    fn caret_in(&self, shown: usize) -> LayoutRect {
        let c = self.layout.caret(&self.shown, shown);
        self.placed(c.x, c.y, CARET_WIDTH, c.height)
    }

    /// The caret at `offset`; while composing, behind the composed text.
    pub fn caret(&self, offset: usize) -> LayoutRect {
        self.caret_in(
            self.preedit
                .as_ref()
                .map_or_else(|| self.to_shown(offset), |p| p.end),
        )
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
        self.layout
            .boxes(&self.shown, shown)
            .into_iter()
            .filter_map(|b| {
                let mut b = self.placed(b.x, b.y, b.width, b.height);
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
        self.to_value(self.layout.hit(&self.shown, x - ox, y).byte_offset)
    }

    /// The place one line below (or above) `offset` nearest to `x`, a viewport coordinate; none
    /// past the last (first) line.
    pub fn next_line(&self, offset: usize, down: bool, x: f32) -> Option<usize> {
        let line = self.layout.line_at(self.to_shown(offset));
        let next = if down { line + 1 } else { line.checked_sub(1)? };
        let target = self.layout.lines.get(next)?;
        let hit = self
            .layout
            .hit_line(&self.shown, next, x - self.origin().0)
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
        self.layout.lines.get(line).is_some_and(|line| line.rtl)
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
