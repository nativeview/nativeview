//! Interactive playgrounds for `charts`, `svg`, `canvas`, and `motion`.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_charts::{AxisFormat, ChartColorSlot, ChartSeries, ChartSpec};
use nativeview_motion::{NodeMotionExt, SpringSpec, TransitionProperty, TransitionSpec};
use nativeview_reactive::LocalSignal;
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_svg::{Svg, SvgPicture};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ChartView, use_theme, with_alpha,
};
use nativeview_view::modifier::table_effect;
use nativeview_view::{AnyView, Node, Text, View, component, view};

use crate::playgrounds::canvas_draw1::{CANVAS_DRAW1_SOURCE, CanvasDraw1Demo};

use super::{card_style, demo_root, header_row_style, row_wrap_style};

// ---------------------------------------------------------------------------
// 14. module-charts
// ---------------------------------------------------------------------------

pub const MODULE_CHARTS_SOURCE: &str = r#"use nativeview_charts::{AxisFormat, ChartColorSlot, ChartSeries, ChartSpec};
use nativeview_reactive::LocalSignal;
use nativeview_ui::ChartView;
use nativeview_view::{component, view, View};

#[component]
pub fn ChartsDemo() -> impl View {
    let spec = ChartSpec::bar()
        .show_grid(true)
        .show_axes(true)
        .show_legend(true)
        .y_format(AxisFormat::Number)
        .x_labels(["Q1", "Q2", "Q3", "Q4"])
        .series(ChartSeries::from_ys("Web", ChartColorSlot::Series0, [42.0, 58.0, 71.0, 84.0]))
        .series(ChartSeries::from_ys("Native", ChartColorSlot::Series1, [36.0, 52.0, 68.0, 91.0]));

    view! {
        ChartView(spec: spec, title: "Quarterly Throughput", aria_label: "Quarterly throughput chart")
    }
}"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChartMode {
    Bar,
    Line,
    Area,
    StackedBar,
}

impl ChartMode {
    const fn label(self) -> &'static str {
        match self {
            Self::Bar => "Bar",
            Self::Line => "Line",
            Self::Area => "Area",
            Self::StackedBar => "Stacked Bar",
        }
    }
}

fn build_module_chart_spec(mode: ChartMode, show_grid: bool) -> ChartSpec {
    let base = match mode {
        ChartMode::Bar => ChartSpec::bar(),
        ChartMode::Line => ChartSpec::line(),
        ChartMode::Area => ChartSpec::area(),
        ChartMode::StackedBar => ChartSpec::stacked_bar(),
    };
    base.show_grid(show_grid)
        .show_axes(true)
        .show_legend(true)
        .y_format(AxisFormat::Number)
        .x_labels(["Q1", "Q2", "Q3", "Q4"])
        .series(ChartSeries::from_ys(
            "Web",
            ChartColorSlot::Series0,
            [42.0, 58.0, 71.0, 84.0],
        ))
        .series(ChartSeries::from_ys(
            "Native",
            ChartColorSlot::Series1,
            [36.0, 52.0, 68.0, 91.0],
        ))
}

