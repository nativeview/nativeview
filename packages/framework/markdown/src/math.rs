//! Display (`$$...$$`) and inline (`$...$`) LaTeX math renderers for `nativeview-markdown`.
//!
//! When the opt-in `math` Cargo feature is enabled, renders native `nativeview_math::MathView`
//! components with spoken-text screen-reader labels (`AriaRole::Image`) and theme/Dynamic Type
//! synchronization. When disabled, renders styled monospace fallback views with zero
//! `nativeview-math` dependency.

use nativeview_abi::{ColorRgba, FlexAlign};
#[cfg(feature = "math")]
use nativeview_math::{MathDisplayMode, MathView};
use nativeview_store::Length;
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
#[cfg(not(feature = "math"))]
use nativeview_tables::tables::{AriaRole, FontStyle, TextDecoration, WhiteSpace};
use nativeview_tables::tables::{Display, Layout, Overflow, ScrollAxes};
use nativeview_ui::use_theme;
#[cfg(feature = "math")]
use nativeview_view::{component, table_fn, AnyModifier, Match, Node, Prop, ScrollProps, View};
#[cfg(not(feature = "math"))]
use nativeview_view::{
    component, table_fn, AnyModifier, AriaProps, Node, Prop, ScrollProps, Text, View,
};

use crate::host::test_id_prefix;
use crate::recipes::use_prose_cx;

#[inline]
fn margin_x_auto() -> AnyModifier {
    AnyModifier::new(table_fn(|tx, node| {
        tx.edit::<Layout>(node)
            .margin_left(Length::AUTO)
            .margin_right(Length::AUTO);
    }))
}

/// Renders a block-level display LaTeX equation (`Block::Math`).
#[component]
pub fn MathBlockView(
    /// Raw LaTeX expression.
    latex: String,
    /// Stable scope key for test IDs.
    scope_key: String,
) -> impl View {
    let prose = use_prose_cx();
    let prefix = test_id_prefix();

    #[cfg(feature = "math")]
    {
        let view_tid = format!("{prefix}-math-view-{scope_key}");
        Node::new()
            .test_id(format!("{prefix}-math-block-{scope_key}"))
            .data_slot("md-math-block")
            .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
            .class(prose.class(|s| &s.slots.math_block))
            .style(move || {
                TypedStyle::new()
                    .direction(LayoutDirection::Ltr)
                    .overflow_x(Overflow::Auto)
            })
            .child(
                Node::new()
                    .with(margin_x_auto())
                    .style(
                        TypedStyle::new()
                            .direction(LayoutDirection::Ltr)
                            .flex_row()
                            .flex_shrink(0.0)
                            .align_items(FlexAlign::Center),
                    )
                    .child(Match::new(
                        move || {
                            let theme = use_theme();
                            let size_bits =
                                (theme.typography.docs_body.size * 1.15).round().to_bits();
                            (theme.text.primary, size_bits)
                        },
                        move |&(color, size_bits): &(ColorRgba, u32)| {
                            MathView::builder()
                                .tex(latex.clone())
                                .display(MathDisplayMode::Display)
                                .font_size(f32::from_bits(size_bits))
                                .color(Some(color))
                                .test_id(Some(view_tid.clone()))
                                .build()
                        },
                    )),
            )
    }

    #[cfg(not(feature = "math"))]
    {
        Node::new()
            .test_id(format!("{prefix}-math-block-{scope_key}"))
            .data_slot("md-math-block")
            .aria(AriaProps::new().role(AriaRole::Code).label(latex.clone()))
            .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
            .class(prose.class(|s| &s.slots.math_block))
            .style(move || {
                TypedStyle::new()
                    .direction(LayoutDirection::Ltr)
                    .overflow_x(Overflow::Auto)
            })
            .child(
                Node::new()
                    .with(margin_x_auto())
                    .style(
                        TypedStyle::new()
                            .direction(LayoutDirection::Ltr)
                            .flex_row()
                            .flex_shrink(0.0)
                            .align_items(FlexAlign::Center),
                    )
                    .child(Text(latex).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .direction(LayoutDirection::Ltr)
                            .white_space(WhiteSpace::Pre)
                            .font_size(theme.typography.code.size)
                            .font_family(theme.typography.code.family.css())
                            .line_height_ratio(theme.typography.code.line_height)
                            .color(theme.text.primary)
                    })),
            )
    }
}

/// Renders an inline LaTeX math span (`Inline::Math`).
#[component]
pub fn InlineMathView(
    /// Raw LaTeX expression.
    latex: String,
    /// Inherited font size in points.
    font_size: Prop<u32>,
    /// Optional explicit foreground color override.
    color_override: Option<ColorRgba>,
    /// Whether the span is nested inside a link and should adopt link foreground color.
    use_link_color: bool,
    /// Whether the span sits inside `**strong**` text (bold monospace fallback without `math`).
    #[prop(default = false)]
    strong: bool,
    /// Whether the span sits inside `*emphasis*` (italic monospace fallback without `math`).
    #[prop(default = false)]
    italic: bool,
    /// Whether the span sits inside `~~strikethrough~~` (struck monospace fallback without
    /// `math`).
    #[prop(default = false)]
    strike: bool,
) -> impl View {
    let font_size = font_size.into_copy();
    let test_id = format!("{}-inline-math", test_id_prefix());
    let resolve_color = move || {
        if let Some(c) = color_override {
            c
        } else if use_link_color {
            use_theme().text.link
        } else {
            use_theme().text.primary
        }
    };

    #[cfg(feature = "math")]
    {
        // Typeset math keeps its own TeX styling; run formatting only shapes the text fallback.
        let _ = (strong, italic, strike);
        Node::new()
            .data_slot("md-math-inline")
            .style(
                TypedStyle::new()
                    .direction(LayoutDirection::Ltr)
                    .display(Display::InlineFlex)
                    .align_items(FlexAlign::Center),
            )
            .child(Match::new(
                move || (resolve_color(), font_size.get()),
                move |&(color, fs): &(ColorRgba, u32)| {
                    MathView::builder()
                        .tex(latex.clone())
                        .display(MathDisplayMode::Inline)
                        .font_size(fs as f32)
                        .color(Some(color))
                        .test_id(Some(test_id.clone()))
                        .build()
                },
            ))
    }

    #[cfg(not(feature = "math"))]
    {
        Text(latex)
            .test_id(test_id)
            .data_slot("md-math-inline")
            .aria(AriaProps::new().role(AriaRole::Code))
            .style(move || {
                let theme = use_theme();
                let code_size = font_size.get().saturating_sub(1).max(11) as f32;
                let code_font = theme.typography.code.family.css();
                let mut st = TypedStyle::new()
                    .direction(LayoutDirection::Ltr)
                    .display(Display::Inline)
                    .font_size(code_size)
                    .font_family(code_font)
                    .color(resolve_color())
                    .padding_xy(4.0, 1.0)
                    .radius(4.0)
                    .bg(theme.surface.subtle)
                    .border(1.0, theme.border.default);
                if strong {
                    st = st.font_weight(700);
                }
                if italic {
                    st = st.font_style(FontStyle::Italic);
                }
                if strike {
                    st = st.text_decoration(TextDecoration::LINE_THROUGH);
                }
                st
            })
    }
}
