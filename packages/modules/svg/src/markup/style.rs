//! Inherited SVG presentation cascade (`Style`) for static markup parsing.

use roxmltree::Node;

use super::values::{
    color, dash_array, invalid, length, non_negative_length, opacity, optional_url_ref, paint,
    transform, PaintValue,
};
use super::SvgMarkupError;
use crate::gradient::Affine2D;
use crate::{ColorRgba, FillRule, Paint, StrokeCap, StrokeJoin};

/// Inherited presentation state (SVG defaults at the root) plus current-element non-inherited
/// compositing properties (`opacity`, `clip_path`, `filter`).
#[derive(Debug, Clone, Copy)]
pub(super) struct Style<'a> {
    pub(super) fill: PaintValue<'a>,
    pub(super) stroke: PaintValue<'a>,
    pub(super) stroke_width: f32,
    pub(super) fill_rule: FillRule,
    pub(super) fill_opacity: f32,
    pub(super) stroke_opacity: f32,
    /// Current element's own `opacity` (`1.0` when unset; not inherited because `<g opacity>`
    /// emits an isolated `Layer`).
    pub(super) opacity: f32,
    /// The `color` an element of the document sets; `None` inherits the node tint.
    pub(super) color: Option<ColorRgba>,
    pub(super) transform: Affine2D,
    pub(super) hidden: bool,
    pub(super) stroke_cap: StrokeCap,
    pub(super) stroke_join: StrokeJoin,
    pub(super) unsupported_join: bool,
    pub(super) stroke_dasharray: Option<&'a str>,
    pub(super) stroke_dashoffset: f32,
    pub(super) clip_path: Option<&'a str>,
    pub(super) filter: Option<&'a str>,
}

impl<'a> Style<'a> {
    pub(super) const ROOT: Self = Self {
        fill: PaintValue::Color(ColorRgba::BLACK),
        stroke: PaintValue::None,
        stroke_width: 1.0,
        fill_rule: FillRule::NonZero,
        fill_opacity: 1.0,
        stroke_opacity: 1.0,
        opacity: 1.0,
        color: None,
        transform: Affine2D::IDENTITY,
        hidden: false,
        stroke_cap: StrokeCap::Butt,
        stroke_join: StrokeJoin::Miter,
        unsupported_join: false,
        stroke_dasharray: None,
        stroke_dashoffset: 0.0,
        clip_path: None,
        filter: None,
    };

    /// This element's style: parent's inherited properties, reset non-inherited wrappers,
    /// overridden by attributes then `style=""`.
    pub(super) fn inherit(&self, n: Node<'a, 'a>) -> Result<Self, SvgMarkupError> {
        let mut s = *self;
        s.opacity = 1.0;
        s.clip_path = None;
        s.filter = None;
        for attr in n.attributes() {
            if attr.namespace().is_none() {
                s.apply(n, attr.name(), attr.value(), false)?;
            }
        }
        if let Some(css) = n.attribute("style") {
            for decl in css.split(';') {
                let Some((prop, value)) = decl.split_once(':') else {
                    if decl.trim().is_empty() {
                        continue;
                    }
                    return Err(invalid("style", css));
                };
                s.apply(n, prop.trim(), value.trim(), true)?;
            }
        }
        Ok(s)
    }

    fn apply(
        &mut self,
        n: Node<'a, 'a>,
        name: &str,
        value: &'a str,
        in_css: bool,
    ) -> Result<(), SvgMarkupError> {
        const INHERITED: [&str; 11] = [
            "fill",
            "stroke",
            "stroke-width",
            "stroke-linecap",
            "stroke-linejoin",
            "stroke-dasharray",
            "stroke-dashoffset",
            "fill-rule",
            "fill-opacity",
            "stroke-opacity",
            "color",
        ];
        let v = value.trim();
        if INHERITED.contains(&name)
            && (v == "inherit" || (name == "color" && v.eq_ignore_ascii_case("currentColor")))
        {
            return Ok(());
        }
        match name {
            "fill" => self.fill = paint(name, value)?,
            "stroke" => self.stroke = paint(name, value)?,
            "stroke-width" => self.stroke_width = non_negative_length(name, value)?,
            "stroke-linecap" => {
                self.stroke_cap = match v {
                    "round" => StrokeCap::Round,
                    "butt" => StrokeCap::Butt,
                    "square" => StrokeCap::Square,
                    _ => return Err(invalid(name, value)),
                }
            }
            "stroke-linejoin" => match v {
                "round" => {
                    self.stroke_join = StrokeJoin::Round;
                    self.unsupported_join = false;
                }
                "miter" => {
                    self.stroke_join = StrokeJoin::Miter;
                    self.unsupported_join = false;
                }
                "bevel" => {
                    self.stroke_join = StrokeJoin::Bevel;
                    self.unsupported_join = false;
                }
                "miter-clip" | "arcs" => self.unsupported_join = true,
                _ => return Err(invalid(name, value)),
            },
            "stroke-dasharray" => {
                let _ = dash_array(name, value)?;
                self.stroke_dasharray = if v.eq_ignore_ascii_case("none") {
                    None
                } else {
                    Some(v)
                };
            }
            "stroke-dashoffset" => self.stroke_dashoffset = length(name, value)?,
            "fill-rule" => {
                self.fill_rule = match v {
                    "nonzero" => FillRule::NonZero,
                    "evenodd" => FillRule::EvenOdd,
                    _ => return Err(invalid(name, value)),
                }
            }
            "fill-opacity" => self.fill_opacity = opacity(name, value)?,
            "stroke-opacity" => self.stroke_opacity = opacity(name, value)?,
            "opacity" => self.opacity *= opacity(name, value)?,
            "color" => self.color = Some(color(value).ok_or_else(|| invalid(name, value))?),
            "clip-path" => self.clip_path = optional_url_ref(name, value)?,
            "filter" => self.filter = optional_url_ref(name, value)?,
            "transform" if !in_css => self.transform = self.transform.mul(transform(name, value)?),
            "display" if v == "none" => self.hidden = true,
            "display" if v == "inline" => {}
            "preserveAspectRatio"
                if !in_css && matches!(v, "xMidYMid" | "xMidYMid meet") => {}
            "d" | "x" | "y" | "width" | "height" | "rx" | "ry" | "cx" | "cy" | "r" | "x1" | "y1"
            | "x2" | "y2" | "points" | "viewBox" | "version" | "id" | "class" | "style" | "role"
            | "href" | "focusable" | "stroke-miterlimit" | "shape-rendering" | "clip-rule"
                if !in_css => {}
            _ if !in_css && (name.starts_with("data-") || name.starts_with("aria-")) => {}
            _ => {
                return Err(SvgMarkupError::UnsupportedAttribute {
                    element: n.tag_name().name().to_owned(),
                    attribute: name.to_owned(),
                })
            }
        }
        Ok(())
    }

    pub(super) fn resolve_solid(&self, p: PaintValue<'a>, opacity: f32) -> Option<Paint> {
        let scaled = |a: u8| (f32::from(a) * opacity).round() as u8;
        Some(match (p, self.color) {
            (PaintValue::None, _) | (PaintValue::Url(_), _) => return None,
            (PaintValue::CurrentColor, None) => Paint::CurrentColor { alpha: scaled(255) },
            (PaintValue::CurrentColor, Some(c)) | (PaintValue::Color(c), _) => Paint::Color(
                ColorRgba {
                    a: scaled(c.a),
                    ..c
                },
            ),
        })
    }
}
