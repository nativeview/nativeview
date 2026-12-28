//! Cartesian (Bar, StackedBar, Line, Area, Sparkline, Composed) SVG emitters shared by [`super`].

use std::cell::RefCell;
use core::fmt::Write as _;

use crate::axes::{AxisLayout, PlotRect, format_axis_value, select_x_tick_indices, truncate_label};
use crate::desc::{AXIS_Y, AXIS_Y2, ChartKind, ChartSeriesKind, ChartYAxis};
use crate::geometry::{
    BarRect, CubicScratch, CubicSegment, category_count, compute_bar_rects_dual,
    compute_line_series_dual, compute_monotone_cubic_with_scratch, compute_secondary_value_axis,
    compute_value_axis, line_x_at,
};

thread_local! {
    static SVG_CUBIC_SCRATCH: RefCell<(CubicScratch, Vec<CubicSegment>)> =
        RefCell::new((CubicScratch::default(), Vec::new()));
}
use crate::model::{ChartSeries, ChartSpec};
use crate::palette::ChartColorSlot;
use crate::svg::bands::{
    emit_horizontal_bar_bands, emit_horizontal_bar_tooltips, emit_interactive_bands,
    emit_interactive_tooltips,
};
use crate::svg::{ColorMode, MONO_FONT, SANS_FONT, WebSvgOptions, emit_axis_titles, write_xml_escaped};
use crate::ChartSelection;

