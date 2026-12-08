//! Interactive `view!` showcase UI driving `nv.chart` (`Chart` table + `ChartSpec` / `ChartPalette`
//! flat resources) across all 7 `ChartKind` visualizations, `Linear`/`Log10` Y-axis scaling,
//! 3 palettes, and live deterministic dataset updates.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_charts::{AxisScale, Chart, ChartKind};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, View, component, table_effect, view};

use crate::scenes::{CHART_HEIGHT, CHART_WIDTH, SpecMetrics, build_showcase_spec};
use crate::state::{
    ALL_CHART_KINDS, ChartParams, PalettePreset, kind_label, kind_test_id, kind_title,
};

/// Root interactive `view!` component for the standalone charts showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let kind = LocalSignal::new(ChartKind::Line);
    let y_scale = LocalSignal::new(AxisScale::Linear);
    let palette = LocalSignal::new(PalettePreset::Dark);
    let revision = LocalSignal::new(0u32);

    // Key `ChartSpec` strictly on `(kind, y_scale, revision)` so palette switches update ONLY
    // `Chart::palette` without rebuilding `ChartSpec` or rewriting `<svg>` DOM on Web.
    let spec_memo = Memo::new(move || {
        let params = ChartParams {
            kind: kind.get(),
            y_scale: y_scale.get(),
            revision: revision.get(),
        };
        build_showcase_spec(&params)
    });

    let spec_modifier = table_effect(
        move || (kind.get(), spec_memo.get()),
        |tx, node, (active_kind, spec)| {
            let title = kind_title(*active_kind);
            tx.edit::<Chart>(node)
                .spec(Some(spec))
                .title(title)
                .aria_label(title);
        },
    );

    let palette_modifier = table_effect(
        move || palette.get().palette(),
        |tx, node, resolved_palette| {
            tx.edit::<Chart>(node).palette(Some(resolved_palette));
        },
    );

    let kind_buttons: Vec<AnyView> = ALL_CHART_KINDS
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: kind_test_id(item),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if kind.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| kind.set(item),
                ) {
                    Text(kind_label(item))
                }
            })
        })
        .collect();

    let palette_buttons: Vec<AnyView> = PalettePreset::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if palette.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| palette.set(item),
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
                        .gap(12.0)
                        .bg(theme.surface.base)
                },
            ) {
                // Header & live ChartSpec metadata badges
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
                            "NativeView Charts Showcase",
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
                            "Single-source ChartSpec + nv.chart across Skia and Web SVG",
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
                            test_id: "badge-kind",
                            variant: BadgeVariant::Accent,
                            label: move || format!("Kind: {}", kind_label(kind.get())),
                        )
                        Badge(
                            test_id: "badge-scale",
                            variant: BadgeVariant::Neutral,
                            label: move || {
                                if !kind.get().is_cartesian() {
                                    "Scale: N/A".to_owned()
                                } else {
                                    match y_scale.get() {
                                        AxisScale::Linear => "Scale: Linear".to_owned(),
                                        AxisScale::Log10 => "Scale: Log10".to_owned(),
                                    }
                                }
                            },
                        )
                        Badge(
                            test_id: "badge-points",
                            variant: BadgeVariant::Success,
                            label: move || {
                                let m = spec_memo.with(SpecMetrics::of);
                                format!("Points: {}", m.point_count)
                            },
                        )
                        Badge(
                            test_id: "badge-palette",
                            variant: BadgeVariant::Neutral,
                            label: move || format!("Palette: {}", palette.get().label()),
                        )
                    }
                }

                // Framed chart viewport (`showcase-chart` kept borderless & unrounded so
                // cropped interior pixel verification maps 1:1 to chart renderer output).
                Node(
                    test_id: "showcase-chart-frame",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_px(CHART_WIDTH + 10.0)
                            .height_px(CHART_HEIGHT + 10.0)
                            .padding(4.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    Node(
                        test_id: "showcase-chart",
                        with: (spec_modifier, palette_modifier),
                        style: TypedStyle::new()
                            .width_px(CHART_WIDTH)
                            .height_px(CHART_HEIGHT),
                    )
                }

                // Row 1: Chart kind switcher (all 7 real ChartKind variants)
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0),
                ) {
                    {kind_buttons}
                }

                // Row 2: Palette switcher (left) + Y-axis scale & live data update controls (right)
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        {palette_buttons}
                    }
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Button(
                            test_id: "toggle-scale-btn",
                            size: ButtonSize::Sm,
                            disabled: move || !kind.get().is_cartesian(),
                            variant: move || {
                                if kind.get().is_cartesian() && y_scale.get() == AxisScale::Log10 {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            on_press: move |()| {
                                if !kind.peek().is_cartesian() {
                                    return;
                                }
                                let next = match y_scale.peek() {
                                    AxisScale::Linear => AxisScale::Log10,
                                    AxisScale::Log10 => AxisScale::Linear,
                                };
                                y_scale.set(next);
                            },
                        ) {
                            Text(move || {
                                if !kind.get().is_cartesian() {
                                    "Y-Axis: N/A"
                                } else {
                                    match y_scale.get() {
                                        AxisScale::Linear => "Y-Axis: Linear",
                                        AxisScale::Log10 => "Y-Axis: Log10",
                                    }
                                }
                            })
                        }
                        Button(
                            test_id: "perturb-data-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| revision.set(revision.peek().wrapping_add(1)),
                        ) {
                            Text(move || format!("Update Data (#{})", revision.get()))
                        }
                    }
                }
            }
        }
    }
}
