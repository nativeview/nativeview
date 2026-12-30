//! How large a field with formatted text is ([`RichTextMeasure`]).

use std::ops::Range;

use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size, StyledRange, TextStyle,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{FontStyle, OverflowWrap, Typography, WhiteSpace};

use crate::{TextInput, TextInputSpan, TextInputSpansView, is_rich, painted_spans};

use super::geometry::{CARET_WIDTH, is_multiline_node, resolved_font_family, resolved_typography};

/// A [`rich`](crate::TextInput::rich) field is as high as its text and grows with it, like a
/// paragraph; in a browser it does so by itself. Other fields keep the size their style gives them.
#[derive(Debug, Default, Clone, Copy)]
pub struct RichTextMeasure;

/// How the text of a field is set.
pub(super) fn text_style(store: &NodeStore, node: NodeId, multiline: bool) -> TextStyle<&str> {
    let (font_size, font_weight) = resolved_typography(store, node);
    let (font_style, line_height) = store.try_row::<Typography>(node).map_or(
        (FontStyle::Normal, nativeview_store::Length::AUTO),
        |t| (t.font_style(), t.line_height()),
    );
    TextStyle {
        font_family: resolved_font_family(store, node),
        text_align: super::geometry::resolved_text_align(store, node),
        font_size,
        font_weight,
        font_style,
        line_height,
        white_space: if multiline {
            WhiteSpace::PreWrap
        } else {
            WhiteSpace::NoWrap
        },
        overflow_wrap: OverflowWrap::BreakWord,
        ..TextStyle::default()
    }
}

/// The ranges that take another width than the rest of the text, moved behind a preedit.
pub(super) fn styled_ranges(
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

impl LeafMeasureHook for RichTextMeasure {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx
            .store
            .try_row::<TextInput>(ctx.node)
            .filter(|&row| is_rich(row))?;
        let multiline = is_multiline_node(ctx.store, ctx.node);
        let style = text_style(ctx.store, ctx.node, multiline);
        let ranges = styled_ranges(painted_spans(ctx.store, row, false), None);
        let known = ctx.known_dimensions.width.map(|w| w - ctx.insets().x());
        let room = match ctx.available_space.width {
            AvailableSpace::Definite(room) => Some(room),
            AvailableSpace::MinContent | AvailableSpace::MaxContent => known,
        };
        let room = room.map(|room| room.max(1.0));
        let wraps_at = room.filter(|_| multiline);
        let text = ctx
            .text_measurer
            .text_layout(row.value(), &style, &ranges, wraps_at);
        let ends = text.clusters.iter().map(|c| c.x + c.width);
        // The caret stands behind the last letter.
        let width = ends.fold(0.0, f32::max).ceil() + CARET_WIDTH;
        let least = ctx.available_space.width == AvailableSpace::MinContent;
        Some(Size {
            width: match room {
                Some(room) => width.min(room),
                // It can get as narrow as its place, and wraps or scrolls then.
                None if least => 0.0,
                None => width,
            },
            height: text
                .lines
                .last()
                .map_or(0.0, |line| line.y + line.height)
                .ceil(),
        })
    }
}
