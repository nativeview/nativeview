//! Zero-dependency typed vector SVG primitives (`SvgPicture`, `VectorShape`, `VectorPathCmd`,
//! `FillRule`, `SvgItem`), deterministic content hashing for O(1) GPU/raster cache lookup, and
//! XSS-safe inline `<svg>` HTML emission.

use core::mem::size_of;
use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::num::write_f32;
use nativeview_abi::ColorRgba;

use crate::emit::{
    PaintEmitMode, format_hash_prefix, sanitize_view_box, view_box_transform,
    write_items_svg_children_into, write_shapes_svg_children_into, write_view_box_into,
};
use crate::flat::{
    collect_shapes_from_items, compute_svg_content_hash, compute_svg_items_content_hash,
    compute_svg_resource_hash_const, emit_body_words, emit_items_body_words,
    validate_svg_words_const, SvgPictureView,
};
pub use crate::path_parser::{
    parse_svg_path_data, MAX_SVG_PATH_COMMANDS, MAX_SVG_PATH_INPUT_BYTES,
};
pub use crate::shape::{FillRule, Paint, StrokeCap, StrokeJoin, SvgItem, VectorPathCmd, VectorShape};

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
    /// Dynamically authored flat shapes (`SvgPicture::new`, `from_paths`, `from_stroked_paths`).
    Shapes(Arc<[VectorShape]>),
    /// Dynamically authored hierarchical items (`SvgPicture::from_items`, `from_markup` with scopes).
    Items(Arc<[SvgItem]>),
}

fn shape_has_current_color(s: &VectorShape) -> bool {
    s.fill.is_some_and(Paint::is_current_color) || s.stroke.is_some_and(Paint::is_current_color)
}

fn shape_has_defs(s: &VectorShape) -> bool {
    s.fill_gradient.is_some() || s.stroke_gradient.is_some()
}

fn items_meta(items: &[SvgItem]) -> (bool, bool, usize) {
    let mut has_cc = false;
    let mut has_defs = false;
    let mut shapes = 0usize;
    for item in items {
        match item {
            SvgItem::Shape(s) => {
                has_cc |= shape_has_current_color(s);
                has_defs |= shape_has_defs(s);
                shapes += 1;
            }
            SvgItem::Clip { children, .. } => {
                has_defs = true;
                let (cc, _, n) = items_meta(children);
                has_cc |= cc;
                shapes += n;
            }
            SvgItem::Layer { effect, children } => {
                has_defs |= effect.needs_filter_def();
                let (cc, d, n) = items_meta(children);
                has_cc |= cc;
                has_defs |= d;
                shapes += n;
            }
        }
    }
    (has_cc, has_defs, shapes)
}

/// Immutable, content-hashed typed vector picture ready for zero-decode static interning,
/// O(1) GPU/raster caching, and injection-free inline Web `<svg>` emission.
///
/// # Examples
///
/// ```rust
/// use nativeview_svg::SvgPicture;
///
/// let pic = SvgPicture::from_paths(24.0, 24.0, &["M2 2 L22 2 L12 22 Z"]);
/// assert_eq!(pic.view_box, (0.0, 0.0, 24.0, 24.0));
/// assert_eq!(pic.shape_count(), 1);
/// ```
#[derive(Debug, Clone)]
pub struct SvgPicture {
    /// Deterministic XXH64 hash over `view_box` and canonical flat op-stream body words.
    pub content_hash: u64,
    /// Coordinate box `(min_x, min_y, width, height)` matching SVG `viewBox`.
    pub view_box: (f32, f32, f32, f32),
    has_current_color: bool,
    has_defs: bool,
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

    /// Constructs a content-hashed [`SvgPicture`] from a `viewBox` and hierarchical [`SvgItem`]s
    /// (shapes, clip scopes, and opacity/blur/drop-shadow layers).
    pub fn from_items(view_box: (f32, f32, f32, f32), items: impl Into<Vec<SvgItem>>) -> Self {
        let vb = sanitize_view_box(view_box);
        let items_arc: Arc<[SvgItem]> = Arc::from(items.into());
        let content_hash = compute_svg_items_content_hash(vb, &items_arc);
        let (has_current_color, has_defs, _) = items_meta(&items_arc);
        Self {
            content_hash,
            view_box: vb,
            has_current_color,
            has_defs,
            repr: SvgPictureRepr::Items(items_arc),
        }
    }

