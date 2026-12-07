//! Static SVG icon markup → [`SvgPicture`] ([`SvgPicture::from_markup`]).
//!
//! Accepts the subset icon sets (Lucide, Heroicons, Feather, Tabler, Material, Phosphor, Carbon,
//! Radix, Octicons, Bootstrap) are written in: `<svg viewBox>` with `<g>`, `<use href="#id">`,
//! `<path>`, `<rect>` (incl. `rx`/`ry`), `<circle>`, `<ellipse>`, `<line>`, `<polyline>`,
//! `<polygon>`; inherited `fill`, `stroke`, `stroke-width`, `stroke-linecap`
//! (`butt`/`round`/`square`), `stroke-linejoin` (`miter`/`round`/`bevel`), `fill-rule`,
//! `fill-opacity`, `stroke-opacity`, unambiguous `opacity`, `color` / `currentColor`, `transform`,
//! and the same properties in `style="..."`. Anything that would render differently than written
//! (gradients, group `opacity` over a simultaneously filled-and-stroked shape, dashes, clip paths,
//! masks, text, images, strokes under non-uniform transforms, non-`meet` aspect ratios, truncated
//! path data) is an error, never a silent approximation; every `Ok` picture is one the store
//! interns. Metadata (`<title>`, `<desc>`, `<metadata>`, unreferenced `<defs>`) and
//! foreign-namespace attributes are skipped.
//!
//! Paints follow CSS: a node `tint` is the `color` the picture inherits, so it reaches exactly the
//! `currentColor` paints whose `color` neither the element nor an ancestor sets ([`Paint::CurrentColor`],
//! opaque black untinted, keeping their `fill-opacity` / `stroke-opacity`). Fixed colors, and
//! `currentColor` under an authored `color`, are fixed [`Paint::Color`]s a tint never changes.

mod named_colors;
mod values;

use std::collections::HashMap;
use std::fmt;

use roxmltree::{Document, Node, ParsingOptions};

use self::values::{
    color, invalid, length, non_negative_length, number_list, opacity, paint, transform, Affine,
    PaintValue,
};
use crate::arc::{push_arc, push_ellipse};
use crate::path_parser::{coord_valid, parse_svg_path_data_capped};
use crate::{
    ColorRgba, FillRule, Paint, StrokeCap, StrokeJoin, SvgPicture, VectorPathCmd, VectorShape,
    MAX_SVG_CMDS, MAX_SVG_SHAPES,
};

/// Maximum accepted markup size (bounds adversarial inputs before XML parsing).
pub const MAX_SVG_MARKUP_BYTES: usize = 1 << 20;
/// Maximum XML node count and element nesting depth.
const MAX_XML_NODES: u32 = 1 << 16;
const MAX_DEPTH: usize = 64;
const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

/// Why [`SvgPicture::from_markup`] rejected a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SvgMarkupError {
    /// Input, node count, nesting, shape, path data, or command caps exceeded.
    TooLarge,
    /// A shape's geometry (after `transform`) leaves the picture coordinate range.
    CoordinateOutOfRange,
    /// Not well-formed XML (or contains a DTD).
    Xml(String),
    /// The root element is not an SVG `<svg>`.
    NotSvg,
    /// Neither `viewBox` nor numeric `width`/`height` give the picture's coordinate box.
    MissingViewBox,
    /// An element outside the static icon subset.
    UnsupportedElement(String),
    /// An attribute or style property that would render differently than written.
    UnsupportedAttribute {
        /// SVG element tag name carrying the unsupported attribute.
        element: String,
        /// Unsupported attribute or style property name.
        attribute: String,
    },
    /// A supported attribute with a malformed or unsupported value.
    InvalidValue {
        /// Attribute or style property name.
        attribute: String,
        /// Raw invalid attribute value string.
        value: String,
    },
}

