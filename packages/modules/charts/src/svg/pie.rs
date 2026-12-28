//! Polar Pie and Donut SVG emitter shared by standalone and interactive Web SVG outputs.

use core::fmt::Write as _;

use crate::axes::{PlotRect, format_axis_value, truncate_label};
use crate::geometry::pie::{PieSliceArc, compute_pie_layout};
use crate::model::ChartSpec;
use crate::palette::ChartColorSlot;
use crate::svg::{ColorMode, MONO_FONT, SANS_FONT, WebSvgOptions, write_xml_escaped};
use crate::ChartSelection;

pub(crate) fn emit_pie_or_donut(
    spec: &ChartSpec,
    mode: ColorMode<'_>,
    plot: PlotRect,
    opts: WebSvgOptions,
    hovered: Option<ChartSelection>,
    out: &mut String,
) {
    let layout = compute_pie_layout(spec, plot);
    if layout.slices.is_empty() {
        return;
    }

    let cx = layout.cx;
    let cy = layout.cy;
    let r_out = layout.outer_radius;
    let r_in = layout.inner_radius;

    for slice in &layout.slices {
        let is_selected = slice.slice_idx <= u16::MAX as usize
            && opts.selected == Some(ChartSelection::new(0, slice.slice_idx as u16));

        let pt_label = spec
            .series
            .first()
            .and_then(|s| s.points.get(slice.slice_idx))
            .map(|p| p.label.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("");
        let mut fallback_label = String::new();
        let label = if pt_label.is_empty() {
            let _ = write!(fallback_label, "Slice {}", slice.slice_idx + 1);
            fallback_label.as_str()
        } else {
            pt_label
        };
        let val_str = format_axis_value(f64::from(slice.value), spec.y_format);
        let pct_str = format!("{:.1}%", slice.fraction * 100.0);

        if mode.is_web() {
            let (ax, ay) = slice.mid_anchor(cx, cy, r_in, r_out);
            let _ = write!(out, "<g class=\"nv-ch-tile nv-ch-slice\"");
            if opts.interactive {
                let pressed = if is_selected { "true" } else { "false" };
                let _ = write!(out, " tabindex=\"0\" role=\"button\" aria-pressed=\"{pressed}\" aria-label=\"");
                write_xml_escaped(label, out);
                out.push_str(" — ");
                write_xml_escaped(&val_str, out);
                out.push_str(" (");
                write_xml_escaped(&pct_str, out);
                out.push_str(")\"");
            }
            let _ = write!(
                out,
                " data-nv-chart-group=\"0\" data-nv-chart-item=\"{}\" data-nv-chart-val=\"{:.4}\" data-nv-chart-ax=\"{ax:.1}\" data-nv-chart-ay=\"{ay:.1}\"",
                slice.slice_idx, slice.value
            );
            let is_hovered = slice.slice_idx <= u16::MAX as usize
                && hovered == Some(ChartSelection::new(0, slice.slice_idx as u16));
            if is_selected {
                out.push_str(" data-selected=\"true\"");
            }
            if is_hovered {
                out.push_str(" data-hovered=\"true\"");
            }
            out.push_str("><title>");
            write_xml_escaped(label, out);
            out.push_str(" — ");
            write_xml_escaped(&val_str, out);
            out.push_str(" (");
            write_xml_escaped(&pct_str, out);
            out.push_str(")</title>");
        }

        if slice.is_full_circle {
            if r_in > 0.5 {
                // Full annulus via even-odd two-circle path.
                let _ = write!(
                    out,
                    "<path fill-rule=\"evenodd\" d=\"M{:.1},{:.1} A{r_out:.1},{r_out:.1} 0 1,0 {:.1},{:.1} A{r_out:.1},{r_out:.1} 0 1,0 {:.1},{:.1} Z M{:.1},{:.1} A{r_in:.1},{r_in:.1} 0 1,0 {:.1},{:.1} A{r_in:.1},{r_in:.1} 0 1,0 {:.1},{:.1} Z\" fill=\"",
                    cx - r_out, cy, cx + r_out, cy, cx - r_out, cy,
                    cx - r_in, cy, cx + r_in, cy, cx - r_in, cy,
                );
                mode.write_color(slice.color_slot, out);
                out.push('"');
            } else {
                let _ = write!(out, "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"{r_out:.1}\" fill=\"");
                mode.write_color(slice.color_slot, out);
                out.push('"');
            }
        } else {
            let (ox0, oy0) = PieSliceArc::polar_point(cx, cy, r_out, slice.start_angle);
            let (ox1, oy1) = PieSliceArc::polar_point(cx, cy, r_out, slice.end_angle);
            let large_arc = u8::from((slice.end_angle - slice.start_angle) > core::f32::consts::PI);
            out.push_str("<path d=\"");
            if r_in > 0.5 {
                let (ix0, iy0) = PieSliceArc::polar_point(cx, cy, r_in, slice.start_angle);
                let (ix1, iy1) = PieSliceArc::polar_point(cx, cy, r_in, slice.end_angle);
                let _ = write!(
                    out,
                    "M{ox0:.1},{oy0:.1} A{r_out:.1},{r_out:.1} 0 {large_arc},1 {ox1:.1},{oy1:.1} L{ix1:.1},{iy1:.1} A{r_in:.1},{r_in:.1} 0 {large_arc},0 {ix0:.1},{iy0:.1} Z"
                );
            } else {
                let _ = write!(
                    out,
                    "M{cx:.1},{cy:.1} L{ox0:.1},{oy0:.1} A{r_out:.1},{r_out:.1} 0 {large_arc},1 {ox1:.1},{oy1:.1} Z"
                );
            }
            out.push_str("\" fill=\"");
            mode.write_color(slice.color_slot, out);
            out.push('"');
        }

        if is_selected && !mode.is_web() {
            out.push_str(" stroke=\"");
            mode.write_color(ChartColorSlot::Focus, out);
            out.push_str("\" stroke-width=\"2.25\"/>");
        } else {
            out.push_str("/>");
        }

        if mode.is_web() {
            out.push_str("</g>");
        }
    }

    // Center metric slot for Donut charts (or Pies with inner_radius > 0).
    if r_in >= 18.0 && (!spec.center_metric.is_empty() || !spec.center_label.is_empty()) {
        let max_c = ((r_in * 1.65) / 7.5).floor().max(4.0) as usize;
        if !spec.center_metric.is_empty() {
            let metric_y = if spec.center_label.is_empty() { cy + 5.0 } else { cy - 1.0 };
            let _ = write!(
                out,
                "<text x=\"{cx:.1}\" y=\"{metric_y:.1}\" text-anchor=\"middle\" font-family=\"{MONO_FONT}\" font-size=\"15\" font-weight=\"700\" fill=\""
            );
            mode.write_color(ChartColorSlot::Text, out);
            out.push_str("\">");
            write_xml_escaped(&truncate_label(&spec.center_metric, max_c), out);
            out.push_str("</text>");
        }
        if !spec.center_label.is_empty() {
            let label_y = if spec.center_metric.is_empty() { cy + 4.0 } else { cy + 14.0 };
            let _ = write!(
                out,
                "<text x=\"{cx:.1}\" y=\"{label_y:.1}\" text-anchor=\"middle\" font-family=\"{SANS_FONT}\" font-size=\"10\" font-weight=\"500\" fill=\""
            );
            mode.write_color(ChartColorSlot::TextMuted, out);
            out.push_str("\">");
            write_xml_escaped(&truncate_label(&spec.center_label, max_c + 4), out);
            out.push_str("</text>");
        }
    }
}