    pub(crate) fn from_raw_shapes(
        view_box: (f32, f32, f32, f32),
        shapes: Arc<[VectorShape]>,
    ) -> Self {
        let content_hash = compute_svg_content_hash(view_box, &shapes);
        let has_current_color = shapes.iter().any(shape_has_current_color);
        let has_defs = shapes.iter().any(shape_has_defs);
        Self {
            content_hash,
            view_box,
            has_current_color,
            has_defs,
            repr: SvgPictureRepr::Shapes(shapes),
        }
    }

    /// Compile-time constructor borrowing pre-baked canonical flat `nv.res.svg_picture` words
    /// with zero runtime decode, zero rehash, and zero heap allocation.
    ///
    /// Panics (failing const-eval at compile time when used in `const`) if `words` are invalid.
    pub const fn from_static_words_const(words: &'static [u32]) -> Self {
        Self::from_static_words(words).expect("invalid static nv.res.svg_picture words")
    }

    /// Borrowed `const fn` constructor over canonical flat `nv.res.svg_picture` words; `None` when
    /// `words` fail structural, flag, or hash validation.
    pub const fn from_static_words(words: &'static [u32]) -> Option<Self> {
        let Some(meta) = validate_svg_words_const(words) else {
            return None;
        };
        Some(Self::static_picture(
            words,
            compute_svg_resource_hash_const(words),
            meta.has_current_color,
            meta.has_defs,
        ))
    }

    /// Constructs a static picture from the macro's validated resource and paint metadata.
    #[doc(hidden)]
    pub const fn from_baked_words(
        proof: crate::BakedSvgWords,
        has_current_color: bool,
        has_defs: bool,
    ) -> Self {
        Self::static_picture(proof.as_slice(), proof.hash(), has_current_color, has_defs)
    }

    const fn static_picture(
        words: &'static [u32],
        resource_hash: u64,
        has_current_color: bool,
        has_defs: bool,
    ) -> Self {
        let view = SvgPictureView::from_validated_slice(words);
        Self {
            content_hash: view.content_hash(),
            view_box: view.view_box(),
            has_current_color,
            has_defs,
            repr: SvgPictureRepr::Static { words, resource_hash },
        }
    }

    /// Validates and wraps canonical flat `nv.res.svg_picture` words without decoding them into
    /// intermediate `Vec<VectorShape>` allocations; `None` when they fail validation.
    pub fn from_words(words: &[u32]) -> Option<Self> {
        let meta = validate_svg_words_const(words)?;
        Some(Self::from_prevalidated_owned_words(
            meta.content_hash,
            meta.view_box,
            meta.has_current_color,
            meta.has_defs,
            Arc::from(words),
        ))
    }

    pub(crate) fn from_prevalidated_owned_words(
        content_hash: u64,
        view_box: (f32, f32, f32, f32),
        has_current_color: bool,
        has_defs: bool,
        words: Arc<[u32]>,
    ) -> Self {
        let resource_hash = compute_svg_resource_hash_const(&words);
        Self {
            content_hash,
            view_box,
            has_current_color,
            has_defs,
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
            SvgPictureRepr::Shapes(_) | SvgPictureRepr::Items(_) => None,
        }
    }

    #[inline]
    pub(crate) fn shapes_slice(&self) -> Option<&[VectorShape]> {
        match &self.repr {
            SvgPictureRepr::Shapes(s) => Some(s),
            SvgPictureRepr::Static { .. }
            | SvgPictureRepr::OwnedWords { .. }
            | SvgPictureRepr::Items(_) => None,
        }
    }

    #[inline]
    pub(crate) fn items_slice(&self) -> Option<&[SvgItem]> {
        match &self.repr {
            SvgPictureRepr::Items(items) => Some(items),
            SvgPictureRepr::Static { .. }
            | SvgPictureRepr::OwnedWords { .. }
            | SvgPictureRepr::Shapes(_) => None,
        }
    }

    /// `true` when at least one shape uses [`Paint::CurrentColor`]; `false` pictures are
    /// tint-invariant.
    #[inline(always)]
    pub const fn has_current_color(&self) -> bool {
        self.has_current_color
    }

    /// `true` when this picture contains any gradient, clip path, or filter layer (`blur`/`drop_shadow`)
    /// requiring `<defs>` in inline SVG output.
    #[inline(always)]
    pub const fn has_defs(&self) -> bool {
        self.has_defs
    }