#[component]
pub fn ModuleChartsDemo() -> impl View {
    let mode = LocalSignal::new(ChartMode::Bar);
    let show_grid = LocalSignal::new(true);

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-charts-mode",
                label: move || format!("Kind: {}", mode.get().label()),
                variant: BadgeVariant::Accent,
            )
            Node(style: TypedStyle::row().gap(6.0)) {
                Button(
                    test_id: "pg-mod-charts-bar",
                    variant: move || if mode.get() == ChartMode::Bar { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| mode.set(ChartMode::Bar),
                ) { Text("Bar") }
                Button(
                    test_id: "pg-mod-charts-line",
                    variant: move || if mode.get() == ChartMode::Line { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| mode.set(ChartMode::Line),
                ) { Text("Line") }
                Button(
                    test_id: "pg-mod-charts-area",
                    variant: move || if mode.get() == ChartMode::Area { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| mode.set(ChartMode::Area),
                ) { Text("Area") }
                Button(
                    test_id: "pg-mod-charts-stacked",
                    variant: move || if mode.get() == ChartMode::StackedBar { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| mode.set(ChartMode::StackedBar),
                ) { Text("Stacked") }
                Button(
                    test_id: "pg-mod-charts-grid",
                    variant: move || if show_grid.get() { ButtonVariant::Outline } else { ButtonVariant::Ghost },
                    size: ButtonSize::Sm,
                    on_press: move |()| show_grid.set(!show_grid.peek()),
                ) { Text(move || if show_grid.get() { "Grid: On" } else { "Grid: Off" }) }
            }
        }
    });

    let chart = AnyView::new(
        ChartView::new(move || build_module_chart_spec(mode.get(), show_grid.get()))
            .test_id("pg-mod-charts-view")
            .title("Quarterly Throughput")
            .aria_label("Interactive chart kind switcher")
            .nv_style(TypedStyle::new().width_pct(100.0).height_px(210.0)),
    );

    demo_root("pg-mod-charts-root", vec![header, chart])
}

// ---------------------------------------------------------------------------
// 15. module-svg
// ---------------------------------------------------------------------------

pub const MODULE_SVG_SOURCE: &str = r#"use nativeview_store::Rgba;
use nativeview_svg::{Svg, SvgPicture};
use nativeview_view::{modifier::table_effect, Node};

let icon = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, &["M5 13l4 4L19 7"]);
Node::new().with(table_effect(
    || (),
    move |tx, node, ()| {
        tx.edit::<Svg>(node)
            .picture(Some(&icon))
            .tint(Some(Rgba::rgb(37, 99, 235)));
    },
))"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SvgIconChoice {
    Check,
    Spark,
    Layers,
}

