//! Static SVG icon markup → [`SvgPicture`] ([`SvgPicture::from_markup`]).
//!
//! Accepts the subset icon sets (Lucide, Heroicons, Feather, Tabler, Material) are written in:
//! `<svg viewBox>` with `<g>`, `<path>`, `<rect>` (incl. `rx`/`ry`), `<circle>`, `<ellipse>`,
//! `<line>`, `<polyline>`, `<polygon>`; inherited `fill`, `stroke`, `stroke-width`, `fill-rule`,
//! `fill-opacity`, `stroke-opacity`, `color` / `currentColor`, `transform`, and the same
//! properties in `style="..."`. Anything that would render differently than written (gradients,
//! `opacity`, dashes, clip paths, masks, text, images, `<use>`, non-round caps/joins, non-`meet`
//! aspect ratios) is an error, never a silent approximation. Metadata (`<title>`, `<desc>`,
//! `<metadata>`, unreferenced `<defs>`) and foreign-namespace attributes are skipped.
//!
//! `currentColor` resolves against the inherited `color` (opaque black by default); a node
//! `tint` then recolors every paint, which is how a theme-driven icon is drawn.

mod values;

use std::fmt;

use roxmltree::{Document, Node, ParsingOptions};

use self::values::{color, invalid, length, number_list, opacity, paint, transform, Affine, Paint};
use crate::arc::{push_arc, push_ellipse};
use crate::{
    parse_svg_path_data, ColorRgba, FillRule, SvgPicture, VectorPathCmd, VectorShape, MAX_SVG_CMDS,
    MAX_SVG_SHAPES,
};

/// Maximum accepted markup size (bounds adversarial inputs before XML parsing).
pub const MAX_SVG_MARKUP_BYTES: usize = 1 << 20;
/// Maximum XML node count and element nesting depth.
const MAX_XML_NODES: u32 = 1 << 16;
const MAX_DEPTH: usize = 64;
const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// Why [`SvgPicture::from_markup`] rejected a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SvgMarkupError {
    /// Input, node count, nesting, shape, or command caps exceeded.
    TooLarge,
    /// Not well-formed XML (or contains a DTD).
    Xml(String),
    /// The root element is not an SVG `<svg>`.
    NotSvg,
    /// Neither `viewBox` nor numeric `width`/`height` give the picture's coordinate box.
    MissingViewBox,
    /// An element outside the static icon subset.
    UnsupportedElement(String),
    /// An attribute or style property that would render differently than written.
    UnsupportedAttribute { element: String, attribute: String },
    /// A supported attribute with a malformed or unsupported value.
    InvalidValue { attribute: String, value: String },
}

impl fmt::Display for SvgMarkupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("SVG markup exceeds the size, nesting, or shape caps"),
            Self::Xml(e) => write!(f, "malformed SVG markup: {e}"),
            Self::NotSvg => f.write_str("root element is not <svg>"),
            Self::MissingViewBox => f.write_str("<svg> needs a viewBox (or numeric width and height)"),
            Self::UnsupportedElement(e) => write!(f, "unsupported SVG element <{e}>"),
            Self::UnsupportedAttribute { element, attribute } => {
                write!(f, "unsupported attribute `{attribute}` on <{element}>")
            }
            Self::InvalidValue { attribute, value } => write!(f, "invalid `{attribute}` value {value:?}"),
        }
    }
}

impl std::error::Error for SvgMarkupError {}

impl SvgPicture {
    /// Parses static SVG icon markup (see the [module docs](self) for the accepted subset), e.g.
    /// an icon file embedded with `include_str!` and parsed once into a `LazyLock`.
    pub fn from_markup(markup: &str) -> Result<Self, SvgMarkupError> {
        if markup.len() > MAX_SVG_MARKUP_BYTES {
            return Err(SvgMarkupError::TooLarge);
        }
        let options = ParsingOptions { allow_dtd: false, nodes_limit: MAX_XML_NODES };
        let doc = Document::parse_with_options(markup, options).map_err(|e| match e {
            roxmltree::Error::NodesLimitReached => SvgMarkupError::TooLarge,
            e => SvgMarkupError::Xml(e.to_string()),
        })?;
        let root = doc.root_element();
        if !is_svg(root, "svg") {
            return Err(SvgMarkupError::NotSvg);
        }
        let view_box = view_box(root)?;
        let mut builder = Builder { shapes: Vec::new(), cmds: 0 };
        builder.element_children(root, &Style::ROOT.inherit(root)?, 0)?;
        Ok(Self::new(view_box, builder.shapes))
    }
}

fn is_svg(n: Node<'_, '_>, name: &str) -> bool {
    n.tag_name().name() == name && matches!(n.tag_name().namespace(), None | Some(SVG_NS))
}

