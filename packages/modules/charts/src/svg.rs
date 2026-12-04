//! Dual-mode SVG emitter for [`ChartSpec`]:
//! - [`render_standalone_svg`]: pure GitHub-safe standalone SVG (zero `<style>`, zero
//!   `<foreignObject>`, zero `<script>`, resolved palette colors, inline system sans/mono fonts,
//!   SVG `<pattern>` hatching).
//! - [`write_web_svg_inner`]: CSP-safe interactive Web SVG referencing `var(--nve-chart-*)`
//!   custom properties (zero baked hex/rgba colors, zero `<style>`) with discrete hover/focus
//!   crosshair bands (auto-flipped in the rightmost 25% so tooltips never clip) and keyboard-focusable
//!   treemap/heatmap tiles.

use core::fmt::Write as _;

use crate::axes::{AxisLayout, PlotRect, select_x_tick_indices, truncate_label};
use crate::desc::{AXIS_Y, ChartKind};
use crate::geometry::{
    category_count, compute_bar_rects, compute_chart_frame, compute_line_series,
    compute_value_axis, line_x_at,
};
use crate::palette::{ChartColorSlot, ChartPalette};
use crate::chart_spec::ChartSpec;
use crate::svg_bands::{emit_horizontal_bar_bands, emit_interactive_bands};
use crate::svg_grid::{emit_heatmap, emit_treemap};
use crate::ChartSelection;

pub(crate) const SANS_FONT: &str =
    "-apple-system,BlinkMacSystemFont,Segoe UI,Roboto,Helvetica Neue,sans-serif";
pub(crate) const MONO_FONT: &str = "ui-monospace,SFMono-Regular,Menlo,Consolas,monospace";

/// Interactive Web SVG emission options (selection highlight and button/ARIA semantics).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WebSvgOptions {
    /// Emit `role="button"` and `aria-pressed` on selectable tiles/cells when a `ChartEvent::Select`
    /// listener is attached.
    pub interactive: bool,
    /// Optional currently selected tile/cell highlighted with `data-selected="true"`.
    pub selected: Option<ChartSelection>,
}

#[derive(Clone, Copy)]
pub(crate) enum ColorMode<'a> {
    Standalone(&'a ChartPalette),
    WebCssVars,
}

impl ColorMode<'_> {
    pub(crate) fn is_web(self) -> bool {
        matches!(self, Self::WebCssVars)
    }

    pub(crate) fn write_color(self, slot: ChartColorSlot, out: &mut String) {
        match self {
            Self::Standalone(pal) => ChartPalette::write_svg_color(pal.color(slot), out),
            Self::WebCssVars => out.push_str(slot.css_var()),
        }
    }
}

