//! Themed cross-platform media, data & live-time display primitives: [`Image`], [`Gauge`],
//! [`Progress`], [`DateText`], and [`ChartView`].
//!
//! Each component writes its standalone capability table (`nve.image`, `nve.gauge`, `nve.progress`,
//! `nve.date_text`, `nve.chart`) via value-keyed [`table_attr`] and composes caller [`TableAttr`]s
//! via [`TableAttr::chain_opt`] with zero extra wrapper nodes.

use dioxus_core_macro::Props;
use nve_abi::ColorRgba;
pub use nve_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartHeatmapCell, ChartKind, ChartPalette, ChartPoint,
    ChartReferenceLine, ChartSeries, ChartSpec, ChartTreemapGroup, ChartTreemapItem,
    TreemapWeighting,
};
use nve_charts::ChartRow;
use nve_date_text::DateTextRow;
pub use nve_date_text::DateTextMode;
use nve_dioxus::prelude::*;
use nve_gauge::GaugeRow;
pub use nve_gauge::GaugeStyle;
use nve_image::ImageRow;
pub use nve_image::{ImageFit, ImageSampling, ImageSrc};
use nve_progress::ProgressRow;
use nve_store::Rgba;

use crate::surface::{SurfaceStyleExt, TypedTextStyle};
use crate::theme::use_theme;

/// Cross-platform raster image (`nve.image`) backed by `nve-image`.
#[component]
pub fn Image(
    #[props(into)] src: String,
    #[props(default)] alt: Option<String>,
    #[props(default = ImageFit::Cover)] fit: ImageFit,
    #[props(default = ImageSampling::Auto)] sampling: ImageSampling,
    #[props(default)] tint: Option<ColorRgba>,
    #[props(default)] intrinsic_width: Option<u16>,
    #[props(default)] intrinsic_height: Option<u16>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
) -> Element {
    let label = accessibility_label.or_else(|| alt.clone().filter(|s| !s.is_empty()));
    let row = ImageRow {
        src: (!src.is_empty()).then_some(ImageSrc::Url(src)),
        alt: alt.unwrap_or_default(),
        fit,
        sampling,
        tint: tint.map(Rgba::from),
        intrinsic_width,
        intrinsic_height,
    };
    let image_table = table_attr::<nve_image::Image, _>(row, ImageRow::write);
    let combined_table = TableAttr::chain_opt(Some(image_table), nve_table);

    rsx! {
        view {
            test_id: test_id,
            accessibility_role: "img",
            accessibility_label: label,
            nve_table: combined_table,
            nve_style: nve_style.unwrap_or_default(),
        }
    }
}

/// Bounded gauge displaying `value` within `[min, max]` as a circular ring or linear bar
/// (`nve.gauge`).
#[component]
pub fn Gauge(
    value: f32,
    #[props(default)] min: f32,
    #[props(default = 1.0)] max: f32,
    #[props(default)] style: GaugeStyle,
    #[props(default)] label: Option<String>,
    #[props(default)] value_text: Option<String>,
    #[props(default)] tint: Option<ColorRgba>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
) -> Element {
    let theme = use_theme();
    let base_style = if style.is_circular() {
        let dim = theme.scaled_control_px(44.0);
        TypedStyle::new()
            .min_width_px(dim)
            .min_height_px(dim)
            .flex_shrink(0.0)
            .color(theme.text.primary)
    } else {
        TypedStyle::new()
            .width_pct(100.0)
            .min_width_px(0.0)
            .min_height_px(theme.scaled_control_px(12.0))
            .color(theme.text.primary)
    }
    .merge_opt(nve_style.as_ref());

    let row = GaugeRow {
        value,
        min,
        max,
        style,
        label: label.clone().unwrap_or_default(),
        value_text: value_text.unwrap_or_default(),
        tint: tint.map(Rgba::from),
    };
    let gauge_table = table_attr::<nve_gauge::Gauge, _>(row, GaugeRow::write);
    let combined_table = TableAttr::chain_opt(Some(gauge_table), nve_table);

    rsx! {
        view {
            test_id: test_id,
            accessibility_role: "meter",
            accessibility_label: label,
            nve_table: combined_table,
            nve_style: base_style,
        }
    }
}