impl fmt::Display for SvgMarkupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("SVG markup exceeds the size, nesting, or shape caps"),
            Self::CoordinateOutOfRange => f.write_str("SVG geometry leaves the supported coordinate range"),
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
    /// Parses a safe, static subset of `<svg>` XML icon markup (`<path>`, `<circle>`, `<rect>`,
    /// `<line>`, `<polyline>`, `<polygon>`, `<ellipse>`, `<g>`, `<defs>`, `<use>`, solid fills,
    /// strokes, and 2D transforms), e.g. an icon file embedded with `include_str!` and parsed once
    /// into a `LazyLock`.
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
        let mut by_id = HashMap::new();
        for node in doc.descendants().filter(Node::is_element) {
            if matches!(node.tag_name().namespace(), None | Some(SVG_NS))
                && let Some(id) = node.attribute("id")
                && !id.is_empty()
            {
                by_id.entry(id).or_insert(node);
            }
        }
        let mut builder = Builder { shapes: Vec::new(), cmds: 0, visits: 0, by_id };
        let style = Style::ROOT.inherit(root)?;
        if !style.hidden {
            builder.element_children(root, &style, 0)?;
        }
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
    fill: PaintValue,
    stroke: PaintValue,
    stroke_width: f32,
    fill_rule: FillRule,
    fill_opacity: f32,
    stroke_opacity: f32,
    /// Cumulative `opacity` from this element and ancestors (`1.0` when unset).
    opacity: f32,
    /// The `color` an element of the document sets; `None` inherits the node tint.
    color: Option<ColorRgba>,
    transform: Affine,
    hidden: bool,
    /// SVG default `stroke-linecap` is `butt`.
    stroke_cap: StrokeCap,
    /// SVG default `stroke-linejoin` is `miter`.
    stroke_join: StrokeJoin,
    /// Set when an unsupported `stroke-linejoin` (`miter-clip` / `arcs`) was authored.
    unsupported_join: bool,
}