/// Escapes XML special characters for text nodes and double-quoted attributes.
pub fn write_xml_escaped(s: &str, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

/// Renders a pure GitHub-safe standalone SVG document (zero `<style>`, zero `<foreignObject>`,
/// zero `<script>`, resolved palette colors).
pub fn render_standalone_svg(
    spec: &ChartSpec,
    palette: &ChartPalette,
    width: f32,
    height: f32,
) -> String {
    let mut out = String::with_capacity(4096);
    emit_svg(
        spec,
        ColorMode::Standalone(palette),
        "",
        "",
        width,
        height,
        WebSvgOptions::default(),
        &mut out,
    );
    out
}

/// Writes an interactive CSP-safe Web `<svg>` referencing `var(--nve-chart-*)` tokens into `out`.
pub fn write_web_svg_inner(
    spec: &ChartSpec,
    title: &str,
    aria_label: &str,
    width: f32,
    height: f32,
    out: &mut String,
) {
    write_web_svg_inner_with_options(
        spec,
        title,
        aria_label,
        width,
        height,
        WebSvgOptions::default(),
        out,
    );
}

/// Writes an interactive CSP-safe Web `<svg>` with explicit interactivity & selection state.
pub fn write_web_svg_inner_with_options(
    spec: &ChartSpec,
    title: &str,
    aria_label: &str,
    width: f32,
    height: f32,
    opts: WebSvgOptions,
    out: &mut String,
) {
    emit_svg(spec, ColorMode::WebCssVars, title, aria_label, width, height, opts, out);
}

#[allow(clippy::too_many_arguments)]
fn emit_svg(
    spec: &ChartSpec,
    mode: ColorMode<'_>,
    title: &str,
    aria_label: &str,
    width: f32,
    height: f32,
    opts: WebSvgOptions,
    out: &mut String,
) {
    let frame = compute_chart_frame(spec, width, height);
    let (w, h) = (frame.width, frame.height);
    let plot = frame.plot;

    if mode.is_web() {
        let role = if spec.kind == ChartKind::Sparkline { "img" } else { "group" };
        let _ = write!(
            out,
            "<svg viewBox=\"0 0 {w:.0} {h:.0}\" width=\"100%\" height=\"100%\" role=\"{role}\" preserveAspectRatio=\"xMidYMid meet\""
        );
        if !aria_label.is_empty() {
            out.push_str(" aria-label=\"");
            write_xml_escaped(aria_label, out);
            out.push('"');
        }
        out.push('>');
    } else {
        let _ = write!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w:.0} {h:.0}\" width=\"{w:.0}\" height=\"{h:.0}\" role=\"img\">"
        );
    }

    if !title.is_empty() {
        out.push_str("<title>");
        write_xml_escaped(title, out);
        out.push_str("</title>");
    }
    if !aria_label.is_empty() && aria_label != title {
        out.push_str("<desc>");
        write_xml_escaped(aria_label, out);
        out.push_str("</desc>");
    }

    // Background fill
    let _ = write!(out, "<rect width=\"{w:.1}\" height=\"{h:.1}\" rx=\"6\" fill=\"");
    mode.write_color(ChartColorSlot::Bg, out);
    out.push_str("\"/>");

    if let Some(ly) = frame.legend_y {
        emit_legend(spec, mode, plot.x, ly, out);
    }

    match spec.kind {
        ChartKind::Bar | ChartKind::StackedBar => emit_bars(spec, mode, plot, out),
        ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => {
            emit_lines(spec, mode, plot, out)
        }
        ChartKind::Treemap => emit_treemap(spec, mode, plot, opts, out),
        ChartKind::Heatmap => emit_heatmap(spec, mode, plot, opts, out),
    }

    out.push_str("</svg>");
}

fn emit_legend(spec: &ChartSpec, mode: ColorMode<'_>, start_x: f32, y: f32, out: &mut String) {
    let mut cx = start_x;
    for s in &spec.series {
        if s.name.is_empty() {
            continue;
        }
        let _ = write!(out, "<rect x=\"{cx:.1}\" y=\"{:.1}\" width=\"8\" height=\"8\" rx=\"2\" fill=\"", y - 7.0);
        mode.write_color(s.color_slot, out);
        out.push_str("\"/>");
        cx += 12.0;
        let _ = write!(
            out,
            "<text x=\"{cx:.1}\" y=\"{y:.1}\" font-family=\"{SANS_FONT}\" font-size=\"11\" fill=\""
        );
        mode.write_color(ChartColorSlot::TextMuted, out);
        out.push_str("\">");
        write_xml_escaped(&s.name, out);
        out.push_str("</text>");
        cx += (s.name.chars().count() as f32 * 6.4).max(24.0) + 14.0;
    }
}

