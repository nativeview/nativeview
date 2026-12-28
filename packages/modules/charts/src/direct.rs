//! Stateless Direct-FFI implementation of [`crate::spec::ChartsHybrid`] bridging foreign SDK
//! callers directly onto the canonical `nativeview-charts` Rust engine.

use nativeview_store::Rgba;

use crate::desc::{AXIS_X, AXIS_Y, AXIS_Y2};
use crate::spec::{
    AxisFormat, AxisLayout as SpecAxisLayout, AxisScale,
    AxisTick as SpecAxisTick, ChartAxis as SpecChartAxis,
    ChartHeatmapCell as SpecHeatmapCell, ChartPalette as SpecPalette,
    ChartPoint as SpecChartPoint, ChartReferenceLine as SpecRefLine,
    ChartSelection as SpecSelection, ChartSeries as SpecChartSeries,
    ChartSpec as SpecChartSpec, ChartTheme as SpecChartTheme,
    ChartTreemapGroup as SpecTreemapGroup, ChartTreemapItem as SpecTreemapItem,
    ChartsHybrid, NormRect as SpecNormRect, TileLabelVisibility,
    TreemapGroupInput as SpecGroupInput, TreemapGroupLayout as SpecGroupLayout,
    TreemapLayout as SpecTreemapLayout, TreemapTileInput as SpecTileInput,
    TreemapTileLayout as SpecTileLayout, TreemapWeighting,
    WebSvgOptions as SpecWebSvgOptions,
};

/// Zero-sized stateless Direct-FFI implementation of [`ChartsHybrid`].
#[derive(Debug, Default, Clone, Copy)]
pub struct DirectChartsEngine;

#[inline]
const fn to_palette(p: SpecPalette) -> crate::ChartPalette {
    crate::ChartPalette {
        bg: Rgba(p.bg),
        surface: Rgba(p.surface),
        grid: Rgba(p.grid),
        axis: Rgba(p.axis),
        text: Rgba(p.text),
        text_muted: Rgba(p.text_muted),
        focus: Rgba(p.focus),
        threshold: Rgba(p.threshold),
        series: [
            Rgba(p.series0),
            Rgba(p.series1),
            Rgba(p.series2),
            Rgba(p.series3),
            Rgba(p.series4),
            Rgba(p.series5),
        ],
    }
}

#[inline]
const fn from_palette(p: crate::ChartPalette) -> SpecPalette {
    SpecPalette {
        bg: p.bg.0,
        surface: p.surface.0,
        grid: p.grid.0,
        axis: p.axis.0,
        text: p.text.0,
        text_muted: p.text_muted.0,
        focus: p.focus.0,
        threshold: p.threshold.0,
        series0: p.series[0].0,
        series1: p.series[1].0,
        series2: p.series[2].0,
        series3: p.series[3].0,
        series4: p.series[4].0,
        series5: p.series[5].0,
    }
}

#[inline]
const fn from_norm_rect(r: crate::NormRect) -> SpecNormRect {
    SpecNormRect {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
    }
}