    /// Borrowed view if this picture is backed by pre-validated flat words.
    #[inline]
    pub fn as_view(&self) -> Option<SvgPictureView<'_>> {
        self.as_words().map(SvgPictureView::from_validated_slice)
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
            SvgPictureRepr::OwnedWords { .. }
            | SvgPictureRepr::Shapes(_)
            | SvgPictureRepr::Items(_) => None,
        }
    }

    /// Returns the picture's shapes in draw order (borrowed for [`Self::new`], decoded on demand
    /// for word-backed or item-backed pictures). Hot rendering and `NodeStore` interning read the
    /// flat words directly without calling this.
    pub fn shapes(&self) -> Cow<'_, [VectorShape]> {
        match &self.repr {
            SvgPictureRepr::Shapes(s) => Cow::Borrowed(s),
            SvgPictureRepr::Items(items) => {
                let mut out = Vec::new();
                collect_shapes_from_items(items, &mut out);
                Cow::Owned(out)
            }
            SvgPictureRepr::Static { words, .. } => {
                Cow::Owned(SvgPictureView::from_validated_slice(words).decode_shapes())
            }
            SvgPictureRepr::OwnedWords { words, .. } => {
                Cow::Owned(SvgPictureView::from_validated_slice(words).decode_shapes())
            }
        }
    }

    /// Returns the picture's structured [`SvgItem`] scene tree (borrowed for [`Self::from_items`],
    /// decoded on demand for word-backed or flat-shape pictures).
    pub fn items(&self) -> Cow<'_, [SvgItem]> {
        match &self.repr {
            SvgPictureRepr::Items(items) => Cow::Borrowed(items),
            SvgPictureRepr::Shapes(shapes) => {
                Cow::Owned(shapes.iter().cloned().map(SvgItem::Shape).collect())
            }
            SvgPictureRepr::Static { words, .. } => {
                Cow::Owned(SvgPictureView::from_validated_slice(words).decode_items())
            }
            SvgPictureRepr::OwnedWords { words, .. } => {
                Cow::Owned(SvgPictureView::from_validated_slice(words).decode_items())
            }
        }
    }

    /// Number of painted shapes in this picture.
    pub fn shape_count(&self) -> usize {
        match &self.repr {
            SvgPictureRepr::Shapes(s) => s.len(),
            SvgPictureRepr::Items(items) => items_meta(items).2,
            SvgPictureRepr::Static { words, .. } => {
                SvgPictureView::from_validated_slice(words).shapes().count()
            }
            SvgPictureRepr::OwnedWords { words, .. } => {
                SvgPictureView::from_validated_slice(words).shapes().count()
            }
        }
    }

    /// Estimated total memory footprint in bytes (struct + owned heap buffers/trees).
    pub(crate) fn estimated_heap_bytes(&self) -> usize {
        let base = size_of::<Self>();
        let payload = match &self.repr {
            SvgPictureRepr::Static { words, .. } => {
                words.len().saturating_mul(size_of::<u32>())
            }
            SvgPictureRepr::OwnedWords { words, .. } => {
                words.len().saturating_mul(size_of::<u32>())
            }
            SvgPictureRepr::Shapes(shapes) => {
                let mut bytes = shapes.len().saturating_mul(size_of::<VectorShape>());
                for s in shapes.iter() {
                    bytes = bytes.saturating_add(s.extra_heap_bytes());
                }
                bytes
            }
            SvgPictureRepr::Items(items) => crate::shape::items_estimated_heap_bytes(items),
        };
        base.saturating_add(payload)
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
                (!cmds.is_empty())
                    .then(|| VectorShape::stroked(cmds, Paint::CURRENT_COLOR, stroke_width))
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
            (SvgPictureRepr::Items(a), SvgPictureRepr::Items(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// Writes canonical `viewBox` attribute value (`"vx vy vw vh"`) into `out`.
    pub fn write_view_box_into(&self, out: &mut String) {
        write_view_box_into(self.view_box, out);
    }

    /// Writes inline SVG child elements (including `<defs>` when [`Self::has_defs`] is true)
    /// using the deterministic content-hash prefix `nv-{content_hash:016x}`.
    pub fn write_svg_children_into(&self, tint: Option<ColorRgba>, out: &mut String) {
        let mut buf = [0u8; 19];
        let prefix = if self.has_defs {
            format_hash_prefix(self.content_hash, &mut buf)
        } else {
            ""
        };
        self.write_svg_children_with_prefix_into(tint, prefix, out);
    }

    /// Writes inline SVG child elements using caller-supplied `id_prefix` for `<defs>` IDs.
    pub fn write_svg_children_with_prefix_into(
        &self,
        tint: Option<ColorRgba>,
        id_prefix: &str,
        out: &mut String,
    ) {
        match &self.repr {
            SvgPictureRepr::Static { words, .. } => {
                SvgPictureView::from_validated_slice(words)
                    .write_svg_children_with_prefix_into(tint, id_prefix, out);
            }
            SvgPictureRepr::OwnedWords { words, .. } => {
                SvgPictureView::from_validated_slice(words)
                    .write_svg_children_with_prefix_into(tint, id_prefix, out);
            }
            SvgPictureRepr::Shapes(shapes) => {
                write_shapes_svg_children_into(
                    shapes,
                    self.has_defs,
                    PaintEmitMode::Inline(tint),
                    id_prefix,
                    out,
                );
            }
            SvgPictureRepr::Items(items) => {
                write_items_svg_children_into(
                    items,
                    self.view_box,
                    self.has_defs,
                    PaintEmitMode::Inline(tint),
                    id_prefix,
                    out,
                );
            }
        }
    }

    /// Writes inline SVG child elements preserving `Paint::CurrentColor` as
    /// `var(--nv-svg-tint,currentColor)`, using a content-hash prefix for `<defs>` IDs.
    pub fn write_svg_children_current_color_into(&self, out: &mut String) {
        let mut buf = [0u8; 19];
        let prefix = if self.has_defs {
            format_hash_prefix(self.content_hash, &mut buf)
        } else {
            ""
        };
        self.write_svg_children_current_color_with_prefix_into(prefix, out);
    }

    /// Writes inline SVG child elements preserving `Paint::CurrentColor`, using caller-supplied
    /// `id_prefix` for `<defs>` IDs.
    pub fn write_svg_children_current_color_with_prefix_into(
        &self,
        id_prefix: &str,
        out: &mut String,
    ) {
        match &self.repr {
            SvgPictureRepr::Static { words, .. } => {
                SvgPictureView::from_validated_slice(words)
                    .write_svg_children_current_color_with_prefix_into(id_prefix, out);
            }
            SvgPictureRepr::OwnedWords { words, .. } => {
                SvgPictureView::from_validated_slice(words)
                    .write_svg_children_current_color_with_prefix_into(id_prefix, out);
            }
            SvgPictureRepr::Shapes(shapes) => {
                write_shapes_svg_children_into(
                    shapes,
                    self.has_defs,
                    PaintEmitMode::CssVar,
                    id_prefix,
                    out,
                );
            }
            SvgPictureRepr::Items(items) => {
                write_items_svg_children_into(
                    items,
                    self.view_box,
                    self.has_defs,
                    PaintEmitMode::CssVar,
                    id_prefix,
                    out,
                );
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

fn body_words_match(words: &[u32], stream: impl FnOnce(&mut dyn FnMut(u32))) -> bool {
    let expected = &words[3..];
    let mut idx = 0usize;
    let mut ok = true;
    stream(&mut |w| {
        if ok {
            if idx < expected.len() && expected[idx] == w {
                idx += 1;
            } else {
                ok = false;
            }
        }
    });
    ok && idx == expected.len()
}

/// Value equality, O(1) for clones/copies of one picture (render props compare these every render):
/// shared backing or differing hash / viewBox decide without walking any command; mixed repr
/// comparisons stream canonical words with zero allocation.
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
            (Some(w), None) => match &other.repr {
                SvgPictureRepr::Shapes(s) => {
                    body_words_match(w, |sink| emit_body_words(other.view_box, s, &mut |x| sink(x)))
                }
                SvgPictureRepr::Items(items) => body_words_match(w, |sink| {
                    emit_items_body_words(other.view_box, items, &mut |x| sink(x))
                }),
                _ => false,
            },
            (None, Some(w)) => match &self.repr {
                SvgPictureRepr::Shapes(s) => {
                    body_words_match(w, |sink| emit_body_words(self.view_box, s, &mut |x| sink(x)))
                }
                SvgPictureRepr::Items(items) => body_words_match(w, |sink| {
                    emit_items_body_words(self.view_box, items, &mut |x| sink(x))
                }),
                _ => false,
            },
            (None, None) => match (&self.repr, &other.repr) {
                (SvgPictureRepr::Shapes(a), SvgPictureRepr::Shapes(b)) => a == b,
                (SvgPictureRepr::Items(a), SvgPictureRepr::Items(b)) => a == b,
                _ => self.items() == other.items(),
            },
        }
    }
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
        assert!(!html.contains("<defs>"));
        assert!(html.ends_with("</svg>"));
    }
}
