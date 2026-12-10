//! Run typography, flattened run / piece representation, `NvParagraphSpan` paragraph segments,
//! and wrapping rows interleaving segments with inline widget boxes.

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_reactive::CopyProp;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, Display, FlexWrap, FontStyle, OverflowWrap, TextDecoration, WhiteSpace,
};
use nativeview_ui::{AttributedText, use_theme};
use nativeview_view::{AnyView, AriaProps, Node, Text};
use nativeview_web_html::SemanticElement;

use crate::host::MarkdownHostContext;
use crate::html::{data_slot_mod, html_semantic};
use crate::recipes::ProseCx;
use crate::view::MarkdownSelectable;

/// No-break space pinning a widget-adjacent segment edge space.
const NBSP: char = '\u{00A0}';

/// Accumulated inline formatting threaded down while flattening nested inlines into runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct RunStyle {
    pub(super) strong: bool,
    pub(super) italic: bool,
    pub(super) strike: bool,
    pub(super) link: bool,
}

impl RunStyle {
    /// Innermost-dominant semantic HTML element for a flattened run on Web.
    fn semantic(self) -> Option<SemanticElement> {
        if self.strike {
            Some(SemanticElement::Strike)
        } else if self.strong {
            Some(SemanticElement::Strong)
        } else if self.italic {
            Some(SemanticElement::Em)
        } else {
            None
        }
    }
}

/// Copyable typography inputs shared by every run of one `InlinesView`.
#[derive(Clone, Copy)]
pub(super) struct RunTheme {
    pub(super) font_size: CopyProp<u32>,
    pub(super) base_weight: u16,
    pub(super) color_override: Option<ColorRgba>,
}

impl RunTheme {
    pub(super) fn style(self, st: RunStyle, code: bool) -> TypedStyle {
        let theme = use_theme();
        let fs = self.font_size.get();
        let size = if code {
            fs.saturating_sub(1).max(11)
        } else {
            fs
        };
        let weight = if st.strong {
            700
        } else if st.link {
            self.base_weight.max(500)
        } else {
            self.base_weight
        };
        let color = if st.link {
            theme.text.link
        } else if st.strike {
            theme.text.secondary
        } else {
            self.color_override.unwrap_or(theme.text.primary)
        };
        let mut style = TypedStyle::new()
            .font_size(size as f32)
            .font_weight(weight)
            .color(color);
        if st.italic {
            style = style.font_style(FontStyle::Italic);
        }
        if st.strike {
            // A run's own decoration replaces the inherited link underline, so struck link runs
            // carry both lines explicitly.
            let decoration = if st.link {
                TextDecoration::LINE_THROUGH.union(TextDecoration::UNDERLINE)
            } else {
                TextDecoration::LINE_THROUGH
            };
            style = style.text_decoration(decoration);
        }
        if code {
            style = style
                .display(Display::Inline)
                .font_family(theme.typography.code.family.css());
        }
        style
    }
}

/// Rendering context captured once per `InlinesView`.
#[derive(Clone)]
pub(super) struct InlineCx {
    pub(super) rt: RunTheme,
    pub(super) prose: ProseCx,
    pub(super) host: Option<MarkdownHostContext>,
    pub(super) line_height: CopyProp<Option<f32>>,
    pub(super) selectable: MarkdownSelectable,
    pub(super) prefix: &'static str,
}

/// One flattened run: plain text kept as data until its segment is assembled (so widget-adjacent
/// edges can be adjusted), or an already-built run view (code, link, math fallback).
pub(super) enum Run {
    Text(String, RunStyle),
    View(AnyView),
}

impl Run {
    pub(super) fn into_view(self, rt: RunTheme) -> AnyView {
        match self {
            Self::Text(text, st) => text_view(text, st, rt),
            Self::View(view) => view,
        }
    }
}

/// One flattened output piece: a contiguous paragraph segment or an inline widget box.
pub(super) enum Piece {
    Segment { runs: Vec<Run>, hard_break: bool },
    Widget(AnyView),
}

/// Styled text run (`TextContent`) with its Web semantic element.
pub(super) fn text_view(text: String, st: RunStyle, rt: RunTheme) -> AnyView {
    let mut run = Text(text).style(move || rt.style(st, false));
    if let Some(el) = st.semantic() {
        run = run.with(html_semantic(el));
    }
    AnyView::new(run)
}

