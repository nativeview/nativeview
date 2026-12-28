//! Static SVG markup → [`SvgPicture`] ([`SvgPicture::from_markup`]).
//!
//! Accepts icons and Figma illustration exports: `<svg viewBox>` with `<g>`, `<defs>`,
//! `<use href="#id">`, `<path>`, `<rect>` (incl. `rx`/`ry`), `<circle>`, `<ellipse>`, `<line>`,
//! `<polyline>`, `<polygon>`; `<linearGradient>` & `<radialGradient>` (`userSpaceOnUse` and
//! `objectBoundingBox`, `href`/`xlink:href` inheritance, `gradientTransform`, `spreadMethod`,
//! `<stop>`); `<clipPath>` (`userSpaceOnUse`); `<filter>` (`<feGaussianBlur>`, `<feDropShadow>`);
//! inherited `fill`, `stroke`, `stroke-width`, `stroke-linecap`, `stroke-linejoin`,
//! `stroke-dasharray`, `stroke-dashoffset`, `fill-rule`, `fill-opacity`, `stroke-opacity`,
//! element & group `opacity`, `color` / `currentColor`, `transform`, and `style="..."`.
//! Anything outside this subset (`<text>`, `<image>`, `<mask>`, `<pattern>`, `<foreignObject>`,
//! strokes under anisotropic transforms, non-`meet` aspect ratios) returns an explicit error,
//! never a silent approximation; every `Ok` picture is guaranteed internable.

mod defs;
mod geometry;
mod gradient;
mod named_colors;
mod prescan;
mod style;
mod values;

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use nativeview_store::lru::{FastBuildHasher, SlabLru};
use roxmltree::{Document, Node, ParsingOptions};

use self::defs::{resolve_clip_path, resolve_filter, ResolvedClip};
use self::geometry::{build_geometry_path, cmd_coords, stroke_joins, transform_path};
use self::gradient::{path_bbox, resolve_gradient, ResolvedGradient};
use self::style::Style;
use self::values::{dash_array, invalid, length, number_list, PaintValue};
use crate::desc::MAX_SVG_SCOPE_DEPTH;
use crate::gradient::{Affine2D, LayerEffect, StrokeDash};
use crate::path_parser::{coord_valid, MAX_SVG_PATH_COMMANDS, MAX_SVG_PATH_INPUT_BYTES};
use crate::{
    FillRule, Paint, SvgItem, SvgPicture, VectorPathCmd, VectorShape, MAX_SVG_CMDS, MAX_SVG_OPS,
    MAX_SVG_SHAPES,
};

/// Maximum accepted markup size (bounds adversarial inputs before XML parsing).
pub const MAX_SVG_MARKUP_BYTES: usize = 1 << 20;
/// Maximum XML node count for markup parsing and macro lowering.
pub const MAX_XML_NODES: u32 = 1 << 16;
/// Maximum element nesting depth for markup parsing and macro lowering.
pub const MAX_DEPTH: usize = 64;
pub(super) const SVG_NS: &str = "http://www.w3.org/2000/svg";
pub(super) const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

/// Why [`SvgPicture::from_markup`] rejected a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SvgMarkupError {
    /// Input, node count, nesting, scope depth, shape, path data, or command caps exceeded.
    TooLarge,
    /// A shape's geometry (after `transform`) leaves the picture coordinate range.
    CoordinateOutOfRange,
    /// Not well-formed XML (or contains a DTD).
    Xml(String),
    /// The root element is not an SVG `<svg>`.
    NotSvg,
    /// Neither `viewBox` nor numeric `width`/`height` give the picture's coordinate box.
    MissingViewBox,
    /// An element outside the static SVG subset.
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
            Self::CoordinateOutOfRange => {
                f.write_str("SVG geometry leaves the supported coordinate range")
            }
            Self::Xml(e) => write!(f, "malformed SVG markup: {e}"),
            Self::NotSvg => f.write_str("root element is not <svg>"),
            Self::MissingViewBox => {
                f.write_str("<svg> needs a viewBox (or numeric width and height)")
            }
            Self::UnsupportedElement(e) => write!(f, "unsupported SVG element <{e}>"),
            Self::UnsupportedAttribute { element, attribute } => {
                write!(f, "unsupported attribute `{attribute}` on <{element}>")
            }
            Self::InvalidValue { attribute, value } => {
                write!(f, "invalid `{attribute}` value {value:?}")
            }
        }
    }
}