impl Style {
    const ROOT: Self = Self {
        fill: PaintValue::Color(ColorRgba::BLACK),
        stroke: PaintValue::None,
        stroke_width: 1.0,
        fill_rule: FillRule::NonZero,
        fill_opacity: 1.0,
        stroke_opacity: 1.0,
        opacity: 1.0,
        color: None,
        transform: Affine::IDENTITY,
        hidden: false,
        stroke_cap: StrokeCap::Butt,
        stroke_join: StrokeJoin::Miter,
        unsupported_join: false,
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
        // Every paint property here inherits, so `inherit` (and `color: currentColor`, whose computed
        // value is the inherited `color`) keeps the parent's value.
        const INHERITED: [&str; 9] = [
            "fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "fill-rule", "fill-opacity",
            "stroke-opacity", "color",
        ];
        let v = value.trim();
        if INHERITED.contains(&name) && (v == "inherit" || (name == "color" && v.eq_ignore_ascii_case("currentColor"))) {
            return Ok(());
        }
        match name {
            "fill" => self.fill = paint(name, value)?,
            "stroke" => self.stroke = paint(name, value)?,
            "stroke-width" => self.stroke_width = non_negative_length(name, value)?,
            "stroke-linecap" => {
                self.stroke_cap = match value.trim() {
                    "round" => StrokeCap::Round,
                    "butt" => StrokeCap::Butt,
                    "square" => StrokeCap::Square,
                    _ => return Err(invalid(name, value)),
                }
            }
            "stroke-linejoin" => match value.trim() {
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
            "fill-rule" => {
                self.fill_rule = match value.trim() {
                    "nonzero" => FillRule::NonZero,
                    "evenodd" => FillRule::EvenOdd,
                    _ => return Err(invalid(name, value)),
                }
            }
            "fill-opacity" => self.fill_opacity = opacity(name, value)?,
            "stroke-opacity" => self.stroke_opacity = opacity(name, value)?,
            "opacity" => self.opacity *= opacity(name, value)?,
            "color" => self.color = Some(color(value).ok_or_else(|| invalid(name, value))?),
            "transform" if !in_css => self.transform = self.transform.then(transform(name, value)?),
            "display" if value.trim() == "none" => self.hidden = true,
            "display" if value.trim() == "inline" => {}
            "preserveAspectRatio" if !in_css && matches!(value.trim(), "xMidYMid" | "xMidYMid meet") => {}
            // Geometry, identity, accessibility, and hint attributes that never change paint.
            "d" | "x" | "y" | "width" | "height" | "rx" | "ry" | "cx" | "cy" | "r" | "x1" | "y1" | "x2"
            | "y2" | "points" | "viewBox" | "version" | "id" | "class" | "style" | "role" | "href"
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

    /// The opacity rounds into the paint's alpha here and a tint rounds once more in
    /// [`Paint::resolve`]: at most 1 LSB off a single CSS rounding, never visible.
    fn resolve(&self, p: PaintValue, opacity: f32) -> Option<Paint> {
        let scaled = |a: u8| (f32::from(a) * opacity).round() as u8;
        Some(match (p, self.color) {
            (PaintValue::None, _) => return None,
            (PaintValue::CurrentColor, None) => Paint::CurrentColor { alpha: scaled(255) },
            (PaintValue::CurrentColor, Some(c)) | (PaintValue::Color(c), _) => {
                Paint::Color(ColorRgba { a: scaled(c.a), ..c })
            }
        })
    }
}

struct Builder<'a> {
    shapes: Vec<VectorShape>,
    cmds: usize,
    visits: u32,
    by_id: HashMap<&'a str, Node<'a, 'a>>,
}

impl<'a> Builder<'a> {
    fn element_children(&mut self, parent: Node<'a, 'a>, style: &Style, depth: usize) -> Result<(), SvgMarkupError> {
        if depth > MAX_DEPTH {
            return Err(SvgMarkupError::TooLarge);
        }
        for child in parent.children().filter(Node::is_element) {
            self.visit_element(child, style, depth)?;
        }
        Ok(())
    }

    fn visit_element(&mut self, child: Node<'a, 'a>, style: &Style, depth: usize) -> Result<(), SvgMarkupError> {
        if depth > MAX_DEPTH {
            return Err(SvgMarkupError::TooLarge);
        }
        self.visits = self.visits.saturating_add(1);
        if self.visits > MAX_XML_NODES {
            return Err(SvgMarkupError::TooLarge);
        }
        let name = child.tag_name().name();
        if !matches!(child.tag_name().namespace(), None | Some(SVG_NS)) {
            return Ok(()); // editor metadata (`sodipodi:namedview`, ...)
        }
        match name {
            "title" | "desc" | "metadata" | "defs" => return Ok(()),
            "g" | "use" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => {}
            _ => return Err(SvgMarkupError::UnsupportedElement(name.to_owned())),
        }
        let mut s = style.inherit(child)?;
        if s.hidden {
            return Ok(());
        }
        if name == "g" {
            self.element_children(child, &s, depth + 1)?;
        } else if name == "use" {
            let href = child
                .attribute("href")
                .or_else(|| child.attribute((XLINK_NS, "href")))
                .ok_or_else(|| SvgMarkupError::UnsupportedElement("use".to_owned()))?;
            let id = href
                .trim()
                .strip_prefix('#')
                .filter(|id| !id.is_empty())
                .ok_or_else(|| invalid("href", href))?;
            let target = *self.by_id.get(id).ok_or_else(|| invalid("href", href))?;
            let tx = child.attribute("x").map_or(Ok(0.0), |v| length("x", v))?;
            let ty = child.attribute("y").map_or(Ok(0.0), |v| length("y", v))?;
            if tx != 0.0 || ty != 0.0 {
                s.transform = s.transform.then(Affine([1.0, 0.0, 0.0, 1.0, tx, ty]));
            }
            self.visit_element(target, &s, depth + 1)?;
        } else {
            self.shape(child, name, &s)?;
        }
        Ok(())
    }

    fn shape(&mut self, n: Node<'_, '_>, name: &str, s: &Style) -> Result<(), SvgMarkupError> {
        let num0 = |attr: &str| n.attribute(attr).map_or(Ok(0.0), |v| length(attr, v));
        // Sizes and radii: negative is an SVG error; `auto` (radii only) means "not given".
        let size = |attr: &str| match n.attribute(attr) {
            Some(v) if v.trim() == "auto" => Ok(None),
            v => v.map(|v| non_negative_length(attr, v)).transpose(),
        };
        let size0 = |attr: &str| size(attr).map(|v| v.unwrap_or(0.0));
        let mut path = Vec::new();
        match name {
            "path" => {
                let (cmds, capped) = parse_svg_path_data_capped(n.attribute("d").unwrap_or_default());
                if capped {
                    return Err(SvgMarkupError::TooLarge);
                }
                path = cmds;
            }
            "rect" => {
                let (x, y) = (num0("x")?, num0("y")?);
                let (w, h) = (size0("width")?, size0("height")?);
                if w > 0.0 && h > 0.0 {
                    let (rx, ry) = match (size("rx")?, size("ry")?) {
                        (None, None) => (0.0, 0.0),
                        (Some(r), None) | (None, Some(r)) => (r, r),
                        (Some(rx), Some(ry)) => (rx, ry),
                    };
                    push_rect(&mut path, x, y, w, h, rx.min(w * 0.5), ry.min(h * 0.5));
                }
            }
            "circle" => {
                let r = size0("r")?;
                if r > 0.0 {
                    push_ellipse(&mut path, num0("cx")?, num0("cy")?, r, r);
                }
            }
            "ellipse" => {
                let (rx, ry) = (size0("rx")?, size0("ry")?);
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
        let fill = if name == "line" { None } else { s.resolve(s.fill, s.fill_opacity * s.opacity) };
        let stroke = s
            .resolve(s.stroke, s.stroke_opacity * s.opacity)
            .filter(|_| s.stroke_width > 0.0);
        if path.is_empty() || (fill.is_none() && stroke.is_none()) {
            return Ok(());
        }
        let unsupported = |attribute: &str| SvgMarkupError::UnsupportedAttribute {
            element: name.to_owned(),
            attribute: attribute.to_owned(),
        };
        if s.opacity < 1.0 && fill.is_some() && stroke.is_some() {
            return Err(unsupported("opacity"));
        }
        let stroke_width = match stroke {
            Some(_) => {
                if s.unsupported_join {
                    let joins = stroke_joins(&path);
                    if joins.corner && !matches!(name, "circle" | "ellipse") {
                        return Err(unsupported("stroke-linejoin"));
                    }
                }
                s.stroke_width * s.transform.similarity_scale().ok_or_else(|| unsupported("transform"))?
            }
            None => 0.0,
        };
        if s.transform != Affine::IDENTITY {
            transform_path(&mut path, s.transform);
        }
        if !coord_valid(stroke_width) || !path.iter().all(|c| cmd_coords(*c).iter().all(|v| coord_valid(*v))) {
            return Err(SvgMarkupError::CoordinateOutOfRange);
        }
        self.cmds += path.len();
        if self.shapes.len() >= MAX_SVG_SHAPES || self.cmds > MAX_SVG_CMDS {
            return Err(SvgMarkupError::TooLarge);
        }
        self.shapes.push(VectorShape {
            path: path.into(),
            fill,
            stroke,
            stroke_width,
            stroke_cap: s.stroke_cap,
            stroke_join: s.stroke_join,
            fill_rule: s.fill_rule,
        });
        Ok(())
    }
}

/// Where a stroke shows its cap and join style.
struct StrokeJoins {
    /// An unclosed subpath with at least one segment: its two ends show caps.
    open_subpath: bool,
    /// Two consecutive segments, or a closed subpath: a join.
    corner: bool,
}

fn stroke_joins(path: &[VectorPathCmd]) -> StrokeJoins {
    let mut joins = StrokeJoins { open_subpath: false, corner: false };
    let mut segments = 0u32;
    for cmd in path {
        match cmd {
            VectorPathCmd::MoveTo(..) => {
                joins.open_subpath |= segments > 0;
                segments = 0;
            }
            VectorPathCmd::Close => {
                joins.corner |= segments > 0;
                segments = 0;
            }
            _ => {
                segments += 1;
                joins.corner |= segments > 1;
            }
        }
    }
    joins.open_subpath |= segments > 0;
    joins
}

/// Every coordinate a command carries (unused slots are `0`).
fn cmd_coords(cmd: VectorPathCmd) -> [f32; 6] {
    match cmd {
        VectorPathCmd::MoveTo(x, y) | VectorPathCmd::LineTo(x, y) => [x, y, 0.0, 0.0, 0.0, 0.0],
        VectorPathCmd::QuadTo(a, b, x, y) => [a, b, x, y, 0.0, 0.0],
        VectorPathCmd::CubicTo(a, b, c, d, x, y) => [a, b, c, d, x, y],
        VectorPathCmd::Close => [0.0; 6],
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