/// Inline code run (`md-inline-code`) styled with the prose `inline_code` slot (chip background
/// + radius) and the theme code font.
pub(super) fn code_run(
    code: String,
    rt: RunTheme,
    st: RunStyle,
    prose: &ProseCx,
    prefix: &str,
) -> AnyView {
    AnyView::new(
        Text(code)
            .test_id(format!("{prefix}-inline-code"))
            .data_slot("md-inline-code")
            .aria(AriaProps::new().role(AriaRole::Code))
            .class(prose.class(|s| &s.slots.inline_code))
            .style(move || rt.style(st, true)),
    )
}

pub(super) fn default_line_height(fs: u32) -> f32 {
    if fs >= 18 {
        1.25
    } else if fs <= 13 {
        1.45
    } else {
        1.65
    }
}

/// One `NvParagraphSpan` inline formatting root holding `runs`.
pub(super) fn paragraph_segment(
    runs: Vec<Run>,
    hard_break: bool,
    cx: &InlineCx,
    fill: bool,
) -> AttributedText {
    let (rt, line_height, selectable, prefix) = (cx.rt, cx.line_height, cx.selectable, cx.prefix);
    let views: Vec<AnyView> = runs.into_iter().map(|r| r.into_view(rt)).collect();
    let font_size = rt.font_size;
    let test_id = if fill {
        format!("{prefix}-inlines")
    } else {
        format!("{prefix}-inline-segment")
    };
    AttributedText::new()
        .test_id(test_id)
        .children(AnyView::new(views))
        .with(data_slot_mod("md-inline-text"))
        .font_size(move || Some(font_size.get() as f32))
        .line_height_ratio(move || {
            Some(
                line_height
                    .get()
                    .unwrap_or_else(|| default_line_height(font_size.get())),
            )
        })
        .nv_style(move || {
            let mut st = TypedStyle::new()
                .min_width_px(0.0)
                .overflow_wrap(OverflowWrap::BreakWord)
                .user_select(selectable.user_select());
            if let Some(c) = rt.color_override {
                st = st.color(c);
            }
            if hard_break {
                // `pre-line` keeps `\n` hard breaks while still collapsing CommonMark spaces.
                st = st.white_space(WhiteSpace::PreLine);
            }
            if fill {
                st = st.width_pct(100.0);
            } else {
                st = st.flex_shrink(1.0);
            }
            Some(st)
        })
}

/// Replaces a collapsible edge space of a segment touching an inline widget with a no-break
/// space: each segment is its own block box, and block layout trims leading / trailing collapsible
/// whitespace, which would glue `"Before "` / `" after"` onto the widget.
fn pin_widget_edge_spaces(pieces: &mut [Piece]) {
    for i in 0..pieces.len() {
        let widget_before = i > 0 && matches!(pieces[i - 1], Piece::Widget(_));
        let widget_after = matches!(pieces.get(i + 1), Some(Piece::Widget(_)));
        let Piece::Segment { runs, .. } = &mut pieces[i] else {
            continue;
        };
        if widget_before
            && let Some(Run::Text(text, _)) = runs.first_mut()
            && text.starts_with(' ')
        {
            *text = format!("{NBSP}{}", text.trim_start_matches(' '));
        }
        if widget_after
            && let Some(Run::Text(text, _)) = runs.last_mut()
            && text.ends_with(' ')
        {
            text.truncate(text.trim_end_matches(' ').len());
            text.push(NBSP);
        }
    }
}

/// Wrapping row interleaving paragraph segments with inline widget boxes.
pub(super) fn mixed_row(mut pieces: Vec<Piece>, cx: &InlineCx, fill: bool) -> Node {
    pin_widget_edge_spaces(&mut pieces);
    let children: Vec<AnyView> = pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Segment { runs, hard_break } => {
                AnyView::new(paragraph_segment(runs, hard_break, cx, false))
            }
            Piece::Widget(view) => view,
        })
        .collect();
    let selectable = cx.selectable;
    Node::new()
        .test_id(fill.then(|| format!("{}-inlines", cx.prefix)))
        .style(move || {
            let st = TypedStyle::new()
                .min_width_px(0.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .flex_wrap(FlexWrap::Wrap)
                .user_select(selectable.user_select());
            if fill { st.width_pct(100.0) } else { st }
        })
        .children(children)
}

/// Renders flattened `pieces` as one paragraph root, or a wrapping row when widgets split it.
pub(super) fn render_pieces(mut pieces: Vec<Piece>, cx: &InlineCx) -> AnyView {
    match pieces.as_slice() {
        [] | [Piece::Segment { .. }] => {
            let (runs, hard_break) = match pieces.pop() {
                Some(Piece::Segment { runs, hard_break }) => (runs, hard_break),
                _ => (Vec::new(), false),
            };
            AnyView::new(paragraph_segment(runs, hard_break, cx, true))
        }
        _ => AnyView::new(mixed_row(pieces, cx, true)),
    }
}