fn emit_cartesian_grid_and_axes(
    spec: &ChartSpec,
    mode: ColorMode<'_>,
    plot: PlotRect,
    axis: &AxisLayout,
    right_axis: Option<&AxisLayout>,
    is_bar: bool,
    out: &mut String,
) {
    if spec.horizontal && is_bar {
        for tick in &axis.ticks {
            let x = plot.x + tick.position * plot.w;
            if spec.show_grid {
                let _ = write!(out, "<line x1=\"{x:.1}\" y1=\"{:.1}\" x2=\"{x:.1}\" y2=\"{:.1}\" stroke=\"", plot.y, plot.bottom());
                mode.write_color(ChartColorSlot::Grid, out);
                out.push_str("\" stroke-width=\"1\"/>");
            }
            if spec.show_axes {
                let _ = write!(out, "<text x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"", plot.bottom() + 14.0);
                mode.write_color(ChartColorSlot::TextMuted, out);
                out.push_str("\">");
                write_xml_escaped(&tick.label, out);
                out.push_str("</text>");
            }
        }
        if spec.show_axes {
            let cats = category_count(spec);
            let slot_h = if cats > 0 { plot.h / cats as f32 } else { plot.h };
            for (ci, lbl) in spec.x_labels.iter().enumerate() {
                let cy = plot.y + (ci as f32 + 0.5) * slot_h + 3.5;
                let short = truncate_label(lbl, 12);
                let _ = write!(out, "<text x=\"{:.1}\" y=\"{cy:.1}\" text-anchor=\"end\" font-family=\"{SANS_FONT}\" font-size=\"11\" fill=\"", plot.x - 8.0);
                mode.write_color(ChartColorSlot::TextMuted, out);
                out.push_str("\">");
                write_xml_escaped(&short, out);
                out.push_str("</text>");
            }
            emit_axis_titles(spec, mode, plot, out);
        }
        return;
    }

    for tick in &axis.ticks {
        let y = plot.bottom() - tick.position * plot.h;
        if spec.show_grid {
            let _ = write!(out, "<line x1=\"{:.1}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{y:.1}\" stroke=\"", plot.x, plot.right());
            mode.write_color(ChartColorSlot::Grid, out);
            out.push_str("\" stroke-width=\"1\"/>");
        }
        if spec.show_axes {
            let _ = write!(out, "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"", plot.x - 8.0, y + 3.5);
            mode.write_color(ChartColorSlot::TextMuted, out);
            out.push_str("\">");
            write_xml_escaped(&tick.label, out);
            out.push_str("</text>");
        }
    }

    if let Some(ra) = right_axis
        && spec.show_axes
    {
        for tick in &ra.ticks {
            let y = plot.bottom() - tick.position * plot.h;
            let _ = write!(out, "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"start\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"", plot.right() + 8.0, y + 3.5);
            mode.write_color(ChartColorSlot::TextMuted, out);
            out.push_str("\">");
            write_xml_escaped(&tick.label, out);
            out.push_str("</text>");
        }
    }

    if spec.show_axes {
        let _ = write!(out, "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"", plot.x, plot.bottom(), plot.right(), plot.bottom());
        mode.write_color(ChartColorSlot::Axis, out);
        out.push_str("\" stroke-width=\"1\"/>");
        let cats = category_count(spec);
        for i in select_x_tick_indices(cats, plot.w, 64.0) {
            let lbl = spec.x_labels.get(i).map(String::as_str).unwrap_or("");
            if lbl.is_empty() { continue; }
            let x = if is_bar { plot.x + (i as f32 + 0.5) * (plot.w / cats.max(1) as f32) } else { line_x_at(i, cats, plot) };
            let anchor = if !is_bar && cats > 1 && i == 0 { "start" } else if !is_bar && cats > 1 && i + 1 == cats { "end" } else { "middle" };
            let _ = write!(out, "<text x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"{anchor}\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"", plot.bottom() + 15.0);
            mode.write_color(ChartColorSlot::TextMuted, out);
            out.push_str("\">");
            write_xml_escaped(lbl, out);
            out.push_str("</text>");
        }
        emit_axis_titles(spec, mode, plot, out);
    }
}

fn emit_reference_lines(
    spec: &ChartSpec,
    mode: ColorMode<'_>,
    plot: PlotRect,
    left_axis: &AxisLayout,
    right_axis: Option<&AxisLayout>,
    out: &mut String,
) {
    for r in &spec.reference_lines {
        if (r.axis != AXIS_Y && r.axis != AXIS_Y2) || !r.value.is_finite() { continue; }
        let axis = if r.axis == AXIS_Y2 { right_axis.unwrap_or(left_axis) } else { left_axis };
        let dash = if r.dashed { " stroke-dasharray=\"5 4\"" } else { "" };
        if spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar) {
            let x = plot.x + axis.map(r.value) * plot.w;
            let _ = write!(out, "<line x1=\"{x:.1}\" y1=\"{:.1}\" x2=\"{x:.1}\" y2=\"{:.1}\" stroke=\"", plot.y, plot.bottom());
            mode.write_color(r.color_slot, out);
            let _ = write!(out, "\" stroke-width=\"1.5\"{dash}/>");
            if !r.label.is_empty() {
                let _ = write!(out, "<text x=\"{:.1}\" y=\"{:.1}\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"", (x + 4.0).min(plot.right() - 40.0), plot.y + 11.0);
                mode.write_color(r.color_slot, out);
                out.push_str("\">");
                write_xml_escaped(&r.label, out);
                out.push_str("</text>");
            }
        } else {
            let y = plot.bottom() - axis.map(r.value) * plot.h;
            let _ = write!(out, "<line x1=\"{:.1}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{y:.1}\" stroke=\"", plot.x, plot.right());
            mode.write_color(r.color_slot, out);
            let _ = write!(out, "\" stroke-width=\"1.5\"{dash}/>");
            if !r.label.is_empty() {
                let _ = write!(out, "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"", plot.right() - 4.0, (y - 4.0).max(plot.y + 10.0));
                mode.write_color(r.color_slot, out);
                out.push_str("\">");
                write_xml_escaped(&r.label, out);
                out.push_str("</text>");
            }
        }
    }
}

fn format_point_a11y_label(
    spec: &ChartSpec,
    series: Option<&ChartSeries>,
    point_idx: usize,
    value: f32,
    y_axis: ChartYAxis,
) -> String {
    let fmt = if spec.kind == ChartKind::Composed && y_axis == ChartYAxis::Right {
        spec.y2_format
    } else {
        spec.y_format
    };
    let val_str = format_axis_value(f64::from(value), fmt);
    let pt_lbl = series
        .and_then(|s| s.points.get(point_idx))
        .map(|p| p.label.as_str())
        .filter(|l| !l.is_empty());
    let cat = pt_lbl
        .or_else(|| spec.x_labels.get(point_idx).map(String::as_str).filter(|l| !l.is_empty()));
    let s_name = series.map(|s| s.name.as_str()).filter(|n| !n.is_empty());
    match (s_name, cat) {
        (Some(sn), Some(c)) => format!("{sn}, {c}: {val_str}"),
        (Some(sn), None) => format!("{sn}, #{}: {val_str}", point_idx + 1),
        (None, Some(c)) => format!("{c}: {val_str}"),
        (None, None) => format!("#{}: {val_str}", point_idx + 1),
    }
}

fn emit_bar_rects(
    spec: &ChartSpec,
    mode: ColorMode<'_>,
    plot: PlotRect,
    bars: &[BarRect],
    opts: WebSvgOptions,
    hovered: Option<ChartSelection>,
    out: &mut String,
) {
    let horiz = spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar);
    for b in bars {
        if b.w <= 0.0 || b.h <= 0.0 { continue; }
        let rx = b.w.min(b.h).min(3.0);
        let cur_sel = (b.series_idx <= u16::MAX as usize && b.point_idx <= u16::MAX as usize)
            .then(|| ChartSelection::new(b.series_idx as u16, b.point_idx as u16));
        let is_selected = cur_sel.is_some() && cur_sel == opts.selected;
        let is_hovered = cur_sel.is_some() && cur_sel == hovered;
        let mut a11y_label: Option<String> = None;
        if mode.is_web() && cur_sel.is_some() {
            let (ax, ay) = if horiz {
                (if b.value >= 0.0 { b.x + b.w } else { b.x }, b.y + b.h * 0.5)
            } else {
                (b.x + b.w * 0.5, if b.value >= 0.0 { b.y } else { b.y + b.h })
            };
            let _ = write!(out, "<g class=\"nv-ch-tile\"");
            if opts.interactive {
                let lbl = format_point_a11y_label(spec, spec.series.get(b.series_idx), b.point_idx, b.value, b.y_axis);
                let pressed = if is_selected { "true" } else { "false" };
                let _ = write!(out, " tabindex=\"0\" role=\"button\" aria-pressed=\"{pressed}\" aria-label=\"");
                write_xml_escaped(&lbl, out);
                out.push('"');
                a11y_label = Some(lbl);
            } else {
                out.push_str(" pointer-events=\"none\"");
            }
            let _ = write!(out, " data-nv-chart-group=\"{}\" data-nv-chart-item=\"{}\" data-nv-chart-val=\"{:.4}\" data-nv-chart-ax=\"{ax:.1}\" data-nv-chart-ay=\"{ay:.1}\"", b.series_idx, b.point_idx, b.value);
            if is_selected { out.push_str(" data-selected=\"true\""); }
            if is_hovered { out.push_str(" data-hovered=\"true\""); }
            out.push('>');
            if let Some(lbl) = a11y_label.as_deref() {
                out.push_str("<title>");
                write_xml_escaped(lbl, out);
                out.push_str("</title>");
            }
        }
        let _ = write!(out, "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"{rx:.1}\" fill=\"", b.x, b.y, b.w, b.h);
        mode.write_color(b.color_slot, out);
        if is_selected && !mode.is_web() {
            out.push_str("\" stroke=\"");
            mode.write_color(ChartColorSlot::Focus, out);
            out.push_str("\" stroke-width=\"2\"/>");
        } else {
            out.push_str("\"/>");
        }
        if mode.is_web() && cur_sel.is_some() { out.push_str("</g>"); }
        if spec.show_bar_labels {
            let fmt = match b.y_axis { ChartYAxis::Left => spec.y_format, ChartYAxis::Right => spec.y2_format };
            let pt_lbl = spec.series.get(b.series_idx).and_then(|s| s.points.get(b.point_idx)).map(|p| p.label.as_str()).filter(|l| !l.is_empty());
            let formatted;
            let text = if let Some(l) = pt_lbl { l } else { formatted = format_axis_value(f64::from(b.value), fmt); formatted.as_str() };
            if horiz {
                let _ = write!(out, "<text x=\"{:.1}\" y=\"{:.1}\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"", (b.x + b.w + 4.0).min(plot.right() + 38.0), b.y + b.h * 0.5 + 3.5);
                mode.write_color(ChartColorSlot::TextMuted, out);
                out.push_str("\">");
                write_xml_escaped(text, out);
                out.push_str("</text>");
            } else if b.w >= 14.0 {
                let ly = if b.value >= 0.0 { (b.y - 4.0).max(plot.y - 2.0) } else { (b.y + b.h + 11.0).min(plot.bottom() + 12.0) };
                let _ = write!(out, "<text x=\"{:.1}\" y=\"{ly:.1}\" text-anchor=\"middle\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"", b.x + b.w * 0.5);
                mode.write_color(ChartColorSlot::TextMuted, out);
                out.push_str("\">");
                write_xml_escaped(text, out);
                out.push_str("</text>");
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_series_curve(
    spec: &ChartSpec,
    series_idx: usize,
    s: &ChartSeries,
    pts: &[(f32, f32)],
    scale: crate::AxisScale,
    force_area: bool,
    stroke_w: f32,
    plot: PlotRect,
    mode: ColorMode<'_>,
    opts: WebSvgOptions,
    hovered: Option<ChartSelection>,
    scratch: &mut CubicScratch,
    segments: &mut Vec<CubicSegment>,
    out: &mut String,
) {
    if pts.is_empty() { return; }
    let fill_area = force_area || s.area_fill;
    let use_smooth = s.smooth && pts.len() >= 3;
    segments.clear();
    if use_smooth {
        compute_monotone_cubic_with_scratch(pts, scratch, segments);
    }

    if fill_area && pts.len() >= 2 {
        out.push_str("<path d=\"");
        let _ = write!(out, "M{:.1},{:.1} L{:.1},{:.1}", pts[0].0, plot.bottom(), pts[0].0, pts[0].1);
        if use_smooth {
            for seg in segments.iter() {
                let _ = write!(out, " C{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}", seg.c1.0, seg.c1.1, seg.c2.0, seg.c2.1, seg.p1.0, seg.p1.1);
            }
        } else {
            for &(x, y) in &pts[1..] { let _ = write!(out, " L{x:.1},{y:.1}"); }
        }
        let _ = write!(out, " L{:.1},{:.1} Z\" fill=\"", pts[pts.len() - 1].0, plot.bottom());
        mode.write_color(s.color_slot, out);
        out.push_str("\" fill-opacity=\"0.16\"/>");
    }

    if pts.len() >= 2 {
        let dash = if s.dashed { " stroke-dasharray=\"5 3\"" } else { "" };
        if use_smooth {
            out.push_str("<path fill=\"none\" stroke=\"");
            mode.write_color(s.color_slot, out);
            let _ = write!(out, "\" stroke-width=\"{stroke_w:.2}\" stroke-linejoin=\"round\" stroke-linecap=\"round\"{dash} d=\"M{:.1},{:.1}", pts[0].0, pts[0].1);
            for seg in segments.iter() {
                let _ = write!(out, " C{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}", seg.c1.0, seg.c1.1, seg.c2.0, seg.c2.1, seg.p1.0, seg.p1.1);
            }
            out.push_str("\"/>");
        } else {
            out.push_str("<polyline fill=\"none\" stroke=\"");
            mode.write_color(s.color_slot, out);
            let _ = write!(out, "\" stroke-width=\"{stroke_w:.2}\" stroke-linejoin=\"round\" stroke-linecap=\"round\"{dash} points=\"");
            for (i, &(x, y)) in pts.iter().enumerate() {
                if i > 0 { out.push(' '); }
                let _ = write!(out, "{x:.1},{y:.1}");
            }
            out.push_str("\"/>");
        }
        let mut pt_iter = s
            .points
            .iter()
            .enumerate()
            .filter(|(_, p)| crate::geometry::cartesian::is_plottable_point(p.y, scale));
        for &(x, y) in pts {
            if let Some((pi, pt)) = pt_iter.next() {
                if let Some(override_slot) = pt.color_slot {
                    let _ = write!(out, "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"3.5\" fill=\"");
                    mode.write_color(override_slot, out);
                    out.push_str("\"/>");
                }
                if mode.is_web() && series_idx <= u16::MAX as usize && pi <= u16::MAX as usize {
                    let cur = ChartSelection::new(series_idx as u16, pi as u16);
                    let is_sel = opts.selected == Some(cur);
                    let is_hov = hovered == Some(cur);
                    out.push_str("<circle class=\"nv-ch-tile\"");
                    let a11y_lbl = if opts.interactive {
                        let lbl = format_point_a11y_label(spec, Some(s), pi, pt.y, s.y_axis);
                        let pressed = if is_sel { "true" } else { "false" };
                        let _ = write!(out, " tabindex=\"0\" role=\"button\" aria-pressed=\"{pressed}\" aria-label=\"");
                        write_xml_escaped(&lbl, out);
                        out.push('"');
                        Some(lbl)
                    } else {
                        out.push_str(" pointer-events=\"none\"");
                        None
                    };
                    let _ = write!(
                        out,
                        " cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"6\" fill=\"transparent\" data-nv-chart-group=\"{series_idx}\" data-nv-chart-item=\"{pi}\" data-nv-chart-val=\"{:.4}\" data-nv-chart-ax=\"{x:.1}\" data-nv-chart-ay=\"{y:.1}\"{}{}",
                        pt.y,
                        if is_sel { " data-selected=\"true\"" } else { "" },
                        if is_hov { " data-hovered=\"true\"" } else { "" },
                    );
                    if let Some(lbl) = a11y_lbl.as_deref() {
                        out.push_str("><title>");
                        write_xml_escaped(lbl, out);
                        out.push_str("</title></circle>");
                    } else {
                        out.push_str("/>");
                    }
                }
            }
        }
    } else {
        let (x, y) = pts[0];
        let pt_opt = s
            .points
            .iter()
            .enumerate()
            .find(|(_, p)| crate::geometry::cartesian::is_plottable_point(p.y, scale));
        let slot = pt_opt.and_then(|(_, p)| p.color_slot).unwrap_or(s.color_slot);
        let _ = write!(out, "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"3\" fill=\"");
        mode.write_color(slot, out);
        out.push_str("\"/>");
        if mode.is_web()
            && let Some((pi, pt)) = pt_opt
            && series_idx <= u16::MAX as usize
            && pi <= u16::MAX as usize
        {
            let cur = ChartSelection::new(series_idx as u16, pi as u16);
            let is_sel = opts.selected == Some(cur);
            let is_hov = hovered == Some(cur);
            out.push_str("<circle class=\"nv-ch-tile\"");
            let a11y_lbl = if opts.interactive {
                let lbl = format_point_a11y_label(spec, Some(s), pi, pt.y, s.y_axis);
                let pressed = if is_sel { "true" } else { "false" };
                let _ = write!(out, " tabindex=\"0\" role=\"button\" aria-pressed=\"{pressed}\" aria-label=\"");
                write_xml_escaped(&lbl, out);
                out.push('"');
                Some(lbl)
            } else {
                out.push_str(" pointer-events=\"none\"");
                None
            };
            let _ = write!(
                out,
                " cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"6\" fill=\"transparent\" data-nv-chart-group=\"{series_idx}\" data-nv-chart-item=\"{pi}\" data-nv-chart-val=\"{:.4}\" data-nv-chart-ax=\"{x:.1}\" data-nv-chart-ay=\"{y:.1}\"{}{}",
                pt.y,
                if is_sel { " data-selected=\"true\"" } else { "" },
                if is_hov { " data-hovered=\"true\"" } else { "" },
            );
            if let Some(lbl) = a11y_lbl.as_deref() {
                out.push_str("><title>");
                write_xml_escaped(lbl, out);
                out.push_str("</title></circle>");
            } else {
                out.push_str("/>");
            }
        }
    }
}

pub(super) fn emit_bars(spec: &ChartSpec, mode: ColorMode<'_>, plot: PlotRect, opts: WebSvgOptions, hovered: Option<ChartSelection>, out: &mut String) {
    let axis = compute_value_axis(spec, 5);
    emit_cartesian_grid_and_axes(spec, mode, plot, &axis, None, true, out);
    if mode.is_web() && spec.show_crosshair && opts.interactive {
        if spec.horizontal { emit_horizontal_bar_bands(spec, plot, hovered, false, out); } else { emit_interactive_bands(spec, plot, true, hovered, false, out); }
    }
    let bars = compute_bar_rects_dual(spec, plot, &axis, &axis);
    emit_bar_rects(spec, mode, plot, &bars, opts, hovered, out);
    emit_reference_lines(spec, mode, plot, &axis, None, out);
    if mode.is_web() && spec.show_crosshair {
        if opts.interactive {
            if spec.horizontal { emit_horizontal_bar_tooltips(spec, plot, hovered, out); } else { emit_interactive_tooltips(spec, plot, true, hovered, out); }
        } else if spec.horizontal {
            emit_horizontal_bar_bands(spec, plot, hovered, true, out);
        } else {
            emit_interactive_bands(spec, plot, true, hovered, true, out);
        }
    }
}

pub(super) fn emit_lines(spec: &ChartSpec, mode: ColorMode<'_>, plot: PlotRect, opts: WebSvgOptions, hovered: Option<ChartSelection>, out: &mut String) {
    let axis = compute_value_axis(spec, 5);
    if spec.kind != ChartKind::Sparkline { emit_cartesian_grid_and_axes(spec, mode, plot, &axis, None, false, out); }
    if mode.is_web() && spec.kind != ChartKind::Sparkline && spec.show_crosshair && opts.interactive {
        emit_interactive_bands(spec, plot, false, hovered, false, out);
    }
    let polylines = compute_line_series_dual(spec, plot, &axis, &axis);
    let stroke_w = if spec.kind == ChartKind::Sparkline { 1.75 } else { 2.0 };
    SVG_CUBIC_SCRATCH.with_borrow_mut(|(scratch, segments)| {
        for (si, (s, pts)) in spec.series.iter().zip(&polylines).enumerate() {
            emit_series_curve(spec, si, s, pts, axis.scale, spec.kind == ChartKind::Area, stroke_w, plot, mode, opts, hovered, scratch, segments, out);
        }
    });
    if spec.kind != ChartKind::Sparkline {
        emit_reference_lines(spec, mode, plot, &axis, None, out);
        if mode.is_web() && spec.show_crosshair {
            if opts.interactive {
                emit_interactive_tooltips(spec, plot, false, hovered, out);
            } else {
                emit_interactive_bands(spec, plot, false, hovered, true, out);
            }
        }
    }
}

pub(super) fn emit_composed(spec: &ChartSpec, mode: ColorMode<'_>, plot: PlotRect, opts: WebSvgOptions, hovered: Option<ChartSelection>, out: &mut String) {
    let left_axis = compute_value_axis(spec, 5);
    let right_axis = spec.has_secondary_y_axis().then(|| compute_secondary_value_axis(spec, 5));
    let has_bars = spec.series.iter().any(|s| matches!(s.resolved_kind(spec.kind), ChartSeriesKind::Bar | ChartSeriesKind::StackedBar));
    emit_cartesian_grid_and_axes(spec, mode, plot, &left_axis, right_axis.as_ref(), has_bars, out);
    if mode.is_web() && spec.show_crosshair && opts.interactive {
        emit_interactive_bands(spec, plot, has_bars, hovered, false, out);
    }
    let ra_ref = right_axis.as_ref().unwrap_or(&left_axis);
    let bars = compute_bar_rects_dual(spec, plot, &left_axis, ra_ref);
    emit_bar_rects(spec, mode, plot, &bars, opts, hovered, out);
    let polylines = compute_line_series_dual(spec, plot, &left_axis, ra_ref);
    SVG_CUBIC_SCRATCH.with_borrow_mut(|(scratch, segments)| {
        for (si, (s, pts)) in spec.series.iter().zip(&polylines).enumerate() {
            if pts.is_empty() { continue; }
            let sc = match s.y_axis { ChartYAxis::Left => left_axis.scale, ChartYAxis::Right => ra_ref.scale };
            emit_series_curve(spec, si, s, pts, sc, s.resolved_kind(spec.kind) == ChartSeriesKind::Area, 2.0, plot, mode, opts, hovered, scratch, segments, out);
        }
    });
    emit_reference_lines(spec, mode, plot, &left_axis, right_axis.as_ref(), out);
    if mode.is_web() && spec.show_crosshair {
        if opts.interactive {
            emit_interactive_tooltips(spec, plot, has_bars, hovered, out);
        } else {
            emit_interactive_bands(spec, plot, has_bars, hovered, true, out);
        }
    }
}
