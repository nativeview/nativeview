//! Dual-mode SVG emitter for [`ChartSpec`]:
//! - [`render_standalone_svg`]: pure GitHub-safe standalone SVG (zero `<style>`, zero
//!   `<foreignObject>`, zero `<script>`, resolved palette colors).
//! - [`write_web_svg_inner`]: CSP-safe interactive Web SVG referencing `var(--nv-chart-*)`
//!   custom properties.

use core::fmt::Write as _;

use crate::axes::PlotRect;
use crate::desc::ChartKind;
use crate::geometry::compute_chart_frame;
use crate::model::ChartSpec;
use crate::palette::{ChartColorSlot, ChartPalette};
use crate::ChartSelection;

mod bands;
mod cartesian;
mod grid;
mod pie;

use cartesian::{emit_bars, emit_composed, emit_lines};
use grid::{emit_heatmap, emit_treemap};
use pie::emit_pie_or_donut;

pub(super) const SANS_FONT: &str =
    "-apple-system,BlinkMacSystemFont,Segoe UI,Roboto,Helvetica Neue,sans-serif";
pub(crate) const MONO_FONT: &str = "ui-monospace,SFMono-Regular,Menlo,Consolas,monospace";

/// Interactive Web SVG emission options (selection highlight and button/ARIA semantics).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WebSvgOptions {
    /// Emit `role="button"` and `aria-pressed` on selectable elements when a `ChartEvent::Select`
    /// listener is attached.
    pub interactive: bool,
    /// Optional currently selected element highlighted with `data-selected="true"`.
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

/// Renders a pure GitHub-safe standalone SVG document.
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
        None,
        &mut out,
    );
    out
}

/// Writes an interactive CSP-safe Web `<svg>` referencing `var(--nv-chart-*)` tokens into `out`.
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
    emit_svg(spec, ColorMode::WebCssVars, title, aria_label, width, height, opts, None, out);
}

/// Writes an interactive CSP-safe Web `<svg>` with explicit interactivity, selection, and controlled
/// initial hover state.
#[allow(clippy::too_many_arguments)]
pub fn write_web_svg_inner_with_state(
    spec: &ChartSpec,
    title: &str,
    aria_label: &str,
    width: f32,
    height: f32,
    opts: WebSvgOptions,
    hovered: Option<ChartSelection>,
    out: &mut String,
) {
    emit_svg(spec, ColorMode::WebCssVars, title, aria_label, width, height, opts, hovered, out);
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
    hovered: Option<ChartSelection>,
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

    let _ = write!(out, "<rect width=\"{w:.1}\" height=\"{h:.1}\" rx=\"6\" fill=\"");
    mode.write_color(ChartColorSlot::Bg, out);
    out.push_str("\"/>");

    if let Some(ly) = frame.legend_y {
        emit_legend(spec, mode, plot.x, ly, out);
    }

    match spec.kind {
        ChartKind::Bar | ChartKind::StackedBar => emit_bars(spec, mode, plot, opts, hovered, out),
        ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => {
            emit_lines(spec, mode, plot, opts, hovered, out)
        }
        ChartKind::Composed => emit_composed(spec, mode, plot, opts, hovered, out),
        ChartKind::Pie | ChartKind::Donut => emit_pie_or_donut(spec, mode, plot, opts, hovered, out),
        ChartKind::Treemap => emit_treemap(spec, mode, plot, opts, hovered, out),
        ChartKind::Heatmap => emit_heatmap(spec, mode, plot, opts, hovered, out),
    }

    out.push_str("</svg>");
}

fn emit_legend(spec: &ChartSpec, mode: ColorMode<'_>, start_x: f32, y: f32, out: &mut String) {
    let mut cx = start_x;
    if spec.kind.is_polar() {
        if let Some(first) = spec.series.first() {
            for (i, pt) in first.points.iter().enumerate() {
                if pt.label.is_empty() { continue; }
                let slot = pt.color_slot.unwrap_or_else(|| ChartColorSlot::series(i));
                let _ = write!(out, "<rect x=\"{cx:.1}\" y=\"{:.1}\" width=\"8\" height=\"8\" rx=\"2\" fill=\"", y - 7.0);
                mode.write_color(slot, out);
                out.push_str("\"/>");
                cx += 12.0;
                let _ = write!(out, "<text x=\"{cx:.1}\" y=\"{y:.1}\" font-family=\"{SANS_FONT}\" font-size=\"11\" fill=\"");
                mode.write_color(ChartColorSlot::TextMuted, out);
                out.push_str("\">");
                write_xml_escaped(&pt.label, out);
                out.push_str("</text>");
                cx += (pt.label.chars().count() as f32 * 6.4).max(24.0) + 14.0;
            }
        }
        return;
    }
    for s in &spec.series {
        if s.name.is_empty() { continue; }
        let _ = write!(out, "<rect x=\"{cx:.1}\" y=\"{:.1}\" width=\"8\" height=\"8\" rx=\"2\" fill=\"", y - 7.0);
        mode.write_color(s.color_slot, out);
        out.push_str("\"/>");
        cx += 12.0;
        let _ = write!(out, "<text x=\"{cx:.1}\" y=\"{y:.1}\" font-family=\"{SANS_FONT}\" font-size=\"11\" fill=\"");
        mode.write_color(ChartColorSlot::TextMuted, out);
        out.push_str("\">");
        write_xml_escaped(&s.name, out);
        out.push_str("</text>");
        cx += (s.name.chars().count() as f32 * 6.4).max(24.0) + 14.0;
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
    if !spec.y2_title.is_empty() && spec.has_secondary_y_axis() {
        let cy = plot.y + plot.h * 0.5;
        let rx = plot.right() + 52.0;
        let _ = write!(
            out,
            "<text x=\"{rx:.1}\" y=\"{cy:.1}\" text-anchor=\"middle\" transform=\"rotate(90 {rx:.1} {cy:.1})\" font-family=\"{SANS_FONT}\" font-size=\"11\" font-weight=\"500\" fill=\""
        );
        mode.write_color(ChartColorSlot::TextMuted, out);
        out.push_str("\">");
        write_xml_escaped(&spec.y2_title, out);
        out.push_str("</text>");
    }
}
