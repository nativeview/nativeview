//! Run typography, flattened run / piece representation, `NvParagraphSpan` paragraph segments,
//! and wrapping rows interleaving segments with inline widget boxes.

use nativeview_abi::ColorRgba;
use nativeview_reactive::CopyProp;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, Display, FontStyle, OverflowWrap, TextContent, TextDecoration, VerticalAlign,
    WhiteSpace,
};
use nativeview_ui::Theme;
use nativeview_view::{AnyView, AriaProps, Node, Text, table_fn};
use nativeview_web_html::SemanticElement;

use crate::host::MarkdownHostContext;
use crate::html::{data_slot_mod, html_semantic};
use crate::recipes::ProseCx;
use crate::view::MarkdownSelectable;

/// Accumulated inline formatting threaded down while flattening nested inlines into runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct RunStyle {
    pub(super) strong: bool,
    pub(super) italic: bool,
    pub(super) strike: bool,
    pub(super) underline: bool,
    pub(super) highlight: bool,
    pub(super) kbd: bool,
    pub(super) sub: bool,
    pub(super) sup: bool,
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

    fn data_slot(self) -> Option<&'static str> {
        if self.highlight {
            Some("md-mark")
        } else if self.sub {
            Some("md-sub")
        } else if self.sup {
            Some("md-sup")
        } else if self.underline {
            Some("md-underline")
        } else {
            None
        }
    }
}

/// Pre-resolved typography inputs shared by every run of one `InlinesView` (zero per-run
/// reactive `use_theme()` effects).
#[derive(Clone)]
pub(super) struct ResolvedRunTheme {
    pub(super) theme: Theme,
    pub(super) font_size: u32,
    pub(super) base_weight: u16,
    pub(super) strong_weight: u16,
    pub(super) color_override: Option<ColorRgba>,
    pub(super) inline_code_slot: Option<TypedStyle>,
    pub(super) link_slot: Option<TypedStyle>,
}

