//! Self-contained, strictly XML-escaped vector SVG renderer for [`MathNode`] and [`MathBox`].

use std::fmt::Write as _;

use crate::ast::{MathDisplayMode, MathNode};
use crate::layout::{layout_math, GlyphStyle, MathBox, MathDrawItem, MathLayoutConfig};
use crate::parser::parse_math;
use crate::speech::math_to_spoken_text;
use crate::symbols::validate_color;

/// Configuration for [`render_math_svg`] and [`tex_to_svg`].
#[derive(Debug, Clone, PartialEq)]
pub struct MathSvgConfig {
    /// Base font size in logical pixels (default `18.0`).
    pub font_size: f32,
    /// Display or inline layout mode.
    pub display: MathDisplayMode,
    /// Default foreground color (validated CSS token; falls back to `"currentColor"` if invalid).
    pub color: String,
    /// Outer padding around the rendered equation in logical pixels (default `2.0`).
    pub padding: f32,
    /// Optional explicit accessible label override; defaults to spoken English when `None`.
    pub aria_label: Option<String>,
}

impl Default for MathSvgConfig {
    fn default() -> Self {
        Self {
            font_size: 18.0,
            display: MathDisplayMode::Display,
            color: "currentColor".to_owned(),
            padding: 2.0,
            aria_label: None,
        }
    }
}

/// Complete vector SVG output alongside layout metrics and spoken screen-reader text.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedMathSvg {
    /// Self-contained XML-escaped `<svg ...>...</svg>` markup.
    pub svg: String,
    /// Total SVG width including padding.
    pub width: f32,
    /// Total SVG height including padding.
    pub height: f32,
    /// Baseline offset measured downward from the top of the SVG.
    pub baseline: f32,
    /// Accessible spoken English label embedded in `aria-label` and `<title>`.
    pub spoken: String,
}

/// Renders a parsed [`MathNode`] into a self-contained, XML-escaped vector SVG.
#[must_use]
pub fn render_math_svg(node: &MathNode, config: &MathSvgConfig) -> RenderedMathSvg {
    let spoken = config
        .aria_label
        .clone()
        .unwrap_or_else(|| math_to_spoken_text(node));
    let layout = layout_math(
        node,
        &MathLayoutConfig {
            font_size: config.font_size,
            display: config.display,
        },
    );
    let pad = sanitize_padding(config.padding);
    let width = (sanitize_non_neg(layout.width) + 2.0 * pad).max(1.0);
    let height = (sanitize_non_neg(layout.height()) + 2.0 * pad).max(1.0);
    let baseline = sanitize_non_neg(layout.baseline()) + pad;

    let mut svg = String::with_capacity(256 + layout.items.len() * 96);
    render_math_box_svg_into(&layout, &spoken, config, &mut svg);

    RenderedMathSvg {
        svg,
        width,
        height,
        baseline,
        spoken,
    }
}

/// Parses `tex` and renders it directly into a [`RenderedMathSvg`].
#[must_use]
pub fn tex_to_svg(tex: &str, config: &MathSvgConfig) -> RenderedMathSvg {
    let parsed = parse_math(tex);
    render_math_svg(&parsed.ast, config)
}

/// Convenience helper returning only the XML-escaped SVG string for `tex`.
#[must_use]
pub fn math_svg_string(tex: &str, display: MathDisplayMode, font_size: f32) -> String {
    tex_to_svg(
        tex,
        &MathSvgConfig {
            font_size,
            display,
            ..MathSvgConfig::default()
        },
    )
    .svg
}

