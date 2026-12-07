//! Zero-dependency typed vector SVG primitives (`SvgPicture`, `VectorShape`, `VectorPathCmd`,
//! `FillRule`), deterministic content hashing for O(1) GPU/raster cache lookup, and XSS-safe
//! inline `<svg>` HTML emission.

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::num::write_f32;
use nativeview_abi::ColorRgba;

use crate::flat::{
    compute_svg_content_hash, compute_svg_resource_hash_const, validate_svg_words_const,
    ValidatedSvgMeta,
    SvgPictureView,
};
use crate::path_parser::MAX_SVG_COORD_ABS;
pub use crate::path_parser::{parse_svg_path_data, MAX_SVG_PATH_COMMANDS, MAX_SVG_PATH_INPUT_BYTES};

pub(crate) fn write_css_color(color: ColorRgba, out: &mut String) {
    use core::fmt::Write as _;
    if color.a == 255 {
        let _ = write!(out, "#{:02x}{:02x}{:02x}", color.r, color.g, color.b);
    } else {
        let _ = write!(
            out,
            "rgba({},{},{},{})",
            color.r,
            color.g,
            color.b,
            f32::from(color.a) / 255.0
        );
    }
}

/// Polygon fill rule matching SVG `fill-rule` (`nonzero` / `evenodd`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum FillRule {
    #[default]
    NonZero = 0,
    EvenOdd = 1,
}

impl FillRule {
    #[inline]
    pub const fn as_svg_attr(self) -> &'static str {
        match self {
            Self::NonZero => "nonzero",
            Self::EvenOdd => "evenodd",
        }
    }
}

/// Typed vector path segment command in `SvgPicture` viewBox coordinate space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VectorPathCmd {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    QuadTo(f32, f32, f32, f32),
    CubicTo(f32, f32, f32, f32, f32, f32),
    Close,
}

/// What one fill or stroke paints with. A node `tint` is CSS `color` for the picture: it reaches
/// only `currentColor` paints, never fixed colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    /// A fixed color (its authored opacity folded into `a`).
    Color(ColorRgba),
    /// SVG `currentColor`: the node tint, or the inherited text color when untinted (opaque black
    /// when unset), at `alpha / 255` opacity (the authored `fill-opacity` / `stroke-opacity`).
    CurrentColor { alpha: u8 },
}

impl Paint {
    /// Opaque `currentColor`.
    pub const CURRENT_COLOR: Self = Self::CurrentColor { alpha: 255 };

    /// The color painted under an optional node `tint`; every native host driver mirrors it
    /// bit-exactly: `currentColor` takes `tint.rgb` and `(tint.a * alpha + 127) / 255`.
    #[inline]
    pub const fn resolve(self, tint: Option<ColorRgba>) -> ColorRgba {
        match (self, tint) {
            (Self::Color(c), _) => c,
            (Self::CurrentColor { alpha }, None) => ColorRgba::rgba(0, 0, 0, alpha),
            (Self::CurrentColor { alpha }, Some(t)) => {
                ColorRgba { a: ((t.a as u32 * alpha as u32 + 127) / 255) as u8, ..t }
            }
        }
    }

    #[inline]
    pub const fn is_current_color(self) -> bool {
        matches!(self, Self::CurrentColor { .. })
    }
}

impl From<ColorRgba> for Paint {
    #[inline]
    fn from(color: ColorRgba) -> Self {
        Self::Color(color)
    }
}

/// One vector path shape with optional fill, optional stroke, stroke width, and fill rule.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorShape {
    pub path: Arc<[VectorPathCmd]>,
    pub fill: Option<Paint>,
    pub stroke: Option<Paint>,
    pub stroke_width: f32,
    pub fill_rule: FillRule,
}

impl VectorShape {
    /// Creates a filled vector shape with `FillRule::NonZero`.
    pub fn filled(path: impl Into<Vec<VectorPathCmd>>, paint: impl Into<Paint>) -> Self {
        Self {
            path: Arc::from(path.into()),
            fill: Some(paint.into()),
            stroke: None,
            stroke_width: 0.0,
            fill_rule: FillRule::NonZero,
        }
    }