/// Determinate, indeterminate, or timer-interval progress indicator (`nve.progress`).
#[component]
pub fn Progress(
    #[props(default)] value: f32,
    #[props(default = 1.0)] total: f32,
    #[props(default)] indeterminate: bool,
    #[props(default)] counts_down: bool,
    #[props(default)] timer_start_s: i64,
    #[props(default)] timer_end_s: i64,
    #[props(default)] tint: Option<ColorRgba>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
) -> Element {
    let theme = use_theme();
    let bar_style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .min_height_px(theme.scaled_control_px(8.0))
        .radius(theme.radius.full)
        .merge_opt(nve_style.as_ref());

    let row = ProgressRow {
        value,
        total,
        indeterminate,
        counts_down,
        timer_start_s,
        timer_end_s,
        tint: tint.map(Rgba::from),
    };
    let progress_table = table_attr::<nve_progress::Progress, _>(row, ProgressRow::write);
    let combined_table = TableAttr::chain_opt(Some(progress_table), nve_table);

    rsx! {
        view {
            test_id: test_id,
            accessibility_role: "progressbar",
            accessibility_label: accessibility_label,
            nve_table: combined_table,
            nve_style: bar_style,
        }
    }
}

/// Live OS-native timer, bounded countdown, relative duration, or wall-clock date/time text
/// (`nve.date_text`).
#[component]
pub fn DateText(
    #[props(default)] start_epoch_s: i64,
    #[props(default)] target_epoch_s: i64,
    #[props(default)] mode: DateTextMode,
    #[props(default)] fallback: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
) -> Element {
    let theme = use_theme();
    let txt_style = TypedStyle::new()
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.body.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.body.size,
            font_weight: 400,
            text_align: TextAlign::Left,
            opacity: 1.0,
        })
        .merge_opt(nve_style.as_ref());

    let row = DateTextRow {
        start_epoch_s,
        target_epoch_s,
        mode,
        fallback: fallback.unwrap_or_default(),
    };
    let date_table = table_attr::<nve_date_text::DateText, _>(row, DateTextRow::write);
    let combined_table = TableAttr::chain_opt(Some(date_table), nve_table);

    rsx! {
        text {
            test_id: test_id,
            nve_table: combined_table,
            nve_style: txt_style,
        }
    }
}

/// Cross-platform data visualization (`nve.chart`) backed by `nve-charts` across Web & Skia.
#[component]
pub fn ChartView(
    spec: ChartSpec,
    #[props(default)] title: Option<String>,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] palette: Option<ChartPalette>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
) -> Element {
    let theme = use_theme();
    let resolved_palette = palette.unwrap_or(theme.charts);
    let default_h = match spec.kind {
        ChartKind::Sparkline => 28.0,
        ChartKind::Bar
        | ChartKind::StackedBar
        | ChartKind::Line
        | ChartKind::Area
        | ChartKind::Treemap
        | ChartKind::Heatmap => 200.0,
    };
    let base_style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .height_px(default_h)
        .color(theme.text.primary)
        .merge_opt(nve_style.as_ref());

    let label_for_a11y = aria_label.clone().or_else(|| title.clone());
    let row = ChartRow {
        spec,
        palette: resolved_palette,
        title: title.unwrap_or_default(),
        aria_label: aria_label.unwrap_or_default(),
    };
    let chart_table = table_attr::<nve_charts::Chart, _>(row, ChartRow::write);
    let combined_table = TableAttr::chain_opt(Some(chart_table), nve_table);

    rsx! {
        view {
            test_id: test_id,
            accessibility_role: "region",
            accessibility_label: label_for_a11y,
            nve_table: combined_table,
            nve_style: base_style,
        }
    }
}