impl std::error::Error for SvgMarkupError {}

/// Most parsed markup pictures [`SvgPicture::from_markup`] keeps per thread.
pub(crate) const MARKUP_CACHE_ENTRIES: usize = 256;
/// Most total bytes (markup keys + parsed picture heap footprint) [`SvgPicture::from_markup`]
/// keeps per thread.
pub(crate) const MARKUP_CACHE_BYTES: usize = 1 << 20;
/// Maximum byte footprint (markup key + parsed picture heap bytes) of a single cached entry.
/// Larger expansions bypass the cache so one small-markup/<use> bomb cannot evict or pin RAM.
pub(crate) const MARKUP_CACHE_MAX_ENTRY_BYTES: usize = MARKUP_CACHE_BYTES / 4;

/// Byte and geometry budgets are selected at the entry point, independently of Cargo
/// feature unification. Enabling macro support must never relax runtime parsing.
/// Maximum cumulative attribute bytes parsed across all visited elements and `<use>` expansions.
pub(crate) const MAX_WORK_BYTES: usize = 4 * 1024 * 1024;

pub(crate) struct MarkupLimits {
    pub(crate) bytes: usize,
    pub(crate) path_bytes: usize,
    pub(crate) path_commands: usize,
    pub(crate) picture_commands: usize,
    pub(crate) work_bytes: usize,
}

impl SvgPicture {
    /// Parses static `<svg>` XML markup without consulting or populating the per-thread LRU cache.
    ///
    /// Use this on untrusted or cross-origin boundaries (such as Direct-FFI guest handlers) so
    /// parsed pictures never outlive the call or leak cache timing across callers.
    pub fn from_markup_uncached(markup: &str) -> Result<Self, SvgMarkupError> {
        Self::parse_markup(
            markup,
            MarkupLimits {
                bytes: MAX_SVG_MARKUP_BYTES,
                path_bytes: MAX_SVG_PATH_INPUT_BYTES,
                path_commands: MAX_SVG_PATH_COMMANDS,
                picture_commands: MAX_SVG_CMDS,
                work_bytes: MAX_WORK_BYTES,
            },
        )
    }

    /// Parses static `<svg>` XML markup (shapes, groups, `<defs>` gradients/clips/filters,
    /// `<use>`, dashed strokes, group opacity, and 2D transforms) into a content-hashed
    /// [`SvgPicture`].
    ///
    /// Parsed pictures are kept per thread in a bounded LRU keyed by the markup itself
    /// ([`MARKUP_CACHE_ENTRIES`] / [`MARKUP_CACHE_BYTES`], charging both the markup bytes and the
    /// parsed picture heap footprint): views that remount the same icon or illustration (list
    /// rows, toggled panels) get the cached picture (an `Arc` clone) instead of parsing the XML
    /// again. Errors and oversized expansions (`> MARKUP_CACHE_MAX_ENTRY_BYTES`) are not cached.
    pub fn from_markup(markup: &str) -> Result<Self, SvgMarkupError> {
        thread_local! {
            static PARSED: std::cell::RefCell<SlabLru<Box<str>, SvgPicture, FastBuildHasher>> =
                std::cell::RefCell::new(SlabLru::with_initial_capacity_and_hasher(
                    MARKUP_CACHE_ENTRIES,
                    MARKUP_CACHE_BYTES,
                    0,
                    FastBuildHasher,
                ));
        }
        if let Some(hit) = PARSED.with_borrow_mut(|cache| cache.get_mut(markup).cloned()) {
            return Ok(hit);
        }
        let picture = Self::from_markup_uncached(markup)?;
        let entry_bytes = markup.len().saturating_add(picture.estimated_heap_bytes());
        if entry_bytes <= MARKUP_CACHE_MAX_ENTRY_BYTES {
            PARSED.with_borrow_mut(|cache| {
                cache.insert(markup.into(), picture.clone(), entry_bytes);
            });
        }
        Ok(picture)
    }

