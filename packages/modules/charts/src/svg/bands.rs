//! Interactive Web SVG hover/focus crosshair bands and tooltip cards shared by [`super`].

use core::fmt::Write as _;

use crate::axes::{AxisFormat, PlotRect, format_axis_value, truncate_label};
use crate::desc::{ChartKind, ChartYAxis};
use crate::geometry::{category_count, line_x_at};
use crate::svg::{MONO_FONT, SANS_FONT, write_xml_escaped};
use crate::{ChartSelection, ChartSeries, ChartSpec};

#[inline]
fn effective_series_format(spec: &ChartSpec, s: &ChartSeries) -> AxisFormat {
    if spec.kind == ChartKind::Composed && s.y_axis == ChartYAxis::Right {
        spec.y2_format
    } else {
        spec.y_format
    }
}

/// Emits discrete CSS-only hover/focus crosshair bands with right-edge alignment flip in the
/// rightmost 25% of the plot so tooltip cards never clip.
fn emit_tooltip_card(
    spec: &ChartSpec,
    cat_idx: usize,
    header: &str,
    tip: PlotRect,
    rows: usize,
    out: &mut String,
) {
    let _ = write!(
        out,
        "<g class=\"nv-ch-tip\"><rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"5\" fill=\"var(--nv-chart-surface)\" stroke=\"var(--nv-chart-axis)\" stroke-width=\"1\"/>",
        tip.x, tip.y, tip.w, tip.h
    );
    let _ = write!(
        out,
        "<text x=\"{:.1}\" y=\"{:.1}\" font-family=\"{SANS_FONT}\" font-size=\"10\" font-weight=\"600\" fill=\"var(--nv-chart-text)\">",
        tip.x + 8.0,
        tip.y + 14.0
    );
    write_xml_escaped(&truncate_label(header, 16), out);
    out.push_str("</text>");

    for (ri, s) in spec.series.iter().take(rows).enumerate() {
        let fmt = effective_series_format(spec, s);
        let val = s
            .points
            .get(cat_idx)
            .map(|p| format_axis_value(f64::from(p.y), fmt))
            .unwrap_or_else(|| "–".to_owned());
        let ry = tip.y + 28.0 + ri as f32 * 14.0;
        let _ = write!(
            out,
            "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"3\" fill=\"{}\"/>",
            tip.x + 11.0,
            ry - 3.0,
            s.color_slot.css_var()
        );
        let _ = write!(
            out,
            "<text x=\"{:.1}\" y=\"{ry:.1}\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"var(--nv-chart-muted)\">",
            tip.x + 18.0
        );
        let line = if s.name.is_empty() {
            val
        } else {
            format!("{}: {val}", truncate_label(&s.name, 9))
        };
        write_xml_escaped(&line, out);
        out.push_str("</text>");
    }
    out.push_str("</g>");
}

fn emit_band_title(spec: &ChartSpec, cat_idx: usize, header: &str, out: &mut String) {
    out.push_str("<title>");
    write_xml_escaped(header, out);
    for s in spec.series.iter().take(4) {
        if let Some(p) = s.points.get(cat_idx) {
            out.push_str(" — ");
            if !s.name.is_empty() {
                write_xml_escaped(&s.name, out);
                out.push_str(": ");
            }
            let fmt = effective_series_format(spec, s);
            let val = format_axis_value(f64::from(p.y), fmt);
            write_xml_escaped(&val, out);
        }
    }
    out.push_str("</title>");
}