fn view_box(root: Node<'_, '_>) -> Result<(f32, f32, f32, f32), SvgMarkupError> {
    if let Some(v) = root.attribute("viewBox") {
        return match number_list("viewBox", v)?.as_slice() {
            &[x, y, w, h] if w > 0.0 && h > 0.0 => Ok((x, y, w, h)),
            _ => Err(invalid("viewBox", v)),
        };
    }
    let dim = |name| root.attribute(name).map(|v| length(name, v)).transpose();
    match (dim("width")?, dim("height")?) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Ok((0.0, 0.0, w, h)),
        _ => Err(SvgMarkupError::MissingViewBox),
    }
}

/// Inherited presentation state (SVG defaults at the root).
#[derive(Debug, Clone, Copy)]
struct Style {
    fill: Paint,
    stroke: Paint,
    stroke_width: f32,
    fill_rule: FillRule,
    fill_opacity: f32,
    stroke_opacity: f32,
    color: ColorRgba,
    transform: Affine,
    hidden: bool,
}

impl Style {
    const ROOT: Self = Self {
        fill: Paint::Color(ColorRgba::BLACK),
        stroke: Paint::None,
        stroke_width: 1.0,
        fill_rule: FillRule::NonZero,
        fill_opacity: 1.0,
        stroke_opacity: 1.0,
        color: ColorRgba::BLACK,
        transform: Affine::IDENTITY,
        hidden: false,
    };