fn to_chart_spec(s: SpecChartSpec) -> crate::ChartSpec {
    let mut out = crate::ChartSpec::new(s.kind);
    out.horizontal = s.horizontal;
    out.show_grid = s.show_grid;
    out.show_axes = s.show_axes;
    out.show_legend = s.show_legend;
    out.show_bar_labels = s.show_bar_labels;
    out.show_crosshair = s.show_crosshair;
    out.y_scale = s.y_scale;
    out.y_format = s.y_format;
    out.y2_scale = s.y2_scale;
    out.y2_format = s.y2_format;
    out.weighting = s.weighting;
    out.y_min = s.y_min;
    out.y_max = s.y_max;
    out.y2_min = s.y2_min;
    out.y2_max = s.y2_max;
    out.inner_radius_ratio = s.inner_radius_ratio;
    out.padding_angle = s.padding_angle;
    out.center_metric = s.center_metric;
    out.center_label = s.center_label;
    out.x_title = s.x_title;
    out.y_title = s.y_title;
    out.y2_title = s.y2_title;
    out.x_labels = s.x_labels;
    out.y_labels = s.y_labels;
    out.series = s
        .series
        .into_iter()
        .map(|ser: SpecChartSeries| {
            let mut series = crate::ChartSeries::new(ser.name, ser.color_slot);
            series.area_fill = ser.area_fill;
            series.dashed = ser.dashed;
            series.kind = ser.kind;
            series.y_axis = ser.y_axis;
            series.smooth = ser.smooth;
            series.points = ser
                .points
                .into_iter()
                .map(|p: SpecChartPoint| {
                    let mut pt = crate::ChartPoint::new(p.x, p.y).with_label(p.label);
                    if let Some(cs) = p.color_slot {
                        pt = pt.with_color_slot(cs);
                    }
                    pt
                })
                .collect();
            series
        })
        .collect();
    out.reference_lines = s
        .reference_lines
        .into_iter()
        .map(|r: SpecRefLine| crate::ChartReferenceLine {
            axis: match r.axis {
                SpecChartAxis::X => AXIS_X,
                SpecChartAxis::Y => AXIS_Y,
                SpecChartAxis::Y2 => AXIS_Y2,
            },
            value: r.value,
            color_slot: r.color_slot,
            dashed: r.dashed,
            label: r.label,
        })
        .collect();
    out.treemap_groups = s
        .treemap_groups
        .into_iter()
        .map(|g: SpecTreemapGroup| crate::ChartTreemapGroup {
            label: g.label,
            color_slot: g.color_slot,
            items: g
                .items
                .into_iter()
                .map(|it: SpecTreemapItem| crate::ChartTreemapItem {
                    label: it.label,
                    detail: it.detail,
                    weight: it.weight,
                    color_slot: it.color_slot,
                    hatched: it.hatched,
                })
                .collect(),
        })
        .collect();
    out.heatmap_cells = s
        .heatmap_cells
        .into_iter()
        .map(|c: SpecHeatmapCell| crate::ChartHeatmapCell {
            row: c.row,
            col: c.col,
            value: c.value,
            color_slot: c.color_slot,
            label: c.label,
        })
        .collect();
    out
}

impl ChartsHybrid for DirectChartsEngine {
    #[inline]
    fn default_palette(theme: SpecChartTheme) -> SpecPalette {
        let p = match theme {
            SpecChartTheme::Dark => crate::ChartPalette::DEFAULT_DARK,
            SpecChartTheme::Light => crate::ChartPalette::DEFAULT_LIGHT,
        };
        from_palette(p)
    }

    #[inline]
    fn tile_label_visibility(px_w: f32, px_h: f32, has_detail: bool) -> TileLabelVisibility {
        let (show_label, show_detail) = crate::tile_label_visibility(px_w, px_h, has_detail);
        TileLabelVisibility {
            show_label,
            show_detail,
        }
    }

    fn render_standalone_svg(
        spec: SpecChartSpec,
        palette: SpecPalette,
        width: f32,
        height: f32,
    ) -> String {
        let native_spec = to_chart_spec(spec);
        let native_palette = to_palette(palette);
        crate::render_standalone_svg(&native_spec, &native_palette, width, height)
    }

    fn render_standalone_svg_themed(
        spec: SpecChartSpec,
        theme: SpecChartTheme,
        width: f32,
        height: f32,
    ) -> String {
        let native_spec = to_chart_spec(spec);
        let native_palette = match theme {
            SpecChartTheme::Dark => crate::ChartPalette::DEFAULT_DARK,
            SpecChartTheme::Light => crate::ChartPalette::DEFAULT_LIGHT,
        };
        crate::render_standalone_svg(&native_spec, &native_palette, width, height)
    }