    pub(crate) fn parse_markup(markup: &str, limits: MarkupLimits) -> Result<Self, SvgMarkupError> {
        if markup.len() > limits.bytes {
            return Err(SvgMarkupError::TooLarge);
        }
        prescan::prescan_xml(
            markup,
            MAX_DEPTH + 1,
            prescan::MAX_ATTRS_PER_ELEMENT,
            MAX_XML_NODES,
        )?;
        let options = ParsingOptions {
            allow_dtd: false,
            nodes_limit: MAX_XML_NODES,
        };
        let doc = Document::parse_with_options(markup, options).map_err(|e| match e {
            roxmltree::Error::NodesLimitReached => SvgMarkupError::TooLarge,
            e => SvgMarkupError::Xml(e.to_string()),
        })?;
        let root = doc.root_element();
        if !is_svg(root, "svg") {
            return Err(SvgMarkupError::NotSvg);
        }
        let vb = view_box(root)?;
        let mut by_id = HashMap::new();
        for node in doc.descendants().filter(Node::is_element) {
            if matches!(node.tag_name().namespace(), None | Some(SVG_NS))
                && let Some(id) = node.attribute("id")
                && !id.is_empty()
            {
                by_id.entry(id).or_insert(node);
            }
        }
        let work_bytes = limits.work_bytes;
        let mut builder = Builder {
            limits,
            view_box: vb,
            shape_count: 0,
            cmds: 0,
            clip_cmds: 0,
            budget: prescan::WorkBudget::new(work_bytes),
            by_id,
        };
        builder.budget.charge_element(root)?;
        let style = Style::ROOT.inherit(root)?;
        if style.hidden || style.opacity == 0.0 {
            return Ok(Self::new(vb, Vec::new()));
        }
        let mut items = Vec::new();
        let Some((clip, layers, added_scopes)) = builder.resolve_scope_wrappers(&style, 0)? else {
            return Ok(Self::new(vb, Vec::new()));
        };
        let mut child_style = style;
        child_style.opacity = 1.0;
        child_style.clip_path = None;
        child_style.filter = None;
        builder.element_children(root, &child_style, 0, added_scopes, &mut items)?;
        let items = wrap_items(items, clip, layers);
        if items.iter().all(|it| matches!(it, SvgItem::Shape(_))) {
            let shapes: Vec<VectorShape> = items
                .into_iter()
                .map(|it| match it {
                    SvgItem::Shape(s) => s,
                    _ => unreachable!(),
                })
                .collect();
            Ok(Self::new(vb, shapes))
        } else {
            Ok(Self::from_items(vb, items))
        }
    }
}

pub(super) fn is_svg(n: Node<'_, '_>, name: &str) -> bool {
    n.tag_name().name() == name && matches!(n.tag_name().namespace(), None | Some(SVG_NS))
}

fn view_box(root: Node<'_, '_>) -> Result<(f32, f32, f32, f32), SvgMarkupError> {
    if let Some(v) = root.attribute("viewBox") {
        return parse_view_box(v);
    }
    let dim = |name| root.attribute(name).map(|v| length(name, v)).transpose();
    match (dim("width")?, dim("height")?) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Ok((0.0, 0.0, w, h)),
        _ => Err(SvgMarkupError::MissingViewBox),
    }
}

