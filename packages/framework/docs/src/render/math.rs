//! Display (`$$...$$`) and inline (`$...$`) LaTeX math renderers for `nativeview-docs`.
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
use nativeview_tables::tables::{AriaRole, WhiteSpace};
use nativeview_tables::tables::{Display, Layout, Overflow, ScrollAxes};
use nativeview_ui::use_theme;
#[cfg(feature = "math")]
use nativeview_view::{component, table_fn, AnyModifier, Match, Node, Prop, ScrollProps, View};
#[cfg(not(feature = "math"))]
use nativeview_view::{
    component, table_fn, AnyModifier, AriaProps, Node, Prop, ScrollProps, Text, View,
};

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
pub fn MathBlockView(latex: String, scope_key: String) -> impl View {
    #[cfg(feature = "math")]
    {
        let view_tid = format!("docs-math-view-{scope_key}");
        Node::new()
            .test_id(format!("docs-math-block-{scope_key}"))
            .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .direction(LayoutDirection::Ltr)
                    .overflow_x(Overflow::Auto)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .padding_xy(
                        theme.scaled_control_px(14.0),
                        theme.scaled_control_px(10.0),
                    )
                    .radius(8.0)
                    .bg(theme.surface.base)
                    .border(1.0, theme.border.default)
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
                            let size_bits = (theme.typography.docs_body.size * 1.15).round().to_bits();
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
            .test_id(format!("docs-math-block-{scope_key}"))
            .aria(AriaProps::new().role(AriaRole::Code).label(latex.clone()))
            .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .direction(LayoutDirection::Ltr)
                    .overflow_x(Overflow::Auto)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .padding_xy(
                        theme.scaled_control_px(14.0),
                        theme.scaled_control_px(10.0),
                    )
                    .radius(8.0)
                    .bg(theme.surface.subtle)
                    .border(1.0, theme.border.default)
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
    latex: String,
    font_size: Prop<u32>,
    color_override: Option<ColorRgba>,
    use_link_color: bool,
) -> impl View {
    let font_size = font_size.into_copy();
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
        Node::new()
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
                        .test_id(Some("docs-inline-math".to_owned()))
                        .build()
                },
            ))
    }

    #[cfg(not(feature = "math"))]
    {
        Text(latex)
            .test_id("docs-inline-math")
            .aria(AriaProps::new().role(AriaRole::Code))
            .style(move || {
                let theme = use_theme();
                let code_size = font_size.get().saturating_sub(1).max(11) as f32;
                let code_font = theme.typography.code.family.css();
                TypedStyle::new()
                    .direction(LayoutDirection::Ltr)
                    .display(Display::Inline)
                    .font_size(code_size)
                    .font_family(code_font)
                    .color(resolve_color())
                    .padding_xy(4.0, 1.0)
                    .radius(4.0)
                    .bg(theme.surface.subtle)
                    .border(1.0, theme.border.default)
            })
    }
}