impl ResolvedRunTheme {
    pub(super) fn style(&self, st: RunStyle, code: bool) -> TypedStyle {
        let theme = &self.theme;
        let fs = self.font_size;
        let size = if st.sub || st.sup {
            (fs as f32 * 0.75).max(10.0)
        } else if st.kbd {
            (fs as f32 * 0.85).max(11.0)
        } else if code {
            (fs as f32 * 0.9).max(11.0)
        } else {
            fs as f32
        };
        let weight = if st.strong {
            self.strong_weight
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
            .font_size(size)
            .font_weight(weight)
            .color(color);
        if st.italic {
            style = style.font_style(FontStyle::Italic);
        }
        let mut decoration = TextDecoration::NONE;
        if st.strike {
            decoration = decoration.union(TextDecoration::LINE_THROUGH);
        }
        if st.underline || (st.strike && st.link) {
            decoration = decoration.union(TextDecoration::UNDERLINE);
        }
        if decoration != TextDecoration::NONE {
            style = style.text_decoration(decoration);
        }
        if st.highlight {
            style = style
                .bg(theme.status.warning.subtle)
                .padding_xy(2.0, 0.0)
                .radius(3.0);
        }
        if st.kbd {
            style = style
                .display(Display::Inline)
                .font_family(theme.typography.code.family.css())
                .font_weight(weight.max(500));
        }
        if st.sub {
            style = style.vertical_align(VerticalAlign::Sub);
        } else if st.sup {
            style = style.vertical_align(VerticalAlign::Super);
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
    pub(super) rt: ResolvedRunTheme,
    pub(super) font_size_prop: CopyProp<u32>,
    pub(super) prose: ProseCx,
    pub(super) host: Option<MarkdownHostContext>,
    pub(super) line_height: Option<f32>,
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
    pub(super) fn into_view(self, rt: &ResolvedRunTheme) -> AnyView {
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

/// Styled text run (`TextContent`) with its Web semantic element and static pre-resolved style.
pub(super) fn text_view(text: String, st: RunStyle, rt: &ResolvedRunTheme) -> AnyView {
    let mut run = Text(text).style(rt.style(st, false));
    if let Some(el) = st.semantic() {
        run = run.with(html_semantic(el));
    }
    if let Some(slot) = st.data_slot() {
        run = run.with(data_slot_mod(slot));
    }
    AnyView::new(run)
}

/// Inline code run (`md-inline-code`) styled with the pre-resolved prose `inline_code` slot
/// (chip background + radius) and the theme code font.
pub(super) fn code_run(code: String, rt: &ResolvedRunTheme, st: RunStyle, prefix: &str) -> AnyView {
    let run_style = rt.style(st, true);
    let combined = match &rt.inline_code_slot {
        Some(slot) => {
            let mut s = slot.clone();
            s.merge(&run_style);
            s
        }
        None => run_style,
    };
    AnyView::new(
        Text(code)
            .test_id(format!("{prefix}-inline-code"))
            .data_slot("md-inline-code")
            .aria(AriaProps::new().role(AriaRole::Code))
            .style(combined),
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

/// One `NvParagraphSpan` inline formatting root holding `runs` with static pre-resolved style
/// (zero per-segment reactive effects).
pub(super) fn paragraph_segment(
    runs: Vec<Run>,
    hard_break: bool,
    cx: &InlineCx,
    fill: bool,
) -> Node {
    let views: Vec<AnyView> = runs.into_iter().map(|r| r.into_view(&cx.rt)).collect();
    let test_id = if fill {
        format!("{}-inlines", cx.prefix)
    } else {
        format!("{}-inline-segment", cx.prefix)
    };
    let line_height = cx
        .line_height
        .unwrap_or_else(|| default_line_height(cx.rt.font_size));
    let mut st = TypedStyle::new()
        .color(cx.rt.color_override.unwrap_or(cx.rt.theme.text.primary))
        .font_size(cx.rt.font_size as f32)
        .line_height_ratio(line_height)
        .font_weight(cx.rt.theme.typography.body.weight)
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .user_select(cx.selectable.user_select());
    if hard_break {
        // `pre-line` keeps `\n` hard breaks while still collapsing CommonMark spaces.
        st = st.white_space(WhiteSpace::PreLine);
    }
    if fill {
        st = st.width_pct(100.0);
    } else {
        st = st.display(Display::Inline);
    }
    let inline_root_mod = table_fn(|tx, node| {
        tx.edit::<TextContent>(node).text("");
    });
    Node::new()
        .test_id(test_id)
        .with(inline_root_mod)
        .with(data_slot_mod("md-inline-text"))
        .aria(AriaProps::new().role(AriaRole::Text))
        .style(st)
        .child(AnyView::new(views))
}

/// Inline-flow paragraph interleaving text runs with inline embedded widget boxes (`<Kbd>`,
/// `<Badge>`, inline `<Image>`, rendered math) inside ONE `NvParagraphSpan` paragraph root so
/// all hosts wrap text and inline widgets seamlessly as a single flowing paragraph.
pub(super) fn mixed_row(pieces: Vec<Piece>, cx: &InlineCx, fill: bool) -> Node {
    let mut hard_break = false;
    let mut views: Vec<AnyView> = Vec::with_capacity(pieces.len() * 2);
    for piece in pieces {
        match piece {
            Piece::Segment {
                runs,
                hard_break: hb,
            } => {
                hard_break |= hb;
                for run in runs {
                    views.push(run.into_view(&cx.rt));
                }
            }
            Piece::Widget(view) => views.push(view),
        }
    }
    let test_id = if fill {
        Some(format!("{}-inlines", cx.prefix))
    } else {
        None
    };
    let line_height = cx
        .line_height
        .unwrap_or_else(|| default_line_height(cx.rt.font_size));
    let mut st = TypedStyle::new()
        .color(cx.rt.color_override.unwrap_or(cx.rt.theme.text.primary))
        .font_size(cx.rt.font_size as f32)
        .line_height_ratio(line_height)
        .font_weight(cx.rt.theme.typography.body.weight)
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .user_select(cx.selectable.user_select());
    if hard_break {
        st = st.white_space(WhiteSpace::PreLine);
    }
    if fill {
        st = st.width_pct(100.0);
    } else {
        st = st.display(Display::InlineBlock);
    }
    let inline_root_mod = table_fn(|tx, node| {
        tx.edit::<TextContent>(node).text("");
    });
    Node::new()
        .test_id(test_id)
        .with(inline_root_mod)
        .with(data_slot_mod("md-inline-text"))
        .aria(AriaProps::new().role(AriaRole::Text))
        .style(st)
        .children(views)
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