    fn render_web_svg(
        spec: SpecChartSpec,
        title: &str,
        aria_label: &str,
        width: f32,
        height: f32,
        options: SpecWebSvgOptions,
    ) -> String {
        let native_spec = to_chart_spec(spec);
        let selected = options.selected.and_then(|sel| {
            let g = u16::try_from(sel.group_idx).ok()?;
            let i = u16::try_from(sel.item_idx).ok()?;
            Some(crate::ChartSelection::new(g, i))
        });
        let opts = crate::WebSvgOptions {
            interactive: options.interactive,
            selected,
        };
        let mut out = String::with_capacity(4096);
        crate::write_web_svg_inner_with_options(
            &native_spec,
            title,
            aria_label,
            width,
            height,
            opts,
            &mut out,
        );
        out
    }

    fn layout_treemap(
        groups: Vec<SpecGroupInput>,
        items: Vec<SpecTileInput>,
        weighting: TreemapWeighting,
        ref_width: f32,
        ref_height: f32,
    ) -> SpecTreemapLayout {
        let g_inputs: Vec<crate::TreemapGroupInput<'_>> = groups
            .iter()
            .map(|g| crate::TreemapGroupInput {
                group_idx: g.group_idx as usize,
                color_slot: g.color_slot,
                label: &g.label,
            })
            .collect();
        let t_inputs: Vec<crate::TreemapTileInput<'_>> = items
            .iter()
            .map(|t| crate::TreemapTileInput {
                group_idx: t.group_idx as usize,
                item_idx: t.item_idx as usize,
                weight: t.weight,
                color_slot: t.color_slot,
                hatched: t.hatched,
                label: &t.label,
                detail: &t.detail,
            })
            .collect();
        let out = crate::layout_treemap(
            &g_inputs,
            &t_inputs,
            weighting,
            ref_width,
            ref_height,
        );
        SpecTreemapLayout {
            groups: out
                .groups
                .into_iter()
                .map(|g| SpecGroupLayout {
                    group_idx: g.group_idx as u32,
                    rect: from_norm_rect(g.rect),
                    header_rect: from_norm_rect(g.header_rect),
                    content_rect: from_norm_rect(g.content_rect),
                    color_slot: g.color_slot,
                    show_header: g.show_header,
                    tile_start: g.tile_start as u32,
                    tile_end: g.tile_end as u32,
                })
                .collect(),
            tiles: out
                .tiles
                .into_iter()
                .map(|t| SpecTileLayout {
                    group_idx: t.group_idx as u32,
                    item_idx: t.item_idx as u32,
                    rect: from_norm_rect(t.rect),
                    color_slot: t.color_slot,
                    hatched: t.hatched,
                    show_label: t.show_label,
                    show_detail: t.show_detail,
                })
                .collect(),
        }
    }

    fn hit_test_chart(
        spec: SpecChartSpec,
        width: f32,
        height: f32,
        x: f32,
        y: f32,
    ) -> Option<SpecSelection> {
        let native_spec = to_chart_spec(spec);
        crate::hit_test_chart(&native_spec, width, height, x, y).map(|sel| SpecSelection {
            group_idx: u32::from(sel.group_idx),
            item_idx: u32::from(sel.item_idx),
        })
    }

    fn compute_nice_axis(
        data_min: f32,
        data_max: f32,
        scale: AxisScale,
        format: AxisFormat,
        max_ticks: u32,
        forced_min: Option<f32>,
        forced_max: Option<f32>,
    ) -> SpecAxisLayout {
        let axis = crate::compute_nice_axis(
            data_min,
            data_max,
            scale,
            format,
            max_ticks as usize,
            forced_min,
            forced_max,
        );
        SpecAxisLayout {
            min: axis.min,
            max: axis.max,
            scale: axis.scale,
            ticks: axis
                .ticks
                .into_iter()
                .map(|t| SpecAxisTick {
                    value: t.value,
                    position: t.position,
                    label: t.label,
                })
                .collect(),
        }
    }

    fn format_axis_value(value: f64, format: AxisFormat) -> String {
        crate::format_axis_value(value, format)
    }

    fn select_x_tick_indices(count: u32, available_width: f32, min_slot_px: f32) -> Vec<u32> {
        crate::select_x_tick_indices(count as usize, available_width, min_slot_px)
            .into_iter()
            .map(|i| i as u32)
            .collect()
    }
}