/// Parses the authored coordinate box, including its origin.
pub fn parse_view_box(value: &str) -> Result<(f32, f32, f32, f32), SvgMarkupError> {
    match number_list("viewBox", value)?.as_slice() {
        &[x, y, w, h] if w > 0.0 && h > 0.0 => Ok((x, y, w, h)),
        _ => Err(invalid("viewBox", value)),
    }
}

fn wrap_items(
    mut children: Vec<SvgItem>,
    clip: Option<(Vec<VectorPathCmd>, FillRule)>,
    layers: Vec<LayerEffect>,
) -> Vec<SvgItem> {
    if children.is_empty() {
        return children;
    }
    for effect in layers {
        if effect.is_active() {
            children = vec![SvgItem::Layer {
                effect,
                children: Arc::from(children),
            }];
        }
    }
    if let Some((path, fill_rule)) = clip {
        children = vec![SvgItem::Clip {
            path: Arc::from(path),
            fill_rule,
            children: Arc::from(children),
        }];
    }
    children
}

struct Builder<'a> {
    limits: MarkupLimits,
    view_box: (f32, f32, f32, f32),
    shape_count: usize,
    cmds: usize,
    clip_cmds: usize,
    pub(super) budget: prescan::WorkBudget,
    by_id: HashMap<&'a str, Node<'a, 'a>>,
}

type ScopeWrappers = (
    Option<(Vec<VectorPathCmd>, FillRule)>,
    Vec<LayerEffect>,
    usize,
);

impl<'a> Builder<'a> {


    fn clip_path(&mut self, id: &str, transform: Affine2D) -> Result<ResolvedClip, SvgMarkupError> {
        let clip = resolve_clip_path(id, self, transform)?;
        if let ResolvedClip::Path(path, _) = &clip {
            self.clip_cmds += path.len();
            if self.cmds + self.clip_cmds > MAX_SVG_OPS {
                return Err(SvgMarkupError::TooLarge);
            }
        }
        Ok(clip)
    }

    /// Resolves `clip-path`, `filter`, and `opacity` wrappers for a container element.
    /// Returns `Ok(None)` when an empty `<clipPath/>` clips out the entire target.
    fn resolve_scope_wrappers(
        &mut self,
        style: &Style<'a>,
        scope_depth: usize,
    ) -> Result<Option<ScopeWrappers>, SvgMarkupError> {
        let clip = match style.clip_path {
            Some(id) => match self.clip_path(id, style.transform)? {
                ResolvedClip::Empty => return Ok(None),
                ResolvedClip::Path(path, rule) => Some((path, rule)),
            },
            None => None,
        };
        let mut layers = match style.filter {
            Some(id) => resolve_filter(id, self, style.transform, style.color)?,
            None => Vec::new(),
        };
        if style.opacity < 1.0 {
            if let Some(outer) = layers.last_mut() {
                outer.opacity = (outer.opacity * style.opacity).clamp(0.0, 1.0);
            } else {
                layers.push(LayerEffect::opacity(style.opacity));
            }
        }
        let added = usize::from(clip.is_some()) + layers.len();
        if scope_depth + added > MAX_SVG_SCOPE_DEPTH {
            return Err(SvgMarkupError::TooLarge);
        }
        Ok(Some((clip, layers, added)))
    }

    fn element_children(
        &mut self,
        parent: Node<'a, 'a>,
        style: &Style<'a>,
        depth: usize,
        scope_depth: usize,
        out: &mut Vec<SvgItem>,
    ) -> Result<(), SvgMarkupError> {
        if depth > MAX_DEPTH {
            return Err(SvgMarkupError::TooLarge);
        }
        for child in parent.children() {
            if !child.is_element() {
                self.budget.charge_visit()?;
                continue;
            }
            self.visit_element(child, style, depth, scope_depth, out)?;
        }
        Ok(())
    }