fn emit_horizontal_bar_layer(
    spec: &ChartSpec,
    plot: PlotRect,
    hovered: Option<ChartSelection>,
    tooltips_only: bool,
    include_visuals: bool,
    out: &mut String,
) {
    let cats = category_count(spec);
    if cats == 0 || spec.series.is_empty() {
        return;
    }
    let slot_h = plot.h / cats as f32;
    let rows = spec.series.len().min(4);
    let tip_h = 22.0 + rows as f32 * 14.0;
    let tip_w = 132.0f32.min((plot.w * 0.45).max(88.0));
    let tip_x = (plot.right() - tip_w - 6.0).max(plot.x + 2.0);
    if tooltips_only {
        out.push_str("<g class=\"nv-ch-tip-layer\" pointer-events=\"none\">");
    }
    for i in 0..cats {
        let by = plot.y + i as f32 * slot_h;
        let cy = by + slot_h * 0.5;
        let header = spec
            .x_labels
            .get(i)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("#{}", i + 1));
        let tip_y = (cy - tip_h * 0.5).clamp(plot.y + 2.0, (plot.bottom() - tip_h - 2.0).max(plot.y + 2.0));
        if tooltips_only {
            let _ = write!(out, "<g class=\"nv-ch-tip-band\" data-band-index=\"{i}\"");
        } else {
            let _ = write!(out, "<g class=\"nv-ch-band\" tabindex=\"0\" data-band-index=\"{i}\"");
        }
        if hovered.is_some_and(|h| usize::from(h.item_idx) == i) {
            out.push_str(" data-hovered=\"true\"");
        }
        out.push('>');
        if !tooltips_only {
            emit_band_title(spec, i, &header, out);
            let _ = write!(
                out,
                "<rect x=\"{:.1}\" y=\"{by:.1}\" width=\"{:.1}\" height=\"{slot_h:.1}\" fill=\"transparent\"/>",
                plot.x, plot.w
            );
        }
        if tooltips_only || include_visuals {
            let _ = write!(
                out,
                "<line class=\"nv-ch-rule\" pointer-events=\"none\" x1=\"{:.1}\" y1=\"{cy:.1}\" x2=\"{:.1}\" y2=\"{cy:.1}\" stroke=\"var(--nv-chart-focus)\" stroke-width=\"1\" stroke-dasharray=\"3 3\"/>",
                plot.x, plot.right()
            );
            emit_tooltip_card(spec, i, &header, PlotRect::new(tip_x, tip_y, tip_w, tip_h), rows, out);
        }
        out.push_str("</g>");
    }
    if tooltips_only {
        out.push_str("</g>");
    }
}

pub(crate) fn emit_horizontal_bar_bands(
    spec: &ChartSpec,
    plot: PlotRect,
    hovered: Option<ChartSelection>,
    include_visuals: bool,
    out: &mut String,
) {
    emit_horizontal_bar_layer(spec, plot, hovered, false, include_visuals, out);
}

pub(crate) fn emit_horizontal_bar_tooltips(
    spec: &ChartSpec,
    plot: PlotRect,
    hovered: Option<ChartSelection>,
    out: &mut String,
) {
    emit_horizontal_bar_layer(spec, plot, hovered, true, true, out);
}