/// Emits XML-escaped SVG markup for an already laid-out [`MathBox`] into a reusable buffer `out`.
///
/// Clears `out` before writing; warm buffers with sufficient capacity perform zero heap allocations.
pub fn render_math_box_svg_into(
    layout: &MathBox,
    spoken: &str,
    config: &MathSvgConfig,
    out: &mut String,
) {
    out.clear();
    let pad = sanitize_padding(config.padding);
    let width = (sanitize_non_neg(layout.width) + 2.0 * pad).max(1.0);
    let height = (sanitize_non_neg(layout.height()) + 2.0 * pad).max(1.0);
    let default_color = safe_color(&config.color);

    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width:.2}" height="{height:.2}" viewBox="0 0 {width:.2} {height:.2}" role="img" aria-label=""#,
    );
    write_xml_escaped(out, spoken);
    out.push_str(r#""><title>"#);
    write_xml_escaped(out, spoken);
    out.push_str(r#"</title><g aria-hidden="true">"#);

    for item in &layout.items {
        match item {
            MathDrawItem::Glyph {
                x,
                y,
                text,
                font_size,
                style,
                color,
            } => {
                let fill = color.as_deref().map_or(default_color, safe_color);
                let gx = sanitize_coord(*x) + pad;
                let gy = sanitize_coord(*y) + pad;
                let fs = sanitize_non_neg(*font_size);
                let _ = write!(
                    out,
                    r#"<text x="{gx:.2}" y="{gy:.2}" font-size="{fs:.2}" font-family=""#
                );
                out.push_str(font_family_for(*style));
                out.push('"');
                if style.italic {
                    out.push_str(r#" font-style="italic""#);
                }
                if style.bold {
                    out.push_str(r#" font-weight="700""#);
                }
                out.push_str(r#" fill=""#);
                write_xml_escaped(out, fill);
                out.push_str(r#"">"#);
                write_xml_escaped(out, text);
                out.push_str("</text>");
            }
            MathDrawItem::Rule {
                x,
                y,
                width: rw,
                height: rh,
                color,
            } => {
                let fill = color.as_deref().map_or(default_color, safe_color);
                let rx = sanitize_coord(*x) + pad;
                let ry = sanitize_coord(*y) + pad;
                let rw_clean = sanitize_non_neg(*rw);
                let rh_clean = sanitize_non_neg(*rh);
                let _ = write!(
                    out,
                    r#"<rect x="{rx:.2}" y="{ry:.2}" width="{rw_clean:.2}" height="{rh_clean:.2}" fill=""#
                );
                write_xml_escaped(out, fill);
                out.push_str(r#""/>"#);
            }
            MathDrawItem::Path {
                d,
                stroke_width,
                fill,
                color,
            } => {
                let paint = color.as_deref().map_or(default_color, safe_color);
                let sw = sanitize_non_neg(*stroke_width);
                out.push_str(r#"<path d=""#);
                write_shifted_path(out, d, pad, pad);
                if *fill {
                    out.push_str(r#"" fill=""#);
                    write_xml_escaped(out, paint);
                    out.push_str(r#"" stroke="none"/>"#);
                } else {
                    out.push_str(r#"" fill="none" stroke=""#);
                    write_xml_escaped(out, paint);
                    let _ = write!(
                        out,
                        r#"" stroke-width="{sw:.2}" stroke-linecap="round" stroke-linejoin="round"/>"#
                    );
                }
            }
        }
    }

    out.push_str("</g></svg>");
}

#[inline]
fn sanitize_coord(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn sanitize_non_neg(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

fn sanitize_padding(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 64.0)
    } else {
        2.0
    }
}

fn safe_color(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("currentcolor") {
        "currentColor"
    } else if validate_color(trimmed) {
        trimmed
    } else {
        "currentColor"
    }
}

const fn font_family_for(style: GlyphStyle) -> &'static str {
    if style.monospace {
        "ui-monospace, Menlo, Consolas, monospace"
    } else if style.sans_serif {
        "system-ui, -apple-system, sans-serif"
    } else {
        "STIX Two Math, Cambria Math, Times New Roman, Georgia, serif"
    }
}

/// Strictly escapes `&`, `<`, `>`, `"`, and `'` for safe XML text and double-quoted attributes,
/// stripping characters forbidden by the XML 1.0 `Char` production.
fn write_xml_escaped(out: &mut String, input: &str) {
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            '\u{0000}'..='\u{0008}'
            | '\u{000B}'
            | '\u{000C}'
            | '\u{000E}'..='\u{001F}'
            | '\u{FFFE}'
            | '\u{FFFF}' => {}
            _ => out.push(ch),
        }
    }
}

fn write_shifted_path(out: &mut String, d: &str, dx: f32, dy: f32) {
    let mut expect_y = false;
    let mut wrote_any = false;
    for token in d.split_whitespace() {
        if matches!(token, "M" | "L" | "Q" | "C" | "Z") {
            if wrote_any {
                out.push(' ');
            }
            out.push_str(token);
            wrote_any = true;
            expect_y = false;
        } else if let Ok(val) = token.parse::<f32>() {
            if wrote_any {
                out.push(' ');
            }
            let clean = sanitize_coord(val);
            let shifted = if expect_y { clean + dy } else { clean + dx };
            let _ = write!(out, "{shifted:.2}");
            wrote_any = true;
            expect_y = !expect_y;
        }
    }
}