    fn visit_element(
        &mut self,
        child: Node<'a, 'a>,
        style: &Style<'a>,
        depth: usize,
        scope_depth: usize,
        out: &mut Vec<SvgItem>,
    ) -> Result<(), SvgMarkupError> {
        if depth > MAX_DEPTH {
            return Err(SvgMarkupError::TooLarge);
        }
        self.budget.charge_element(child)?;
        let name = child.tag_name().name();
        if !matches!(child.tag_name().namespace(), None | Some(SVG_NS)) {
            return Ok(());
        }
        match name {
            "title" | "desc" | "metadata" | "defs" | "linearGradient" | "radialGradient"
            | "clipPath" | "filter" => return Ok(()),
            "g" | "use" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline"
            | "polygon" => {}
            _ => return Err(SvgMarkupError::UnsupportedElement(name.to_owned())),
        }
        let mut s = style.inherit(child)?;
        if s.hidden || s.opacity == 0.0 {
            return Ok(());
        }
        if name == "g" {
            let Some((clip, layers, added)) = self.resolve_scope_wrappers(&s, scope_depth)? else {
                return Ok(());
            };
            let mut group_items = Vec::new();
            self.element_children(child, &s, depth + 1, scope_depth + added, &mut group_items)?;
            out.extend(wrap_items(group_items, clip, layers));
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
                s.transform = s.transform * Affine2D::new(1.0, 0.0, 0.0, 1.0, tx, ty);
            }
            let Some((clip, layers, added)) = self.resolve_scope_wrappers(&s, scope_depth)? else {
                return Ok(());
            };
            let mut use_items = Vec::new();
            self.visit_element(target, &s, depth + 1, scope_depth + added, &mut use_items)?;
            out.extend(wrap_items(use_items, clip, layers));
        } else {
            self.shape(child, name, &s, scope_depth, out)?;
        }
        Ok(())
    }

    fn shape(
        &mut self,
        n: Node<'a, 'a>,
        name: &str,
        s: &Style<'a>,
        scope_depth: usize,
        out: &mut Vec<SvgItem>,
    ) -> Result<(), SvgMarkupError> {
        let mut path = build_geometry_path(n, name, &self.limits)?;
        if path.is_empty() {
            return Ok(());
        }
        let local_bbox = path_bbox(&path);

        let has_fill_paint = name != "line" && !matches!(s.fill, PaintValue::None);
        let has_stroke_paint = !matches!(s.stroke, PaintValue::None) && s.stroke_width > 0.0;
        let mut filter_layers = match s.filter {
            Some(id) => resolve_filter(id, self, s.transform, s.color)?,
            None => Vec::new(),
        };
        let needs_layer_for_opacity =
            s.opacity < 1.0 && (!filter_layers.is_empty() || (has_fill_paint && has_stroke_paint));
        let fold_opacity = if needs_layer_for_opacity {
            1.0
        } else {
            s.opacity
        };

        let mut fill = None;
        let mut fill_gradient = None;
        if name != "line" {
            match s.fill {
                PaintValue::Url(id) => {
                    match resolve_gradient(
                        "fill",
                        id,
                        self,
                        local_bbox,
                        s.transform,
                        s.fill_opacity * fold_opacity,
                        s.color,
                    )? {
                        ResolvedGradient::None => {}
                        ResolvedGradient::Solid(c) => fill = Some(Paint::Color(c)),
                        ResolvedGradient::Gradient(g) => fill_gradient = Some(g),
                    }
                }
                other => fill = s.resolve_solid(other, s.fill_opacity * fold_opacity),
            }
        }

        let mut stroke = None;
        let mut stroke_gradient = None;
        if s.stroke_width > 0.0 {
            match s.stroke {
                PaintValue::Url(id) => {
                    match resolve_gradient(
                        "stroke",
                        id,
                        self,
                        local_bbox,
                        s.transform,
                        s.stroke_opacity * fold_opacity,
                        s.color,
                    )? {
                        ResolvedGradient::None => {}
                        ResolvedGradient::Solid(c) => stroke = Some(Paint::Color(c)),
                        ResolvedGradient::Gradient(g) => stroke_gradient = Some(g),
                    }
                }
                other => stroke = s.resolve_solid(other, s.stroke_opacity * fold_opacity),
            }
        }

        if fill.is_none()
            && fill_gradient.is_none()
            && stroke.is_none()
            && stroke_gradient.is_none()
        {
            return Ok(());
        }

        let unsupported = |attribute: &str| SvgMarkupError::UnsupportedAttribute {
            element: name.to_owned(),
            attribute: attribute.to_owned(),
        };

        let has_stroke = stroke.is_some() || stroke_gradient.is_some();
        let (stroke_width, stroke_dash) = if has_stroke {
            if s.unsupported_join {
                let joins = stroke_joins(&path);
                if joins.corner && !matches!(name, "circle" | "ellipse") {
                    return Err(unsupported("stroke-linejoin"));
                }
            }
            let scale = s
                .transform
                .similarity_scale()
                .ok_or_else(|| unsupported("transform"))?;
            let width = s.stroke_width * scale;
            let dash = match s.stroke_dasharray {
                Some(raw) => {
                    self.budget.charge_bytes(raw.len())?;
                    dash_array("stroke-dasharray", raw)?.map(|pairs| {
                    let scaled: Vec<(f32, f32)> =
                        pairs.into_iter().map(|(a, b)| (a * scale, b * scale)).collect();
                    StrokeDash::new(scaled, s.stroke_dashoffset * scale)
                })
                }
                None => None,
            };
            if let Some(ref d) = dash
                && (!coord_valid(d.offset)
                    || !d
                        .pairs
                        .iter()
                        .all(|&(a, b)| coord_valid(a) && coord_valid(b)))
            {
                return Err(SvgMarkupError::CoordinateOutOfRange);
            }
            (width, dash)
        } else {
            (0.0, None)
        };

        if !s.transform.is_identity() {
            transform_path(&mut path, s.transform);
        }
        if !coord_valid(stroke_width)
            || !path
                .iter()
                .all(|c| cmd_coords(*c).iter().all(|v| coord_valid(*v)))
        {
            return Err(SvgMarkupError::CoordinateOutOfRange);
        }
        let clip = match s.clip_path {
            Some(id) => match self.clip_path(id, s.transform)? {
                ResolvedClip::Empty => return Ok(()),
                ResolvedClip::Path(path, rule) => Some((path, rule)),
            },
            None => None,
        };
        self.cmds += path.len();
        self.shape_count += 1;
        if self.shape_count > MAX_SVG_SHAPES
            || path.len() > MAX_SVG_CMDS
            || self.cmds > self.limits.picture_commands
            || self.cmds + self.clip_cmds > MAX_SVG_OPS
        {
            return Err(SvgMarkupError::TooLarge);
        }

        if needs_layer_for_opacity {
            if let Some(outer) = filter_layers.last_mut() {
                outer.opacity = (outer.opacity * s.opacity).clamp(0.0, 1.0);
            } else {
                filter_layers.push(LayerEffect::opacity(s.opacity));
            }
        }
        let added = usize::from(clip.is_some()) + filter_layers.len();
        if scope_depth + added > MAX_SVG_SCOPE_DEPTH {
            return Err(SvgMarkupError::TooLarge);
        }

        let item = SvgItem::Shape(VectorShape {
            path: path.into(),
            fill,
            stroke,
            stroke_width,
            stroke_cap: s.stroke_cap,
            stroke_join: s.stroke_join,
            fill_rule: s.fill_rule,
            fill_gradient,
            stroke_gradient,
            stroke_dash,
        });
        out.extend(wrap_items(vec![item], clip, filter_layers));
        Ok(())
    }
}