pub(crate) fn emit_interactive_bands(
    spec: &ChartSpec,
    plot: PlotRect,
    is_bar: bool,
    hovered: Option<ChartSelection>,
    include_visuals: bool,
    out: &mut String,
) {
    let cats = category_count(spec);
    if cats == 0 || spec.series.is_empty() {
        return;
    }
    let band_w = plot.w / cats as f32;
    let flip_threshold = plot.x + plot.w * 0.75;
    let rows = spec.series.len().min(4);
    let tip_h = 22.0 + rows as f32 * 14.0;
    let tip_w = 132.0f32.min((plot.w * 0.45).max(88.0));

    for i in 0..cats {
        let (cx, bx, bw) = if is_bar {
            let left = plot.x + i as f32 * band_w;
            (left + band_w * 0.5, left, band_w)
        } else {
            let cx = line_x_at(i, cats, plot);
            let left = if i == 0 {
                plot.x
            } else {
                0.5 * (line_x_at(i - 1, cats, plot) + cx)
            };
            let right = if i + 1 == cats {
                plot.right()
            } else {
                0.5 * (cx + line_x_at(i + 1, cats, plot))
            };
            (cx, left, (right - left).max(0.0))
        };
        let header = spec
            .x_labels
            .get(i)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("#{}", i + 1));

        let flip_left = cx > flip_threshold;
        let tip_x = if flip_left {
            (cx - tip_w - 8.0).max(plot.x + 2.0)
        } else {
            (cx + 8.0).min((plot.right() - tip_w - 2.0).max(plot.x + 2.0))
        };
        let tip_y = plot.y + 6.0;

        let _ = write!(out, "<g class=\"nv-ch-band\" tabindex=\"0\" data-band-index=\"{i}\"");
        if flip_left {
            out.push_str(" data-flip=\"left\"");
        }
        if hovered.is_some_and(|h| usize::from(h.item_idx) == i) {
            out.push_str(" data-hovered=\"true\"");
        }
        out.push('>');
        emit_band_title(spec, i, &header, out);
        let _ = write!(
            out,
            "<rect x=\"{bx:.1}\" y=\"{:.1}\" width=\"{bw:.1}\" height=\"{:.1}\" fill=\"transparent\"/>",
            plot.y, plot.h
        );
        if include_visuals {
            let _ = write!(
                out,
                "<line class=\"nv-ch-rule\" pointer-events=\"none\" x1=\"{cx:.1}\" y1=\"{:.1}\" x2=\"{cx:.1}\" y2=\"{:.1}\" stroke=\"var(--nv-chart-focus)\" stroke-width=\"1\" stroke-dasharray=\"3 3\"/>",
                plot.y, plot.bottom()
            );
            emit_tooltip_card(spec, i, &header, PlotRect::new(tip_x, tip_y, tip_w, tip_h), rows, out);
        }
        out.push_str("</g>");
    }
}

pub(crate) fn emit_interactive_tooltips(
    spec: &ChartSpec,
    plot: PlotRect,
    is_bar: bool,
    hovered: Option<ChartSelection>,
    out: &mut String,
) {
    let cats = category_count(spec);
    if cats == 0 || spec.series.is_empty() {
        return;
    }
    let band_w = plot.w / cats as f32;
    let flip_threshold = plot.x + plot.w * 0.75;
    let rows = spec.series.len().min(4);
    let tip_h = 22.0 + rows as f32 * 14.0;
    let tip_w = 132.0f32.min((plot.w * 0.45).max(88.0));
    out.push_str("<g class=\"nv-ch-tip-layer\" pointer-events=\"none\">");
    for i in 0..cats {
        let cx = if is_bar {
            plot.x + (i as f32 + 0.5) * band_w
        } else {
            line_x_at(i, cats, plot)
        };
        let header = spec
            .x_labels
            .get(i)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("#{}", i + 1));
        let flip_left = cx > flip_threshold;
        let tip_x = if flip_left {
            (cx - tip_w - 8.0).max(plot.x + 2.0)
        } else {
            (cx + 8.0).min((plot.right() - tip_w - 2.0).max(plot.x + 2.0))
        };
        let tip_y = plot.y + 6.0;
        let _ = write!(out, "<g class=\"nv-ch-tip-band\" data-band-index=\"{i}\"");
        if flip_left {
            out.push_str(" data-flip=\"left\"");
        }
        if hovered.is_some_and(|h| usize::from(h.item_idx) == i) {
            out.push_str(" data-hovered=\"true\"");
        }
        out.push('>');
        let _ = write!(
            out,
            "<line class=\"nv-ch-rule\" pointer-events=\"none\" x1=\"{cx:.1}\" y1=\"{:.1}\" x2=\"{cx:.1}\" y2=\"{:.1}\" stroke=\"var(--nv-chart-focus)\" stroke-width=\"1\" stroke-dasharray=\"3 3\"/>",
            plot.y, plot.bottom()
        );
        emit_tooltip_card(spec, i, &header, PlotRect::new(tip_x, tip_y, tip_w, tip_h), rows, out);
        out.push_str("</g>");
    }
    out.push_str("</g>");
}