    /// Creates a stroked vector shape with no fill.
    pub fn stroked(
        path: impl Into<Vec<VectorPathCmd>>,
        paint: impl Into<Paint>,
        stroke_width: f32,
    ) -> Self {
        Self {
            path: Arc::from(path.into()),
            fill: None,
            stroke: Some(paint.into()),
            stroke_width: if stroke_width.is_finite() {
                stroke_width.max(0.0)
            } else {
                0.0
            },
            fill_rule: FillRule::NonZero,
        }
    }

    /// Sets the [`FillRule`] (`NonZero` or `EvenOdd`).
    #[inline]
    pub fn with_fill_rule(mut self, fill_rule: FillRule) -> Self {
        self.fill_rule = fill_rule;
        self
    }

    /// Sets the stroke paint and width.
    #[inline]
    pub fn with_stroke(mut self, paint: impl Into<Paint>, width: f32) -> Self {
        self.stroke = Some(paint.into());
        self.stroke_width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Resolves effective `(fill, stroke)` colors under an optional node `tint` (see
    /// [`Paint::resolve`]); a tint never adds a missing fill or stroke.
    #[inline]
    pub fn effective_colors(&self, tint: Option<ColorRgba>) -> (Option<ColorRgba>, Option<ColorRgba>) {
        effective_colors(self.fill, self.stroke, tint)
    }
}

#[inline]
pub(crate) fn effective_colors(
    fill: Option<Paint>,
    stroke: Option<Paint>,
    tint: Option<ColorRgba>,
) -> (Option<ColorRgba>, Option<ColorRgba>) {
    (fill.map(|p| p.resolve(tint)), stroke.map(|p| p.resolve(tint)))
}

/// Uniform `xMidYMid meet` transform `(scale, offset_x, offset_y)` mapping `view_box` coordinates
/// into the target rectangle `(dst_x, dst_y, dst_w, dst_h)`; `None` when nothing can be drawn.
/// Every native host driver mirrors this exact rule.
#[inline]
pub fn view_box_transform(
    view_box: (f32, f32, f32, f32),
    dst_x: f32,
    dst_y: f32,
    dst_w: f32,
    dst_h: f32,
) -> Option<(f32, f32, f32)> {
    let (vx, vy, vw, vh) = sanitize_view_box(view_box);
    if !dst_w.is_finite() || !dst_h.is_finite() || dst_w <= 0.0 || dst_h <= 0.0 {
        return None;
    }
    if vw <= 1e-6 || vh <= 1e-6 {
        return None;
    }
    let scale = (dst_w / vw).min(dst_h / vh);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let ox = dst_x + (dst_w - vw * scale) * 0.5 - vx * scale;
    let oy = dst_y + (dst_h - vh * scale) * 0.5 - vy * scale;
    Some((scale, ox, oy))
}

/// Writes the canonical `viewBox` attribute value (`"vx vy vw vh"`) into `out`.
pub(crate) fn write_view_box_into(view_box: (f32, f32, f32, f32), out: &mut String) {
    let (vx, vy, vw, vh) = sanitize_view_box(view_box);
    write_f32(out, vx);
    out.push(' ');
    write_f32(out, vy);
    out.push(' ');
    write_f32(out, vw);
    out.push(' ');
    write_f32(out, vh);
}

fn write_paint_attr(attr: &str, opacity_attr: &str, paint: Paint, out: &mut String) {
    out.push(' ');
    out.push_str(attr);
    out.push_str("=\"");
    match paint {
        Paint::Color(c) => {
            write_css_color(c, out);
            out.push('"');
        }
        Paint::CurrentColor { alpha } => {
            out.push_str("var(--nv-svg-tint,currentColor)\"");
            if alpha < 255 {
                out.push(' ');
                out.push_str(opacity_attr);
                out.push_str("=\"");
                write_f32(out, f32::from(alpha) / 255.0);
                out.push('"');
            }
        }
    }
}

/// Writes one `<path .../>` element (nothing for an empty path) preserving `Paint::CurrentColor`
/// as `currentColor` (with `fill-opacity` / `stroke-opacity` when `alpha < 255`).
pub(crate) fn write_shape_paints_into(
    cmds: impl IntoIterator<Item = VectorPathCmd>,
    fill: Option<Paint>,
    stroke: Option<Paint>,
    stroke_width: f32,
    fill_rule: FillRule,
    out: &mut String,
) {
    let mark = out.len();
    out.push_str("<path d=\"");
    let body = out.len();
    for (idx, cmd) in cmds.into_iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        write_path_cmd_into(cmd, out);
    }
    if out.len() == body {
        out.truncate(mark);
        return;
    }
    out.push('"');
    match fill {
        Some(paint) => write_paint_attr("fill", "fill-opacity", paint, out),
        None => out.push_str(" fill=\"none\""),
    }
    if fill_rule == FillRule::EvenOdd {
        out.push_str(" fill-rule=\"evenodd\"");
    }
    if let Some(paint) = stroke
        && stroke_width.is_finite()
        && stroke_width > 0.0
    {
        write_paint_attr("stroke", "stroke-opacity", paint, out);
        out.push_str(" stroke-width=\"");
        write_f32(out, stroke_width);
        out.push_str("\" stroke-linecap=\"round\" stroke-linejoin=\"round\"");
    }
    out.push_str("/>");
}

/// Writes one `<path .../>` element (nothing for an empty path) with already tinted paints.
pub(crate) fn write_shape_into(
    cmds: impl IntoIterator<Item = VectorPathCmd>,
    fill: Option<ColorRgba>,
    stroke: Option<ColorRgba>,
    stroke_width: f32,
    fill_rule: FillRule,
    out: &mut String,
) {
    write_shape_paints_into(
        cmds,
        fill.map(Paint::Color),
        stroke.map(Paint::Color),
        stroke_width,
        fill_rule,
        out,
    );
}

#[derive(Debug, Clone)]
enum SvgPictureRepr {
    /// Compile-time baked canonical flat words + precomputed `ResourceStore` dedup hash.
    /// Zero decode, zero rehash, zero heap allocation on construct, clone, and warm intern.
    Static {
        words: &'static [u32],
        resource_hash: u64,
    },
    /// Dynamically validated canonical flat words + precomputed `ResourceStore` dedup hash.
    /// Zero decode into `Vec<VectorShape>`.
    OwnedWords {
        words: Arc<[u32]>,
        resource_hash: u64,
    },
    /// Dynamically authored typed shapes (`SvgPicture::new`, `from_paths`, `from_markup`).
    Shapes(Arc<[VectorShape]>),
}

/// Immutable, content-hashed typed vector picture ready for zero-decode static interning,
/// O(1) GPU/raster caching, and injection-free inline Web `<svg>` emission.
#[derive(Debug, Clone)]
pub struct SvgPicture {
    pub content_hash: u64,
    pub view_box: (f32, f32, f32, f32),
    has_current_color: bool,
    repr: SvgPictureRepr,
}

impl SvgPicture {
    /// Constructs a content-hashed [`SvgPicture`] from a `viewBox` `(min_x, min_y, width, height)`
    /// and a list of [`VectorShape`]s.
    pub fn new(view_box: (f32, f32, f32, f32), shapes: impl Into<Vec<VectorShape>>) -> Self {
        let vb = sanitize_view_box(view_box);
        let shapes_arc: Arc<[VectorShape]> = Arc::from(shapes.into());
        Self::from_raw_shapes(vb, shapes_arc)
    }

