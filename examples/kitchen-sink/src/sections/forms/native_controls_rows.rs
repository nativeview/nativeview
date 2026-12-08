//! Shared comparison row layout and Rows 8–9 (`NativeSegmentedControl`, `NativeColorPicker`)
//! for Kitchen Sink's [`super::native_controls_card::NativeControlsCard`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Overflow, TextAlign, WhiteSpace};
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, ListOption, NativeColorPicker, NativeSegmentedControl, Pressable,
};
use nativeview_view::{component, view, AnyView, AriaProps, Node, Prop, Text, TextProp, View};

use crate::i18n_copy::copy;
use crate::sections::{
    caption_muted_style, responsive_two_col, responsive_two_col_cell, ui_bold_style, ui_text_style,
};

pub(super) const INITIAL_PICKED_COLOR: ColorRgba = ColorRgba::rgb(0x25, 0x63, 0xEB);

pub(super) const COLOR_PRESETS: &[(&str, &str, ColorRgba)] = &[
    ("blue", "Royal Blue (#2563eb)", ColorRgba::rgb(0x25, 0x63, 0xEB)),
    ("emerald", "Emerald (#10b981)", ColorRgba::rgb(0x10, 0xB9, 0x81)),
    ("amber", "Amber (#f59e0b)", ColorRgba::rgb(0xF5, 0x9E, 0x0B)),
    ("rose", "Rose (#e11d48)", ColorRgba::rgb(0xE1, 0x1D, 0x48)),
];

pub(super) fn format_color_hex(c: ColorRgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

#[component]
pub(super) fn ComparisonRow(
    title: TextProp,
    detail: TextProp,
    pseudo: Prop<bool>,
    native_col: AnyView,
    styled_col: AnyView,
) -> impl View {
    let pseudo = pseudo.into_copy();
    let header = view! {
        Node(
            style: TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0),
        ) {
            Text(title, style: ui_bold_style)
            Text(detail, style: caption_muted_style)
        }
    };
    let native_cell = Node::new()
        .style(move || {
            responsive_two_col_cell(use_theme().text_scale)
                .flex_col()
                .gap(6.0)
        })
        .child(Text(move || copy("Native OS Control", pseudo.get())).style(caption_muted_style))
        .child(native_col);
    let styled_cell = Node::new()
        .style(move || {
            responsive_two_col_cell(use_theme().text_scale)
                .flex_col()
                .gap(6.0)
        })
        .child(
            Text(move || copy("Styled Control (nativeview-ui)", pseudo.get()))
                .style(caption_muted_style),
        )
        .child(styled_col);
    let cols = Node::new()
        .style(move || responsive_two_col(use_theme().text_scale))
        .child(native_cell)
        .child(styled_cell);
    Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(8.0)
                .padding(12.0)
                .radius(10.0)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.default)
        })
        .child(header)
        .child(cols)
}

