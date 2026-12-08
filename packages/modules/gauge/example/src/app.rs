//! Interactive `view!` showcase UI driving `nv.gauge` (`Gauge` table) with side-by-side
//! `GaugeStyle::Circular` / `CircularCapacity` and `GaugeStyle::Linear` / `LinearCapacity`
//! gauges, discrete fill steps (`0%..=100%`), custom range bounds (`0..100` / `-20..120`),
//! explicit tint presets, and `tint: None` inherited `Typography::color`.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_gauge::{Gauge, GaugeValue};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, View, component, table_effect, view};

use crate::state::{GaugeParams, GaugeRange, GaugeStep, GaugeTint, INHERITED_TEXT_COLOR};

/// Logical width and height of the circular gauge viewport.
pub const CIRCULAR_SIZE: f32 = 140.0;
/// Logical width of the linear gauge viewport.
pub const LINEAR_WIDTH: f32 = 280.0;
/// Logical height of the linear gauge viewport.
pub const LINEAR_HEIGHT: f32 = 24.0;

/// Root interactive `view!` component for the standalone gauge showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let step = LocalSignal::new(GaugeStep::P50);
    let range = LocalSignal::new(GaugeRange::Percent);
    let tint = LocalSignal::new(GaugeTint::Ocean);
    let capacity_style = LocalSignal::new(false);

    let circular_modifier = table_effect(
        move || {
            let params = GaugeParams {
                step: step.get(),
                range: range.get(),
                tint: tint.get(),
                capacity_style: capacity_style.get(),
            };
            params.build_value(params.circular_style())
        },
        |tx, node, val: &GaugeValue| {
            tx.edit::<Gauge>(node)
                .value(val.value)
                .min(val.min)
                .max(val.max)
                .style(val.style)
                .label(&val.label)
                .value_text(&val.value_text)
                .tint(val.tint);
        },
    );

    let linear_modifier = table_effect(
        move || {
            let params = GaugeParams {
                step: step.get(),
                range: range.get(),
                tint: tint.get(),
                capacity_style: capacity_style.get(),
            };
            params.build_value(params.linear_style())
        },
        |tx, node, val: &GaugeValue| {
            tx.edit::<Gauge>(node)
                .value(val.value)
                .min(val.min)
                .max(val.max)
                .style(val.style)
                .label(&val.label)
                .value_text(&val.value_text)
                .tint(val.tint);
        },
    );

    let step_buttons: Vec<AnyView> = GaugeStep::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if step.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| step.set(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let tint_buttons: Vec<AnyView> = GaugeTint::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if tint.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| tint.set(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(16.0)
                        .gap(14.0)
                        .bg(theme.surface.base)
                },
            ) {
                // Header & live gauge metadata badges
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::col().gap(2.0)) {
                        Text(
                            "NativeView Gauge Showcase",
                            test_id: "showcase-title",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(18.0)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Text(
                            "Circular and linear nv.gauge across Skia and Web <meter> / SVG ring",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(theme.text.tertiary)
                            },
                        )
                    }
                    Node(
                        style: TypedStyle::row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-value",
                            variant: BadgeVariant::Accent,
                            label: move || format!("Value: {}", range.get().format_value(step.get())),
                        )
                        Badge(
                            test_id: "badge-range",
                            variant: BadgeVariant::Neutral,
                            label: move || format!("Range: {}", range.get().label()),
                        )
                        Badge(
                            test_id: "badge-tint",
                            variant: BadgeVariant::Success,
                            label: move || format!("Tint: {}", tint.get().label()),
                        )
                    }
                }

                // Side-by-side Circular and Linear gauge display panels.
                // Frame sets `INHERITED_TEXT_COLOR` so `tint: None` visibly inherits ancestor color.
                Node(
                    test_id: "showcase-gauges-panel",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::row()
                            .width_pct(100.0)
                            .align(FlexAlign::Center)
                            .justify(FlexJustify::SpaceEvenly)
                            .flex_wrap(FlexWrap::Wrap)
                            .padding(16.0)
                            .gap(24.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(ColorRgba::rgb(15, 23, 42))
                            .color(INHERITED_TEXT_COLOR)
                    },
                ) {
                    Node(
                        style: TypedStyle::col()
                            .align(FlexAlign::Center)
                            .gap(8.0)
                            .color(INHERITED_TEXT_COLOR),
                    ) {
                        Node(
                            test_id: "showcase-gauge-circular",
                            with: circular_modifier,
                            style: TypedStyle::new()
                                .width_px(CIRCULAR_SIZE)
                                .height_px(CIRCULAR_SIZE),
                        )
                        Text(
                            move || {
                                if capacity_style.get() {
                                    "CircularCapacity"
                                } else {
                                    "Circular"
                                }
                            },
                            test_id: "label-circular",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(theme.text.secondary)
                            },
                        )
                    }

                    Node(
                        style: TypedStyle::col()
                            .align(FlexAlign::Center)
                            .gap(10.0)
                            .color(INHERITED_TEXT_COLOR),
                    ) {
                        Text(
                            move || {
                                format!(
                                    "{} — {}",
                                    range.get().metric_label(),
                                    range.get().format_value(step.get())
                                )
                            },
                            test_id: "linear-caption",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(13.0)
                                    .font_weight(600)
                                    .color(theme.text.primary)
                            },
                        )
                        Node(
                            test_id: "showcase-gauge-linear",
                            with: linear_modifier,
                            style: TypedStyle::new()
                                .width_px(LINEAR_WIDTH)
                                .height_px(LINEAR_HEIGHT),
                        )
                        Text(
                            move || {
                                if capacity_style.get() {
                                    "LinearCapacity"
                                } else {
                                    "Linear"
                                }
                            },
                            test_id: "label-linear",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(theme.text.secondary)
                            },
                        )
                    }
                }

                // Row 1: Value step buttons (0%, 25%, 50%, 75%, 100%)
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0),
                ) {
                    {step_buttons}
                }

                // Row 2: Tint presets (left) + Range & Capacity toggles (right)
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        {tint_buttons}
                    }
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Button(
                            test_id: "toggle-range-btn",
                            size: ButtonSize::Sm,
                            variant: move || {
                                if range.get() == GaugeRange::Thermal {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            on_press: move |()| range.set(range.peek().toggled()),
                        ) {
                            Text(move || format!("Range: {}", range.get().label()))
                        }
                        Button(
                            test_id: "toggle-capacity-btn",
                            size: ButtonSize::Sm,
                            variant: move || {
                                if capacity_style.get() {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            on_press: move |()| capacity_style.set(!capacity_style.peek()),
                        ) {
                            Text(move || {
                                if capacity_style.get() {
                                    "Style: Capacity"
                                } else {
                                    "Style: Standard"
                                }
                            })
                        }
                    }
                }
            }
        }
    }
}