    pub(crate) fn from_raw_shapes(view_box: (f32, f32, f32, f32), shapes: Arc<[VectorShape]>) -> Self {
        let content_hash = compute_svg_content_hash(view_box, &shapes);
        let has_current_color = shapes.iter().any(|s| {
            s.fill.is_some_and(Paint::is_current_color)
                || s.stroke.is_some_and(Paint::is_current_color)
        });
        Self {
            content_hash,
            view_box,
            has_current_color,
            repr: SvgPictureRepr::Shapes(shapes),
        }
    }

    /// Compile-time constructor borrowing pre-baked canonical flat `nv.res.svg_picture` words
    /// with zero runtime decode, zero rehash, and zero heap allocation.
    ///
    /// Panics (failing const-eval at compile time when used in `const`) if `words` are invalid.
    pub const fn from_static_words_const(words: &'static [u32]) -> Self {
        let maybe = validate_svg_words_const(words);
        assert!(maybe.is_some(), "invalid static nv.res.svg_picture words");
        let meta = match maybe {
            Some(m) => m,
            None => ValidatedSvgMeta {
                content_hash: 0,
                view_box: (0.0, 0.0, 1.0, 1.0),
                has_current_color: false,
            },
        };
        let resource_hash = compute_svg_resource_hash_const(words);
        Self {
            content_hash: meta.content_hash,
            view_box: meta.view_box,
            has_current_color: meta.has_current_color,
            repr: SvgPictureRepr::Static {
                words,
                resource_hash,
            },
        }
    }