#[component]
pub(super) fn SegmentedControlRow(
    selected: LocalSignal<String>,
    pseudo: Prop<bool>,
) -> impl View {
    let pseudo = pseudo.into_copy();
    let segments: &[(&'static str, &'static str, bool)] = &[
        ("day", "Day", false),
        ("week", "Week", false),
        ("month", "Month", false),
        ("year", "Year (disabled)", true),
    ];
    let native_options: Vec<ListOption> = segments
        .iter()
        .map(|&(val, label, disabled)| ListOption::new(val, label).disabled(disabled))
        .collect();

    let mut styled_group = Node::new()
        .test_id("ks-styled-segmented")
        .aria(
            AriaProps::new()
                .role(AriaRole::RadioGroup)
                .label(move || Some(copy("Reporting range", pseudo.get()))),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_row()
                .align_items(FlexAlign::Stretch)
                .padding(2.0)
                .gap(2.0)
                .radius(8.0)
                .bg(theme.surface.raised)
                .border(1.0, theme.border.default)
        });

    for &(val, label, disabled) in segments {
        let tid = format!("ks-styled-segmented-{val}");
        styled_group = styled_group.child(view! {
            Pressable(
                test_id: tid,
                aria_role: AriaRole::Radio,
                aria_checked: move || {
                    Some(if selected.get() == val {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                },
                disabled: disabled,
                on_press: move |()| selected.set(val.to_owned()),
                nv_style: move || {
                    let theme = use_theme();
                    let active = selected.get() == val;
                    let mut st = TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .flex_basis_px(0.0)
                        .min_width_px(0.0)
                        .height_px(28.0)
                        .overflow_mode(Overflow::Hidden)
                        .padding_xy(6.0, 0.0)
                        .radius(6.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center);
                    if active {
                        st = st.bg(theme.status.accent.solid);
                    }
                    if disabled {
                        st = st.opacity(0.45);
                    }
                    st
                },
            ) {
                Text(
                    move || copy(label, pseudo.get()),
                    style: move || {
                        let theme = use_theme();
                        let active = selected.get() == val;
                        TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(if active { 600 } else { 500 })
                            .white_space(WhiteSpace::NoWrap)
                            .overflow_mode(Overflow::Hidden)
                            .max_width_pct(100.0)
                            .text_align(TextAlign::Center)
                            .color(if active {
                                theme.status.accent.on_solid
                            } else {
                                theme.text.primary
                            })
                    },
                )
            }
        });
    }

    view! {
        ComparisonRow(
            title: move || copy("8. SegmentedControl (NativeSegmentedControl vs. Styled Segments)", pseudo.get()),
            detail: move || format!("selected={} · 4th disabled", selected.get()),
            pseudo: pseudo,
            native_col: AnyView::new(view! {
                NativeSegmentedControl(
                    test_id: "ks-native-segmented",
                    options: native_options,
                    value: move || Some(selected.get()),
                    accessibility_label: move || Some(copy("Reporting range", pseudo.get())),
                    on_change: move |v: String| selected.set(v),
                    nv_style: TypedStyle::new().width_pct(100.0),
                )
            }),
            styled_col: AnyView::new(styled_group),
        )
    }
}

#[component]
pub(super) fn ColorPickerRow(
    color: LocalSignal<ColorRgba>,
    commits: LocalSignal<u32>,
    pseudo: Prop<bool>,
) -> impl View {
    let pseudo = pseudo.into_copy();

    let mut styled_row = Node::new()
        .test_id("ks-styled-color-picker")
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(8.0),
        )
        .child(view! {
            Node(
                test_id: "ks-styled-color-swatch",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_px(28.0)
                        .height_px(28.0)
                        .radius(6.0)
                        .flex_shrink(0.0)
                        .bg(color.get())
                        .border(1.0, theme.border.strong)
                },
            )
        })
        .child(view! {
            Text(
                move || format_color_hex(color.get()),
                test_id: "ks-styled-color-hex",
                style: ui_bold_style,
            )
        });

    for &(slug, label, preset) in COLOR_PRESETS {
        let tid = format!("ks-styled-color-preset-{slug}");
        styled_row = styled_row.child(view! {
            Pressable(
                test_id: tid,
                accessibility_label: move || Some(copy(label, pseudo.get())),
                aria_pressed: move || {
                    Some(if color.get() == preset {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                },
                on_press: move |()| color.set(preset),
                nv_style: move || {
                    let theme = use_theme();
                    let active = color.get() == preset;
                    TypedStyle::new()
                        .width_px(26.0)
                        .height_px(26.0)
                        .radius(13.0)
                        .flex_shrink(0.0)
                        .bg(preset)
                        .border(
                            if active { 2.0 } else { 1.0 },
                            if active {
                                theme.text.primary
                            } else {
                                theme.border.default
                            },
                        )
                },
            ) {
                Node()
            }
        });
    }

    view! {
        ComparisonRow(
            title: move || copy("9. ColorPicker (NativeColorPicker vs. Styled Swatches)", pseudo.get()),
            detail: move || format!("{} · commits={}", format_color_hex(color.get()), commits.get()),
            pseudo: pseudo,
            native_col: AnyView::new(view! {
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(10.0),
                ) {
                    NativeColorPicker(
                        test_id: "ks-native-color-picker",
                        value: color,
                        accessibility_label: move || Some(copy("Accent color", pseudo.get())),
                        on_change: move |c: ColorRgba| color.set(c),
                        on_commit: move |c: ColorRgba| {
                            color.set(c);
                            commits.set(commits.peek().saturating_add(1));
                        },
                        nv_style: TypedStyle::new().flex_shrink(0.0),
                    )
                    Text(
                        move || format_color_hex(color.get()),
                        test_id: "ks-native-color-hex",
                        style: ui_text_style,
                    )
                }
            }),
            styled_col: AnyView::new(styled_row),
        )
    }
}
