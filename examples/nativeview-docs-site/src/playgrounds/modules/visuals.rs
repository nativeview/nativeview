//! Interactive playgrounds for `charts`, `svg`, and `canvas`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_charts::{AxisFormat, ChartColorSlot, ChartSeries, ChartSpec};
use nativeview_reactive::LocalSignal;
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_svg::{Svg, SvgPicture};
use nativeview_docs::{DemoPanel, DemoStat, demo_choice, demo_toggle};
use nativeview_ui::{ChartView, use_theme};
use nativeview_view::modifier::table_effect;
use nativeview_view::{Node, View, component};

use crate::playgrounds::canvas_draw1::{CANVAS_DRAW1_SOURCE, CanvasDraw1Demo};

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

    let chart = ChartView::new(move || build_module_chart_spec(mode.get(), show_grid.get()))
        .test_id("pg-mod-charts-view")
        .title("Quarterly Throughput")
        .aria_label("Interactive chart kind switcher")
        .nv_style(TypedStyle::new().width_pct(100.0).height_px(210.0));

    DemoPanel::new("pg-mod-charts-root")
        .control(demo_choice(
            "pg-mod-charts-kind",
            "Chart kind",
            &[
                (ChartMode::Bar, "bar", "Bar"),
                (ChartMode::Line, "line", "Line"),
                (ChartMode::Area, "area", "Area"),
                (ChartMode::StackedBar, "stacked", "Stacked"),
            ],
            move || mode.get(),
            move |m| mode.set(m),
        ))
        .control(demo_toggle("pg-mod-charts-grid", "Grid", show_grid))
        .demo(chart)
        .fill()
        .stat(DemoStat::new("pg-mod-charts-mode", "Kind", move || mode.get().label().to_owned()))
        .build()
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
    let size_px = LocalSignal::new(48_u16);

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
            let sz = f32::from(size_px.get());
            TypedStyle::new().width_px(sz).height_px(sz).flex_shrink(0.0)
        });
    let preview_box = Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_px(112.0)
                .height_px(112.0)
                .radius(12.0)
                .bg(theme.surface.sunken)
                .border(1.0, theme.border.default)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
        })
        .child(svg_node);

    DemoPanel::new("pg-mod-svg-root")
        .control(demo_choice(
            "pg-mod-svg-icon",
            "Icon",
            &[
                (SvgIconChoice::Layers, "layers", "Layers"),
                (SvgIconChoice::Spark, "spark", "Bolt"),
                (SvgIconChoice::Check, "check", "Check"),
            ],
            move || icon.get(),
            move |v| icon.set(v),
        ))
        .control(demo_choice(
            "pg-mod-svg-tint",
            "Tint",
            &[(SvgTint::Blue, "blue", "Blue"), (SvgTint::Emerald, "emerald", "Emerald"), (SvgTint::Amber, "amber", "Amber")],
            move || tint.get(),
            move |v| tint.set(v),
        ))
        .control(demo_choice(
            "pg-mod-svg-size",
            "Size",
            &[(24, "24", "24"), (48, "48", "48"), (72, "72", "72")],
            move || size_px.get(),
            move |v| size_px.set(v),
        ))
        .demo(preview_box)
        .stat(DemoStat::new("pg-mod-svg-readout", "Rendered", move || {
            format!("{} · {} · {}px", icon.get().label(), tint.get().hex(), size_px.get())
        }))
        .build()
}

// ---------------------------------------------------------------------------
// 16. module-canvas
// ---------------------------------------------------------------------------

pub const MODULE_CANVAS_SOURCE: &str = CANVAS_DRAW1_SOURCE;

#[component]
pub fn ModuleCanvasDemo() -> impl View {
    CanvasDraw1Demo::new()
}