    /// Borrowed `const fn` constructor over canonical flat `nv.res.svg_picture` words; `None` when
    /// `words` fail structural, flag, or hash validation.
    pub const fn from_static_words(words: &'static [u32]) -> Option<Self> {
        let Some(meta) = validate_svg_words_const(words) else {
            return None;
        };
        let resource_hash = compute_svg_resource_hash_const(words);
        Some(Self {
            content_hash: meta.content_hash,
            view_box: meta.view_box,
            has_current_color: meta.has_current_color,
            repr: SvgPictureRepr::Static {
                words,
                resource_hash,
            },
        })
    }

    /// Validates and wraps canonical flat `nv.res.svg_picture` words without decoding them into
    /// intermediate `Vec<VectorShape>` allocations; `None` when they fail validation.
    pub fn from_words(words: &[u32]) -> Option<Self> {
        let meta = validate_svg_words_const(words)?;
        Some(Self::from_prevalidated_owned_words(
            meta.content_hash,
            meta.view_box,
            meta.has_current_color,
            Arc::from(words),
        ))
    }

    pub(crate) fn from_prevalidated_owned_words(
        content_hash: u64,
        view_box: (f32, f32, f32, f32),
        has_current_color: bool,
        words: Arc<[u32]>,
    ) -> Self {
        let resource_hash = compute_svg_resource_hash_const(&words);
        Self {
            content_hash,
            view_box,
            has_current_color,
            repr: SvgPictureRepr::OwnedWords {
                words,
                resource_hash,
            },
        }
    }

    #[inline]
    pub(crate) fn prevalidated_words_and_hash(&self) -> Option<(&[u32], u64)> {
        match &self.repr {
            SvgPictureRepr::Static {
                words,
                resource_hash,
            } => Some((words, *resource_hash)),
            SvgPictureRepr::OwnedWords {
                words,
                resource_hash,
            } => Some((words, *resource_hash)),
            SvgPictureRepr::Shapes(_) => None,
        }
    }

    #[inline]
    pub(crate) fn shapes_slice(&self) -> Option<&[VectorShape]> {
        match &self.repr {
            SvgPictureRepr::Shapes(s) => Some(s),
            SvgPictureRepr::Static { .. } | SvgPictureRepr::OwnedWords { .. } => None,
        }
    }

    /// `true` when at least one shape uses [`Paint::CurrentColor`]; `false` pictures are
    /// tint-invariant.
    #[inline(always)]
    pub const fn has_current_color(&self) -> bool {
        self.has_current_color
    }