fn emit_cartesian_grid_and_axes(
    spec: &ChartSpec,
    mode: ColorMode<'_>,
    plot: PlotRect,
    axis: &AxisLayout,
    is_bar: bool,
    out: &mut String,
) {
    if spec.horizontal && is_bar {
        for tick in &axis.ticks {
            let x = plot.x + tick.position * plot.w;
            if spec.show_grid {
                let _ = write!(
                    out,
                    "<line x1=\"{x:.1}\" y1=\"{:.1}\" x2=\"{x:.1}\" y2=\"{:.1}\" stroke=\"",
                    plot.y,
                    plot.bottom()
                );
                mode.write_color(ChartColorSlot::Grid, out);
                out.push_str("\" stroke-width=\"1\"/>");
            }
            if spec.show_axes {
                let _ = write!(
                    out,
                    "<text x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"",
                    plot.bottom() + 14.0
                );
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
                let _ = write!(
                    out,
                    "<text x=\"{:.1}\" y=\"{cy:.1}\" text-anchor=\"end\" font-family=\"{SANS_FONT}\" font-size=\"11\" fill=\"",
                    plot.x - 8.0
                );
                mode.write_color(ChartColorSlot::TextMuted, out);
                out.push_str("\">");
                write_xml_escaped(&short, out);
                out.push_str("</text>");
            }
            emit_axis_titles(spec, mode, plot, out);
        }
        return;
    }

    // Vertical Y-axis gridlines & explicit tick labels.
    for tick in &axis.ticks {
        let y = plot.bottom() - tick.position * plot.h;
        if spec.show_grid {
            let _ = write!(
                out,
                "<line x1=\"{:.1}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{y:.1}\" stroke=\"",
                plot.x,
                plot.right()
            );
            mode.write_color(ChartColorSlot::Grid, out);
            out.push_str("\" stroke-width=\"1\"/>");
        }
        if spec.show_axes {
            let _ = write!(
                out,
                "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"",
                plot.x - 8.0,
                y + 3.5
            );
            mode.write_color(ChartColorSlot::TextMuted, out);
            out.push_str("\">");
            write_xml_escaped(&tick.label, out);
            out.push_str("</text>");
        }
    }

    if spec.show_axes {
        let _ = write!(
            out,
            "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"",
            plot.x,
            plot.bottom(),
            plot.right(),
            plot.bottom()
        );
        mode.write_color(ChartColorSlot::Axis, out);
        out.push_str("\" stroke-width=\"1\"/>");

        let cats = category_count(spec);
        let idxs = select_x_tick_indices(cats, plot.w, 64.0);
        for i in idxs {
            let lbl = spec.x_labels.get(i).map(String::as_str).unwrap_or("");
            if lbl.is_empty() {
                continue;
            }
            let x = if is_bar {
                plot.x + (i as f32 + 0.5) * (plot.w / cats.max(1) as f32)
            } else {
                line_x_at(i, cats, plot)
            };
            let anchor = if !is_bar && cats > 1 && i == 0 {
                "start"
            } else if !is_bar && cats > 1 && i + 1 == cats {
                "end"
            } else {
                "middle"
            };
            let _ = write!(
                out,
                "<text x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"{anchor}\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"",
                plot.bottom() + 15.0
            );
            mode.write_color(ChartColorSlot::TextMuted, out);
            out.push_str("\">");
            write_xml_escaped(lbl, out);
            out.push_str("</text>");
        }
        emit_axis_titles(spec, mode, plot, out);
    }
}

pub(crate) fn emit_axis_titles(
    spec: &ChartSpec,
    mode: ColorMode<'_>,
    plot: PlotRect,
    out: &mut String,
) {
    if !spec.x_title.is_empty() {
        let _ = write!(
            out,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"{SANS_FONT}\" font-size=\"11\" font-weight=\"500\" fill=\"",
            plot.x + plot.w * 0.5,
            plot.bottom() + 31.0
        );
        mode.write_color(ChartColorSlot::TextMuted, out);
        out.push_str("\">");
        write_xml_escaped(&spec.x_title, out);
        out.push_str("</text>");
    }
    if !spec.y_title.is_empty() {
        let cy = plot.y + plot.h * 0.5;
        let _ = write!(
            out,
            "<text x=\"13.0\" y=\"{cy:.1}\" text-anchor=\"middle\" transform=\"rotate(-90 13.0 {cy:.1})\" font-family=\"{SANS_FONT}\" font-size=\"11\" font-weight=\"500\" fill=\""
        );
        mode.write_color(ChartColorSlot::TextMuted, out);
        out.push_str("\">");
        write_xml_escaped(&spec.y_title, out);
        out.push_str("</text>");
    }
}