    /// This element's style: the parent's, overridden by its attributes, then its `style=""`.
    fn inherit(&self, n: Node<'_, '_>) -> Result<Self, SvgMarkupError> {
        let mut s = *self;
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

    fn apply(&mut self, n: Node<'_, '_>, name: &str, value: &str, in_css: bool) -> Result<(), SvgMarkupError> {
        match name {
            "fill" => self.fill = paint(name, value)?,
            "stroke" => self.stroke = paint(name, value)?,
            "stroke-width" => self.stroke_width = length(name, value)?.max(0.0),
            "fill-rule" => {
                self.fill_rule = match value.trim() {
                    "nonzero" => FillRule::NonZero,
                    "evenodd" => FillRule::EvenOdd,
                    _ => return Err(invalid(name, value)),
                }
            }
            "fill-opacity" => self.fill_opacity = opacity(name, value)?,
            "stroke-opacity" => self.stroke_opacity = opacity(name, value)?,
            "color" => self.color = color(value).ok_or_else(|| invalid(name, value))?,
            "transform" if !in_css => self.transform = self.transform.then(transform(name, value)?),
            // Every native renderer strokes with round caps and joins.
            "stroke-linecap" | "stroke-linejoin" if value.trim() == "round" => {}
            "display" if value.trim() == "none" => self.hidden = true,
            "display" if value.trim() == "inline" => {}
            "preserveAspectRatio" if !in_css && matches!(value.trim(), "xMidYMid" | "xMidYMid meet") => {}
            // Geometry, identity, accessibility, and hint attributes that never change paint.
            "d" | "x" | "y" | "width" | "height" | "rx" | "ry" | "cx" | "cy" | "r" | "x1" | "y1" | "x2"
            | "y2" | "points" | "viewBox" | "version" | "id" | "class" | "style" | "role"
            | "focusable" | "stroke-miterlimit" | "shape-rendering" | "clip-rule"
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

    fn resolve(&self, p: Paint, opacity: f32) -> Option<ColorRgba> {
        let c = match p {
            Paint::None => return None,
            Paint::CurrentColor => self.color,
            Paint::Color(c) => c,
        };
        Some(ColorRgba { a: (f32::from(c.a) * opacity).round() as u8, ..c })
    }
}

struct Builder {
    shapes: Vec<VectorShape>,
    cmds: usize,
}

impl Builder {
    fn element_children(&mut self, parent: Node<'_, '_>, style: &Style, depth: usize) -> Result<(), SvgMarkupError> {
        if depth > MAX_DEPTH {
            return Err(SvgMarkupError::TooLarge);
        }
        for child in parent.children().filter(Node::is_element) {
            let name = child.tag_name().name();
            if !matches!(child.tag_name().namespace(), None | Some(SVG_NS)) {
                continue; // editor metadata (`sodipodi:namedview`, ...)
            }
            match name {
                "title" | "desc" | "metadata" | "defs" => continue,
                "g" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => {}
                _ => return Err(SvgMarkupError::UnsupportedElement(name.to_owned())),
            }
            let s = style.inherit(child)?;
            if s.hidden {
                continue;
            }
            if name == "g" {
                self.element_children(child, &s, depth + 1)?;
            } else {
                self.shape(child, name, &s)?;
            }
        }
        Ok(())
    }

    fn shape(&mut self, n: Node<'_, '_>, name: &str, s: &Style) -> Result<(), SvgMarkupError> {
        let num = |attr: &str| n.attribute(attr).map(|v| length(attr, v)).transpose();
        let num0 = |attr: &str| num(attr).map(|v| v.unwrap_or(0.0));
        let mut path = Vec::new();
        match name {
            "path" => path = n.attribute("d").map(parse_svg_path_data).unwrap_or_default(),
            "rect" => {
                let (x, y) = (num0("x")?, num0("y")?);
                let (w, h) = (num0("width")?, num0("height")?);
                if w > 0.0 && h > 0.0 {
                    let (rx, ry) = match (num("rx")?, num("ry")?) {
                        (None, None) => (0.0, 0.0),
                        (Some(r), None) | (None, Some(r)) => (r, r),
                        (Some(rx), Some(ry)) => (rx, ry),
                    };
                    push_rect(&mut path, x, y, w, h, rx.clamp(0.0, w * 0.5), ry.clamp(0.0, h * 0.5));
                }
            }
            "circle" => {
                let r = num0("r")?;
                if r > 0.0 {
                    push_ellipse(&mut path, num0("cx")?, num0("cy")?, r, r);
                }
            }
            "ellipse" => {
                let (rx, ry) = (num0("rx")?, num0("ry")?);
                if rx > 0.0 && ry > 0.0 {
                    push_ellipse(&mut path, num0("cx")?, num0("cy")?, rx, ry);
                }
            }
            "line" => {
                path.push(VectorPathCmd::MoveTo(num0("x1")?, num0("y1")?));
                path.push(VectorPathCmd::LineTo(num0("x2")?, num0("y2")?));
            }
            _ => {
                let points = n.attribute("points").map(|v| number_list("points", v)).transpose()?;
                for (i, &[x, y]) in points.unwrap_or_default().as_chunks::<2>().0.iter().enumerate() {
                    path.push(if i == 0 { VectorPathCmd::MoveTo(x, y) } else { VectorPathCmd::LineTo(x, y) });
                }
                if name == "polygon" && !path.is_empty() {
                    path.push(VectorPathCmd::Close);
                }
            }
        }
        // A `<line>` encloses no area: SVG never fills it.
        let fill = if name == "line" { None } else { s.resolve(s.fill, s.fill_opacity) };
        let stroke = s.resolve(s.stroke, s.stroke_opacity).filter(|_| s.stroke_width > 0.0);
        if path.is_empty() || (fill.is_none() && stroke.is_none()) {
            return Ok(());
        }
        if s.transform != Affine::IDENTITY {
            transform_path(&mut path, s.transform);
        }
        self.cmds += path.len();
        if self.shapes.len() >= MAX_SVG_SHAPES || self.cmds > MAX_SVG_CMDS {
            return Err(SvgMarkupError::TooLarge);
        }
        self.shapes.push(VectorShape {
            path: path.into(),
            fill,
            stroke,
            stroke_width: if stroke.is_some() { s.stroke_width * s.transform.stroke_scale() } else { 0.0 },
            fill_rule: s.fill_rule,
        });
        Ok(())
    }
}

/// Rectangle outline, clockwise from the top edge; rounded corners are quarter arcs.
fn push_rect(out: &mut Vec<VectorPathCmd>, x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32) {
    let (r, b) = (x + w, y + h);
    if rx <= 0.0 || ry <= 0.0 {
        out.extend([
            VectorPathCmd::MoveTo(x, y),
            VectorPathCmd::LineTo(r, y),
            VectorPathCmd::LineTo(r, b),
            VectorPathCmd::LineTo(x, b),
            VectorPathCmd::Close,
        ]);
        return;
    }
    let corner = |out: &mut Vec<VectorPathCmd>, from, to| push_arc(out, from, (rx, ry), 0.0, false, true, to);
    out.push(VectorPathCmd::MoveTo(x + rx, y));
    out.push(VectorPathCmd::LineTo(r - rx, y));
    corner(out, (r - rx, y), (r, y + ry));
    out.push(VectorPathCmd::LineTo(r, b - ry));
    corner(out, (r, b - ry), (r - rx, b));
    out.push(VectorPathCmd::LineTo(x + rx, b));
    corner(out, (x + rx, b), (x, b - ry));
    out.push(VectorPathCmd::LineTo(x, y + ry));
    corner(out, (x, y + ry), (x + rx, y));
    out.push(VectorPathCmd::Close);
}

/// Every command is affine-invariant (lines, Béziers), so transforming control points is exact.
fn transform_path(path: &mut [VectorPathCmd], m: Affine) {
    for cmd in path {
        *cmd = match *cmd {
            VectorPathCmd::MoveTo(x, y) => {
                let (x, y) = m.apply(x, y);
                VectorPathCmd::MoveTo(x, y)
            }
            VectorPathCmd::LineTo(x, y) => {
                let (x, y) = m.apply(x, y);
                VectorPathCmd::LineTo(x, y)
            }
            VectorPathCmd::QuadTo(cx, cy, x, y) => {
                let ((cx, cy), (x, y)) = (m.apply(cx, cy), m.apply(x, y));
                VectorPathCmd::QuadTo(cx, cy, x, y)
            }
            VectorPathCmd::CubicTo(ax, ay, bx, by, x, y) => {
                let ((ax, ay), (bx, by), (x, y)) = (m.apply(ax, ay), m.apply(bx, by), m.apply(x, y));
                VectorPathCmd::CubicTo(ax, ay, bx, by, x, y)
            }
            VectorPathCmd::Close => VectorPathCmd::Close,
        };
    }
}