    /// Canonical flat words if this picture is backed by pre-validated flat words (`svg_picture!`
    /// or [`Self::from_words`]).
    #[inline]
    pub fn as_words(&self) -> Option<&[u32]> {
        self.prevalidated_words_and_hash().map(|(w, _)| w)
    }

    /// Static flat words if this picture was constructed via `svg_picture!` / [`Self::from_static_words`].
    #[inline]
    pub const fn as_static_words(&self) -> Option<&'static [u32]> {
        match self.repr {
            SvgPictureRepr::Static { words, .. } => Some(words),
            SvgPictureRepr::OwnedWords { .. } | SvgPictureRepr::Shapes(_) => None,
        }
    }

    /// Returns the picture's shapes (borrowed for [`Self::new`], decoded on demand for word-backed
    /// pictures). Hot rendering and `NodeStore` interning read the flat words directly without
    /// calling this.
    pub fn shapes(&self) -> Cow<'_, [VectorShape]> {
        match &self.repr {
            SvgPictureRepr::Shapes(s) => Cow::Borrowed(s),
            SvgPictureRepr::Static { words, .. } => {
                Cow::Owned(SvgPictureView::from_validated_slice(words).decode_shapes())
            }
            SvgPictureRepr::OwnedWords { words, .. } => {
                Cow::Owned(SvgPictureView::from_validated_slice(words).decode_shapes())
            }
        }
    }

    /// Number of shapes in this picture.
    pub fn shape_count(&self) -> usize {
        match &self.repr {
            SvgPictureRepr::Shapes(s) => s.len(),
            SvgPictureRepr::Static { words, .. } => {
                SvgPictureView::from_validated_slice(words).shapes().count()
            }
            SvgPictureRepr::OwnedWords { words, .. } => {
                SvgPictureView::from_validated_slice(words).shapes().count()
            }
        }
    }

    /// Compact icon helper parsing one or more SVG `d="..."` path strings into `currentColor` filled shapes
    /// within `viewBox="0 0 width height"`.
    pub fn from_paths(width: f32, height: f32, paths: &[&str]) -> Self {
        let shapes: Vec<VectorShape> = paths
            .iter()
            .filter_map(|d| {
                let cmds = parse_svg_path_data(d);
                (!cmds.is_empty()).then(|| VectorShape::filled(cmds, Paint::CURRENT_COLOR))
            })
            .collect();
        Self::new((0.0, 0.0, width, height), shapes)
    }

    /// Compact icon helper parsing one or more SVG `d="..."` path strings into `currentColor` stroked shapes
    /// within `viewBox="0 0 width height"`.
    pub fn from_stroked_paths(
        width: f32,
        height: f32,
        stroke_width: f32,
        paths: &[&str],
    ) -> Self {
        let shapes: Vec<VectorShape> = paths
            .iter()
            .filter_map(|d| {
                let cmds = parse_svg_path_data(d);
                (!cmds.is_empty()).then(|| VectorShape::stroked(cmds, Paint::CURRENT_COLOR, stroke_width))
            })
            .collect();
        Self::new((0.0, 0.0, width, height), shapes)
    }

    /// Returns `true` if two `SvgPicture` handles share the same underlying static slice or `Arc`
    /// allocation (the O(1) fast path of `==`).
    #[inline]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        if self.content_hash != other.content_hash || self.view_box != other.view_box {
            return false;
        }
        match (&self.repr, &other.repr) {
            (SvgPictureRepr::Static { words: a, .. }, SvgPictureRepr::Static { words: b, .. }) => {
                core::ptr::eq(a.as_ptr(), b.as_ptr()) && a.len() == b.len()
            }
            (
                SvgPictureRepr::OwnedWords { words: a, .. },
                SvgPictureRepr::OwnedWords { words: b, .. },
            ) => Arc::ptr_eq(a, b),
            (SvgPictureRepr::Shapes(a), SvgPictureRepr::Shapes(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// Writes canonical `viewBox` attribute value (`"vx vy vw vh"`) into `out`.
    pub fn write_view_box_into(&self, out: &mut String) {
        write_view_box_into(self.view_box, out);
    }

    /// Writes `<path .../>` child elements for all shapes directly into `out` (zero XSS because
    /// every coordinate and color is formatted from strictly typed numeric values).
    pub fn write_svg_children_into(&self, tint: Option<ColorRgba>, out: &mut String) {
        match &self.repr {
            SvgPictureRepr::Static { words, .. } => {
                SvgPictureView::from_validated_slice(words).write_svg_children_into(tint, out);
            }
            SvgPictureRepr::OwnedWords { words, .. } => {
                SvgPictureView::from_validated_slice(words).write_svg_children_into(tint, out);
            }
            SvgPictureRepr::Shapes(shapes) => {
                for shape in shapes.iter() {
                    let (fill, stroke) = shape.effective_colors(tint);
                    write_shape_into(
                        shape.path.iter().copied(),
                        fill,
                        stroke,
                        shape.stroke_width,
                        shape.fill_rule,
                        out,
                    );
                }
            }
        }
    }

    /// Writes `<path .../>` child elements preserving `Paint::CurrentColor` as
    /// `currentColor` (with `fill-opacity` / `stroke-opacity` when `alpha < 255`).
    pub fn write_svg_children_current_color_into(&self, out: &mut String) {
        match &self.repr {
            SvgPictureRepr::Static { words, .. } => {
                SvgPictureView::from_validated_slice(words)
                    .write_svg_children_current_color_into(out);
            }
            SvgPictureRepr::OwnedWords { words, .. } => {
                SvgPictureView::from_validated_slice(words)
                    .write_svg_children_current_color_into(out);
            }
            SvgPictureRepr::Shapes(shapes) => {
                for shape in shapes.iter() {
                    write_shape_paints_into(
                        shape.path.iter().copied(),
                        shape.fill,
                        shape.stroke,
                        shape.stroke_width,
                        shape.fill_rule,
                        out,
                    );
                }
            }
        }
    }

    /// Emits a self-contained, XSS-safe inline `<svg viewBox="...">...</svg>` HTML fragment.
    pub fn to_inline_svg_html(&self, width: f32, height: f32, tint: Option<ColorRgba>) -> String {
        let mut out = String::with_capacity(128 + self.shape_count() * 64);
        out.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"");
        self.write_view_box_into(&mut out);
        out.push('"');
        if width.is_finite() && width > 0.0 {
            out.push_str(" width=\"");
            write_f32(&mut out, width);
            out.push('"');
        }
        if height.is_finite() && height > 0.0 {
            out.push_str(" height=\"");
            write_f32(&mut out, height);
            out.push('"');
        }
        out.push('>');
        self.write_svg_children_into(tint, &mut out);
        out.push_str("</svg>");
        out
    }

    /// Uniform `xMidYMid meet` transform `(scale, offset_x, offset_y)`; see [`view_box_transform`].
    #[inline]
    pub fn view_box_transform(
        &self,
        dst_x: f32,
        dst_y: f32,
        dst_w: f32,
        dst_h: f32,
    ) -> Option<(f32, f32, f32)> {
        view_box_transform(self.view_box, dst_x, dst_y, dst_w, dst_h)
    }
}

fn words_equal_shapes(words: &[u32], shapes: &[VectorShape]) -> bool {
    let mut iter = SvgPictureView::from_validated_slice(words).shapes();
    for shape in shapes {
        let Some(view) = iter.next() else {
            return false;
        };
        if view.fill() != shape.fill
            || view.stroke() != shape.stroke
            || view.stroke_width() != shape.stroke_width
            || view.fill_rule() != shape.fill_rule
            || view.cmd_count() != shape.path.len()
            || !view.cmds().eq(shape.path.iter().copied())
        {
            return false;
        }
    }
    iter.next().is_none()
}

/// Value equality, O(1) for clones/copies of one picture (render props compare these every render):
/// shared backing or differing hash / viewBox decide without walking any command; mixed word vs
/// shape comparisons walk zero-allocation iterators.
impl PartialEq for SvgPicture {
    fn eq(&self, other: &Self) -> bool {
        if self.ptr_eq(other) {
            return true;
        }
        if self.content_hash != other.content_hash || self.view_box != other.view_box {
            return false;
        }
        match (self.as_words(), other.as_words()) {
            (Some(a), Some(b)) => a == b,
            (Some(w), None) => other.shapes_slice().is_some_and(|s| words_equal_shapes(w, s)),
            (None, Some(w)) => self.shapes_slice().is_some_and(|s| words_equal_shapes(w, s)),
            (None, None) => self.shapes_slice() == other.shapes_slice(),
        }
    }
}

/// Formats one typed [`VectorPathCmd`] into `out`.
#[inline]
pub(crate) fn write_path_cmd_into(cmd: VectorPathCmd, out: &mut String) {
    match cmd {
        VectorPathCmd::MoveTo(x, y) => {
            out.push('M');
            write_f32(out, sanitize_coord(x));
            out.push(' ');
            write_f32(out, sanitize_coord(y));
        }
        VectorPathCmd::LineTo(x, y) => {
            out.push('L');
            write_f32(out, sanitize_coord(x));
            out.push(' ');
            write_f32(out, sanitize_coord(y));
        }
        VectorPathCmd::QuadTo(cx, cy, x, y) => {
            out.push('Q');
            write_f32(out, sanitize_coord(cx));
            out.push(' ');
            write_f32(out, sanitize_coord(cy));
            out.push(' ');
            write_f32(out, sanitize_coord(x));
            out.push(' ');
            write_f32(out, sanitize_coord(y));
        }
        VectorPathCmd::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
            out.push('C');
            write_f32(out, sanitize_coord(c1x));
            out.push(' ');
            write_f32(out, sanitize_coord(c1y));
            out.push(' ');
            write_f32(out, sanitize_coord(c2x));
            out.push(' ');
            write_f32(out, sanitize_coord(c2y));
            out.push(' ');
            write_f32(out, sanitize_coord(x));
            out.push(' ');
            write_f32(out, sanitize_coord(y));
        }
        VectorPathCmd::Close => out.push('Z'),
    }
}