fn emit_reference_lines(
    spec: &ChartSpec,
    mode: ColorMode<'_>,
    plot: PlotRect,
    axis: &AxisLayout,
    out: &mut String,
) {
    for r in &spec.reference_lines {
        if r.axis != AXIS_Y || !r.value.is_finite() {
            continue;
        }
        let dash = if r.dashed { " stroke-dasharray=\"5 4\"" } else { "" };
        if spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar) {
            let x = plot.x + axis.map(r.value) * plot.w;
            let _ = write!(
                out,
                "<line x1=\"{x:.1}\" y1=\"{:.1}\" x2=\"{x:.1}\" y2=\"{:.1}\" stroke=\"",
                plot.y,
                plot.bottom()
            );
            mode.write_color(r.color_slot, out);
            let _ = write!(out, "\" stroke-width=\"1.5\"{dash}/>");
            if !r.label.is_empty() {
                let _ = write!(
                    out,
                    "<text x=\"{:.1}\" y=\"{:.1}\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"",
                    (x + 4.0).min(plot.right() - 40.0),
                    plot.y + 11.0
                );
                mode.write_color(r.color_slot, out);
                out.push_str("\">");
                write_xml_escaped(&r.label, out);
                out.push_str("</text>");
            }
        } else {
            let y = plot.bottom() - axis.map(r.value) * plot.h;
            let _ = write!(
                out,
                "<line x1=\"{:.1}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{y:.1}\" stroke=\"",
                plot.x,
                plot.right()
            );
            mode.write_color(r.color_slot, out);
            let _ = write!(out, "\" stroke-width=\"1.5\"{dash}/>");
            if !r.label.is_empty() {
                let _ = write!(
                    out,
                    "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"",
                    plot.right() - 4.0,
                    (y - 4.0).max(plot.y + 10.0)
                );
                mode.write_color(r.color_slot, out);
                out.push_str("\">");
                write_xml_escaped(&r.label, out);
                out.push_str("</text>");
            }
        }
    }
}

fn emit_bars(spec: &ChartSpec, mode: ColorMode<'_>, plot: PlotRect, out: &mut String) {
    let axis = compute_value_axis(spec, 5);
    emit_cartesian_grid_and_axes(spec, mode, plot, &axis, true, out);
    let bars = compute_bar_rects(spec, plot, &axis);
    for b in &bars {
        let rx = b.w.min(b.h).min(3.0);
        let _ = write!(
            out,
            "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"{rx:.1}\" fill=\"",
            b.x, b.y, b.w, b.h
        );
        mode.write_color(b.color_slot, out);
        out.push_str("\"/>");
    }
    emit_reference_lines(spec, mode, plot, &axis, out);
    if mode.is_web() {
        if spec.horizontal {
            emit_horizontal_bar_bands(spec, plot, out);
        } else {
            emit_interactive_bands(spec, plot, true, out);
        }
    }
}

fn emit_lines(spec: &ChartSpec, mode: ColorMode<'_>, plot: PlotRect, out: &mut String) {
    let axis = compute_value_axis(spec, 5);
    if spec.kind != ChartKind::Sparkline {
        emit_cartesian_grid_and_axes(spec, mode, plot, &axis, false, out);
    }
    let polylines = compute_line_series(spec, plot, &axis);
    let stroke_w = if spec.kind == ChartKind::Sparkline { 1.75 } else { 2.0 };

    for (s, pts) in spec.series.iter().zip(&polylines) {
        if pts.is_empty() {
            continue;
        }
        let fill_area = spec.kind == ChartKind::Area || s.area_fill;
        if fill_area && pts.len() >= 2 {
            out.push_str("<path d=\"");
            let _ = write!(out, "M{:.1},{:.1}", pts[0].0, plot.bottom());
            for &(x, y) in pts {
                let _ = write!(out, " L{x:.1},{y:.1}");
            }
            let _ = write!(out, " L{:.1},{:.1} Z\" fill=\"", pts[pts.len() - 1].0, plot.bottom());
            mode.write_color(s.color_slot, out);
            out.push_str("\" fill-opacity=\"0.16\"/>");
        }
        if pts.len() >= 2 {
            out.push_str("<polyline fill=\"none\" stroke=\"");
            mode.write_color(s.color_slot, out);
            let dash = if s.dashed { " stroke-dasharray=\"5 3\"" } else { "" };
            let _ = write!(
                out,
                "\" stroke-width=\"{stroke_w:.2}\" stroke-linejoin=\"round\" stroke-linecap=\"round\"{dash} points=\""
            );
            for (i, &(x, y)) in pts.iter().enumerate() {
                if i > 0 { out.push(' '); }
                let _ = write!(out, "{x:.1},{y:.1}");
            }
            out.push_str("\"/>");
        } else {
            let (x, y) = pts[0];
            let _ = write!(out, "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"3\" fill=\"");
            mode.write_color(s.color_slot, out);
            out.push_str("\"/>");
        }
    }
    if spec.kind != ChartKind::Sparkline {
        emit_reference_lines(spec, mode, plot, &axis, out);
        if mode.is_web() {
            emit_interactive_bands(spec, plot, false, out);
        }
    }
}