impl SvgIconChoice {
    const fn label(self) -> &'static str {
        match self {
            Self::Check => "Check",
            Self::Spark => "Bolt",
            Self::Layers => "Layers",
        }
    }

    fn picture(self) -> SvgPicture {
        match self {
            Self::Check => SvgPicture::from_stroked_paths(
                24.0,
                24.0,
                2.0,
                &["M20 6L9 17l-5-5"],
            ),
            Self::Spark => SvgPicture::from_stroked_paths(
                24.0,
                24.0,
                2.0,
                &["M13 2L3 14h9l-1 8 10-12h-9l1-8z"],
            ),
            Self::Layers => SvgPicture::from_stroked_paths(
                24.0,
                24.0,
                2.0,
                &[
                    "M12 2L2 7l10 5 10-5-10-5z",
                    "M2 17l10 5 10-5",
                    "M2 12l10 5 10-5",
                ],
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SvgTint {
    Blue,
    Emerald,
    Amber,
}

impl SvgTint {
    const fn rgba(self) -> Rgba {
        match self {
            Self::Blue => Rgba::rgb(0x25, 0x63, 0xEB),
            Self::Emerald => Rgba::rgb(0x10, 0xB9, 0x81),
            Self::Amber => Rgba::rgb(0xF5, 0x9E, 0x0B),
        }
    }

    const fn hex(self) -> &'static str {
        match self {
            Self::Blue => "#2563eb",
            Self::Emerald => "#10b981",
            Self::Amber => "#f59e0b",
        }
    }
}

#[component]
pub fn ModuleSvgDemo() -> impl View {
    let icon = LocalSignal::new(SvgIconChoice::Layers);
    let tint = LocalSignal::new(SvgTint::Blue);
    let size_px = LocalSignal::new(48.0_f32);

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-svg-readout",
                label: move || format!("{} · {} · {:.0}px", icon.get().label(), tint.get().hex(), size_px.get()),
                variant: BadgeVariant::Accent,
            )
            Node(style: TypedStyle::row().gap(6.0)) {
                Button(
                    test_id: "pg-mod-svg-size-24",
                    variant: move || if (size_px.get() - 24.0).abs() < 0.1 { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| size_px.set(24.0),
                ) { Text("24px") }
                Button(
                    test_id: "pg-mod-svg-size-48",
                    variant: move || if (size_px.get() - 48.0).abs() < 0.1 { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| size_px.set(48.0),
                ) { Text("48px") }
                Button(
                    test_id: "pg-mod-svg-size-72",
                    variant: move || if (size_px.get() - 72.0).abs() < 0.1 { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| size_px.set(72.0),
                ) { Text("72px") }
            }
        }
    });

    let svg_node = Node::new()
        .test_id("pg-mod-svg-node")
        .with(table_effect(
            move || (icon.get(), tint.get()),
            |tx, node, &(choice, color)| {
                let pic = choice.picture();
                tx.edit::<Svg>(node)
                    .picture(Some(&pic))
                    .tint(Some(color.rgba()));
            },
        ))
        .style(move || {
            let sz = size_px.get();
            TypedStyle::new().width_px(sz).height_px(sz).flex_shrink(0.0)
        });

    let preview_box = Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_px(96.0)
                .height_px(96.0)
                .radius(10.0)
                .bg(theme.surface.sunken)
                .border(1.0, theme.border.default)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
        })
        .child(svg_node);

    let controls = view! {
        Node(style: TypedStyle::col().gap(8.0)) {
            Node(style: row_wrap_style()) {
                Button(
                    test_id: "pg-mod-svg-icon-layers",
                    variant: move || if icon.get() == SvgIconChoice::Layers { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| icon.set(SvgIconChoice::Layers),
                ) { Text("Layers") }
                Button(
                    test_id: "pg-mod-svg-icon-spark",
                    variant: move || if icon.get() == SvgIconChoice::Spark { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| icon.set(SvgIconChoice::Spark),
                ) { Text("Bolt") }
                Button(
                    test_id: "pg-mod-svg-icon-check",
                    variant: move || if icon.get() == SvgIconChoice::Check { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| icon.set(SvgIconChoice::Check),
                ) { Text("Check") }
            }
            Node(style: row_wrap_style()) {
                Button(
                    test_id: "pg-mod-svg-tint-blue",
                    variant: move || if tint.get() == SvgTint::Blue { ButtonVariant::Primary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    on_press: move |()| tint.set(SvgTint::Blue),
                ) { Text("Blue") }
                Button(
                    test_id: "pg-mod-svg-tint-emerald",
                    variant: move || if tint.get() == SvgTint::Emerald { ButtonVariant::Primary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    on_press: move |()| tint.set(SvgTint::Emerald),
                ) { Text("Emerald") }
                Button(
                    test_id: "pg-mod-svg-tint-amber",
                    variant: move || if tint.get() == SvgTint::Amber { ButtonVariant::Primary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    on_press: move |()| tint.set(SvgTint::Amber),
                ) { Text("Amber") }
            }
        }
    };

    let body = AnyView::new(
        Node::new()
            .style(card_style)
            .child(Node::new().style(row_wrap_style()).child(preview_box).child(controls)),
    );

    demo_root("pg-mod-svg-root", vec![header, body])
}

// ---------------------------------------------------------------------------
// 16. module-canvas
// ---------------------------------------------------------------------------

pub const MODULE_CANVAS_SOURCE: &str = CANVAS_DRAW1_SOURCE;

#[component]
pub fn ModuleCanvasDemo() -> impl View {
    CanvasDraw1Demo::new()
}

// ---------------------------------------------------------------------------
// 17. module-motion
// ---------------------------------------------------------------------------

pub const MODULE_MOTION_SOURCE: &str = r#"use nativeview_motion::{NodeMotionExt, SpringSpec, TransitionProperty, TransitionSpec};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::{component, Node, View};

#[component]
pub fn MotionDemo() -> impl View {
    let expanded = LocalSignal::new(false);

    Node::new()
        .transition(TransitionSpec::spring(TransitionProperty::All, SpringSpec::snappy()))
        .style(move || {
            TypedStyle::new()
                .width_px(if expanded.get() { 220.0 } else { 110.0 })
                .height_px(48.0)
                .radius(10.0)
        })
}"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpringPreset {
    Snappy,
    Gentle,
    Bouncy,
    Stiff,
}

impl SpringPreset {
    const fn label(self) -> &'static str {
        match self {
            Self::Snappy => "Snappy",
            Self::Gentle => "Gentle",
            Self::Bouncy => "Bouncy",
            Self::Stiff => "Stiff",
        }
    }

    const fn spec(self) -> SpringSpec {
        match self {
            Self::Snappy => SpringSpec::snappy(),
            Self::Gentle => SpringSpec::gentle(),
            Self::Bouncy => SpringSpec::bouncy(),
            Self::Stiff => SpringSpec::stiff(),
        }
    }
}

#[component]
pub fn ModuleMotionDemo() -> impl View {
    let active = LocalSignal::new(false);
    let preset = LocalSignal::new(SpringPreset::Snappy);

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Node(style: TypedStyle::row().gap(6.0)) {
                Badge(
                    test_id: "pg-mod-motion-state",
                    label: move || format!(
                        "State: {} · {}",
                        if active.get() { "Expanded" } else { "Compact" },
                        preset.get().label(),
                    ),
                    variant: BadgeVariant::Accent,
                )
            }
            Node(style: TypedStyle::row().gap(6.0)) {
                Button(
                    test_id: "pg-mod-motion-toggle",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| active.set(!active.peek()),
                ) {
                    Text(move || if active.get() { "Collapse" } else { "Expand" })
                }
                Button(
                    test_id: "pg-mod-motion-snappy",
                    variant: move || if preset.get() == SpringPreset::Snappy { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| preset.set(SpringPreset::Snappy),
                ) { Text("Snappy") }
                Button(
                    test_id: "pg-mod-motion-gentle",
                    variant: move || if preset.get() == SpringPreset::Gentle { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| preset.set(SpringPreset::Gentle),
                ) { Text("Gentle") }
                Button(
                    test_id: "pg-mod-motion-bouncy",
                    variant: move || if preset.get() == SpringPreset::Bouncy { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| preset.set(SpringPreset::Bouncy),
                ) { Text("Bouncy") }
                Button(
                    test_id: "pg-mod-motion-stiff",
                    variant: move || if preset.get() == SpringPreset::Stiff { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| preset.set(SpringPreset::Stiff),
                ) { Text("Stiff") }
            }
        }
    });

    let animated_box = Node::new()
        .test_id("pg-mod-motion-box")
        .transition(move || {
            nativeview_motion::Transitions::new([TransitionSpec::spring(
                TransitionProperty::All,
                preset.get().spec(),
            )])
        })
        .style(move || {
            let theme = use_theme();
            let expanded = active.get();
            let accent = if expanded {
                ColorRgba::rgb(0x10, 0xB9, 0x81)
            } else {
                theme.status.accent.solid
            };
            TypedStyle::new()
                .width_px(if expanded { 260.0 } else { 130.0 })
                .height_px(56.0)
                .radius(if expanded { 16.0 } else { 8.0 })
                .bg(with_alpha(accent, 44))
                .border(1.5, accent)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
        })
        .child(
            Text(move || {
                if active.get() {
                    "Expanded (260px)"
                } else {
                    "Compact (130px)"
                }
            })
            .style(move || {
                TypedStyle::new()
                    .font_size(13.0)
                    .font_weight(600)
                    .color(use_theme().text.primary)
            }),
        );

    let track = AnyView::new(
        Node::new()
            .style(card_style)
            .child(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(84.0)
                            .padding(12.0)
                            .radius(8.0)
                            .bg(theme.surface.sunken)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                    })
                    .child(animated_box),
            ),
    );

    demo_root("pg-mod-motion-root", vec![header, track])
}
