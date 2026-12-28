//! Inline [`HexColorChip`] and [`HexColorInlineText`] rendering hex color tokens (`#RGB`,
//! `#RGBA`, `#RRGGBB`, `#RRGGBBAA`) with an optical swatch and theme-token contrast-safe border.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_primitives::craft::{
    HexTextSegment, contrast_safe_swatch_border_with_tokens, parse_hex_color,
    split_hex_color_segments,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, FlexWrap, WhiteSpace};
use nativeview_view::{
    AnyView, AriaProps, KeyedRemount, ModifierList, Node, OptProp, OptTextProp, Prop, Text,
    TextProp, View, component,
};

use crate::theme::{FontStack, use_theme};

/// Renders a single hex color code (`#3B82F6`, `#fff`, `#00000080`) with an optical swatch chip
/// and contrast-safe border resolved through the active theme's `border.strong` / `border.subtle`
/// tokens.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn HexColorChip(
    /// Hex color string (`#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA`).
    color: TextProp,
    /// Swatch square dimension in logical pixels (default `12.0`).
    #[prop(default = 12.0)]
    swatch_size: Prop<f32>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let color = color.into_copy();
    let swatch_size = swatch_size.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    let a11y_label = OptTextProp::Derived(Box::new(move || {
        let raw = color.get();
        Some(Cow::Owned(format!("Color {raw}")))
    }));

    let swatch = Node::new()
        .data_slot("hex-color-swatch")
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let theme = use_theme();
            let raw = color.get();
            let raw_sz = swatch_size.get();
            let sz = if raw_sz.is_finite() {
                raw_sz.clamp(8.0, 28.0)
            } else {
                12.0
            };
            let rgba = parse_hex_color(&raw).map_or(ColorRgba::TRANSPARENT, |p| p.rgba);
            let border = contrast_safe_swatch_border_with_tokens(
                rgba,
                theme.surface.subtle,
                theme.border.strong,
                theme.border.subtle,
            );
            TypedStyle::new()
                .width_px(sz)
                .min_height_px(sz)
                .aspect_ratio(1.0)
                .radius((sz * 0.25).max(2.0))
                .flex_shrink(0.0)
                .bg(rgba)
                .border(1.0, border)
        });

    Node::new()
        .test_id(test_id)
        .data_slot("hex-color-chip")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Text).label(a11y_label))
        .class(class)
        .style(move || {
            let theme = use_theme();
            TypedStyle::row()
                .align(FlexAlign::Center)
                .gap(5.0)
                .padding_xy(6.0, 2.0)
                .radius(theme.radius.sm)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.subtle)
                .white_space(WhiteSpace::NoWrap)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(swatch)
        .child(
            Text(color)
                .data_slot("hex-color-code")
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_family(FontStack::Mono.css())
                        .font_size(theme.typography.code.size)
                        .line_height_ratio(1.2)
                        .color(theme.text.primary)
                }),
        )
}

/// Renders an inline string, automatically promoting embedded hex color tokens (`#RGB`,
/// `#RRGGBB`, `#RRGGBBAA`) into [`HexColorChip`] views while preserving surrounding prose.
#[component]
pub fn HexColorInlineText(
    /// Arbitrary text possibly containing one or more hex color tokens.
    text: TextProp,
    /// Swatch square dimension in logical pixels (default `12.0`).
    #[prop(default = 12.0)]
    swatch_size: Prop<f32>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let text = text.into_copy();
    let swatch_size = swatch_size.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .data_slot("hex-color-inline-text")
        .with(with)
        .class(class)
        .style(move || {
            let theme = use_theme();
            TypedStyle::row()
                .align(FlexAlign::Center)
                .flex_wrap(FlexWrap::Wrap)
                .gap(4.0)
                .color(theme.text.primary)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(KeyedRemount::new(
            move || (text.get().into_owned(), swatch_size.get().to_bits()),
            move |(raw, sz_bits): &(String, u32)| {
                let sz = f32::from_bits(*sz_bits);
                let mut children: Vec<AnyView> = Vec::new();
                for seg in split_hex_color_segments(raw) {
                    match seg {
                        HexTextSegment::Text(t) => {
                            children.push(AnyView::new(Text(t.to_owned())));
                        }
                        HexTextSegment::Color { raw: tok, .. } => {
                            children.push(AnyView::new(
                                HexColorChip::builder()
                                    .color(tok.to_owned())
                                    .swatch_size(sz)
                                    .build(),
                            ));
                        }
                    }
                }
                AnyView::new(children)
            },
        ))
}