/// Formats typed [`VectorPathCmd`]s as canonical SVG `d="..."` string (injection-free numeric only).
pub fn write_path_data_into(cmds: &[VectorPathCmd], out: &mut String) {
    for (idx, &cmd) in cmds.iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        write_path_cmd_into(cmd, out);
    }
}

#[inline]
fn sanitize_coord(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_SVG_COORD_ABS, MAX_SVG_COORD_ABS)
    } else {
        0.0
    }
}

#[inline]
pub(crate) fn sanitize_view_box(vb: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let vx = if vb.0.is_finite() { vb.0 } else { 0.0 };
    let vy = if vb.1.is_finite() { vb.1 } else { 0.0 };
    let vw = if vb.2.is_finite() && vb.2 > 0.0 { vb.2 } else { 24.0 };
    let vh = if vb.3.is_finite() && vb.3 > 0.0 { vb.3 } else { 24.0 };
    (vx, vy, vw, vh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_svg_html_is_deterministic_and_injection_free() {
        let pic = SvgPicture::from_paths(24.0, 24.0, &["M2 2L22 2L12 22Z"]);
        assert_ne!(pic.content_hash, 0);
        let html = pic.to_inline_svg_html(24.0, 24.0, Some(ColorRgba::rgb(56, 189, 248)));
        assert!(html.starts_with(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" width=\"24\" height=\"24\">"
        ));
        assert!(html.contains("d=\"M2 2 L22 2 L12 22 Z\""));
        assert!(html.contains("fill=\"#38bdf8\""));
        assert!(html.ends_with("</svg>"));
    }
}
