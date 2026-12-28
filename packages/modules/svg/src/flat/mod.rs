//! Flat 4-byte-aligned [`FlatResource`] implementation for [`SvgPicture`] in the
//! [`SVG_PICTURE_CODEC_DESC`](crate::SVG_PICTURE_CODEC_DESC) op-stream layout, plus zero-copy
//! [`SvgPictureView`] / [`VectorShapeView`] / [`SvgOpIter`] readers.
//!
//! ```text
//! [op_count, hash_lo, hash_hi, vx, vy, vw, vh, op*]
//! op = MoveTo | LineTo | QuadTo | CubicTo | Close | PaintPath
//!    | BeginLinearGradient | BeginRadialGradient | GradientStop
//!    | StrokeDashPair | StrokeDashOffset | PushClip | PopClip | PushLayer | PopLayer
//! ```

mod encode;
mod stream;
mod validate;

use std::sync::Arc;

use nativeview_abi::{ColorRgba, Key64};
use nativeview_store::{FlatResource, PrevalidatedWords, ValidatedWords};

use crate::desc::{
    op_payload_words, OP_BEGIN_LINEAR_GRADIENT, OP_BEGIN_RADIAL_GRADIENT, OP_CLOSE, OP_CUBIC_TO,
    OP_LINE_TO, OP_MOVE_TO, OP_PAINT_PATH, OP_POP_CLIP, OP_POP_LAYER, OP_PUSH_CLIP, OP_PUSH_LAYER,
    OP_QUAD_TO, OP_SET_LAYER_MORPHOLOGY, PAINT_EVEN_ODD, PAINT_FILL, PAINT_FILL_CURRENT_COLOR,
    PAINT_FILL_GRADIENT, PAINT_STROKE, PAINT_STROKE_CURRENT_COLOR, PAINT_STROKE_GRADIENT,
    SVG_PICTURE_CODEC_DESC,
};
use crate::emit::{
    PaintEmitMode, format_hash_prefix, view_box_transform, write_ops_svg_body_into,
    write_ops_svg_children_into, write_ops_svg_defs_inner_into, write_view_box_into,
};
use crate::picture::SvgPicture;
use crate::shape::{FillRule, Paint, StrokeCap, StrokeJoin, SvgItem, VectorPathCmd, VectorShape};
use crate::{MAX_SVG_CMDS, MAX_SVG_OPS, MAX_SVG_SHAPES};

pub use encode::{compute_svg_content_hash, compute_svg_items_content_hash};
pub(crate) use encode::{
    count_items_ops, count_shapes_ops, emit_body_words, emit_items_body_words,
};
pub use stream::{SvgOpIter, SvgOpVisitor, SvgStreamOp};
pub(crate) use stream::{collect_shapes_from_items, decode_items_from_ops};
pub(crate) use validate::{compute_svg_resource_hash_const, validate_svg_words_const};

/// `[op_count, hash_lo, hash_hi, vx, vy, vw, vh]`.
pub(crate) const HEADER_WORDS: usize = 7;
/// First word covered by `content_hash` (the `viewBox`).
pub(crate) const HASHED_FROM: usize = 3;
/// Stable `FlatResource::KIND` for `SvgPicture` (`Key64::of("nv.res.svg_picture")`).
pub(crate) const SVG_PICTURE_KIND: Key64 = Key64::of(SVG_PICTURE_CODEC_DESC.kind_name);

/// Zero-copy borrowed view over validated flat [`SvgPicture`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SvgPictureView<'a>(&'a [u32]);

impl<'a> SvgPictureView<'a> {
    /// Internal constructor for words already validated by `validate_svg_words_const`.
    #[inline(always)]
    pub(crate) const fn from_validated_slice(words: &'a [u32]) -> Self {
        Self(words)
    }

    /// Canonical flat words backing this view (the cache identity of the picture).
    #[inline(always)]
    pub fn words(self) -> &'a [u32] {
        self.0
    }

    /// Deterministic XXH64 content hash stored in the picture header.
    #[inline(always)]
    pub const fn content_hash(self) -> u64 {
        self.0[1] as u64 | ((self.0[2] as u64) << 32)
    }

    /// Coordinate box `(min_x, min_y, width, height)` stored in the picture header.
    #[inline(always)]
    pub const fn view_box(self) -> (f32, f32, f32, f32) {
        (
            f32::from_bits(self.0[3]),
            f32::from_bits(self.0[4]),
            f32::from_bits(self.0[5]),
            f32::from_bits(self.0[6]),
        )
    }

    /// Returns a zero-allocation iterator over every [`SvgStreamOp`] in canonical stream order.
    #[inline]
    pub fn ops(self) -> SvgOpIter<'a> {
        SvgOpIter {
            words: &self.0[HEADER_WORDS..],
            pos: 0,
        }
    }

    /// Replays every [`SvgStreamOp`] into `visitor` with zero heap allocation.
    #[inline]
    pub fn visit_ops(self, visitor: &mut impl SvgOpVisitor) {
        for op in self.ops() {
            visitor.on_op(op);
        }
    }

    /// Returns a zero-allocation iterator over every [`VectorShapeView`] in draw order.
    #[inline]
    pub fn shapes(self) -> VectorShapesIter<'a> {
        VectorShapesIter {
            words: &self.0[HEADER_WORDS..],
            pos: 0,
        }
    }

    /// `true` when at least one shape uses [`Paint::CurrentColor`] for its fill or stroke.
    #[inline]
    pub fn has_current_color(self) -> bool {
        self.shapes().any(|s| {
            s.fill().is_some_and(Paint::is_current_color)
                || s.stroke().is_some_and(Paint::is_current_color)
        })
    }

    /// `true` when the picture contains any gradient, clip path, or filter layer (`blur`/`drop_shadow`)
    /// requiring `<defs>` in inline SVG emission.
    #[inline]
    pub fn has_defs(self) -> bool {
        let words = &self.0[HEADER_WORDS..];
        let mut pos = 0usize;
        while pos < words.len() {
            let tag = words[pos];
            match tag {
                OP_BEGIN_LINEAR_GRADIENT
                | OP_BEGIN_RADIAL_GRADIENT
                | OP_PUSH_CLIP
                | OP_SET_LAYER_MORPHOLOGY => return true,
                OP_PUSH_LAYER => {
                    let blur = f32::from_bits(words[pos + 2]);
                    let shadow_a = (words[pos + 6] >> 24) as u8;
                    if blur > 0.0 || shadow_a > 0 {
                        return true;
                    }
                }
                _ => {}
            }
            let Some(payload) = op_payload_words(tag) else {
                break;
            };
            pos += 1 + payload;
        }
        false
    }

    /// Writes canonical `viewBox` attribute value (`"vx vy vw vh"`) into `out`.
    pub fn write_view_box_into(self, out: &mut String) {
        write_view_box_into(self.view_box(), out);
    }

    /// Writes inline SVG child elements directly from the flat slab using a deterministic
    /// content-hash prefix (`nv-{content_hash:016x}`) for `<defs>` IDs.
    pub fn write_svg_children_into(self, tint: Option<ColorRgba>, out: &mut String) {
        let mut buf = [0u8; 19];
        let prefix = if self.has_defs() {
            format_hash_prefix(self.content_hash(), &mut buf)
        } else {
            ""
        };
        self.write_svg_children_with_prefix_into(tint, prefix, out);
    }

    /// Writes inline SVG child elements using caller-supplied `id_prefix` for `<defs>` IDs.
    pub fn write_svg_children_with_prefix_into(
        self,
        tint: Option<ColorRgba>,
        id_prefix: &str,
        out: &mut String,
    ) {
        write_ops_svg_children_into(self, PaintEmitMode::Inline(tint), id_prefix, out);
    }

    /// Writes only the inner `<defs>` definitions (without `<defs>` / `</defs>` tags) using
    /// caller-supplied `id_prefix`, for hosts that hoist and deduplicate definitions into a single
    /// document-level `<defs>` block.
    pub fn write_svg_defs_with_prefix_into(self, id_prefix: &str, out: &mut String) {
        write_ops_svg_defs_inner_into(self, id_prefix, out);
    }

    /// Writes only the SVG body elements (excluding `<defs>`) using caller-supplied `id_prefix`
    /// and resolved `tint`, paired with [`Self::write_svg_defs_with_prefix_into`].
    pub fn write_svg_body_with_prefix_into(
        self,
        tint: Option<ColorRgba>,
        id_prefix: &str,
        out: &mut String,
    ) {
        write_ops_svg_body_into(self, PaintEmitMode::Inline(tint), id_prefix, out);
    }

    /// Writes inline SVG child elements preserving `Paint::CurrentColor` as
    /// `var(--nv-svg-tint,currentColor)`, using a content-hash prefix for `<defs>` IDs.
    pub fn write_svg_children_current_color_into(self, out: &mut String) {
        let mut buf = [0u8; 19];
        let prefix = if self.has_defs() {
            format_hash_prefix(self.content_hash(), &mut buf)
        } else {
            ""
        };
        self.write_svg_children_current_color_with_prefix_into(prefix, out);
    }

    /// Writes inline SVG child elements preserving `Paint::CurrentColor`, using caller-supplied
    /// `id_prefix` for `<defs>` IDs (avoids `url(#...)` collisions across duplicate DOM nodes).
    pub fn write_svg_children_current_color_with_prefix_into(
        self,
        id_prefix: &str,
        out: &mut String,
    ) {
        write_ops_svg_children_into(self, PaintEmitMode::CssVar, id_prefix, out);
    }

    /// Uniform `xMidYMid meet` transform `(scale, offset_x, offset_y)`; see [`view_box_transform`].
    #[inline]
    pub fn view_box_transform(
        self,
        dst_x: f32,
        dst_y: f32,
        dst_w: f32,
        dst_h: f32,
    ) -> Option<(f32, f32, f32)> {
        view_box_transform(self.view_box(), dst_x, dst_y, dst_w, dst_h)
    }

    /// Materializes an owned [`SvgPicture`] from this zero-copy view without decoding into
    /// intermediate `Vec<VectorShape>` allocations.
    pub fn to_owned(self) -> SvgPicture {
        SvgPicture::from_prevalidated_owned_words(
            self.content_hash(),
            self.view_box(),
            self.has_current_color(),
            self.has_defs(),
            Arc::from(self.0),
        )
    }

    /// Materializes the structured [`SvgItem`] tree for inspection APIs (`SvgPicture::items`).
    pub(crate) fn decode_items(self) -> Vec<SvgItem> {
        decode_items_from_ops(self.ops())
    }

    /// Materializes decoded [`VectorShape`]s in draw order for inspection APIs (`SvgPicture::shapes`).
    pub(crate) fn decode_shapes(self) -> Vec<VectorShape> {
        let items = self.decode_items();
        let mut shapes = Vec::new();
        collect_shapes_from_items(&items, &mut shapes);
        shapes
    }
}

/// Zero-copy view of one [`crate::VectorShape`] (its path commands and closing `PaintPath`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VectorShapeView<'a> {
    fill: Option<Paint>,
    stroke: Option<Paint>,
    fill_gradient: bool,
    stroke_gradient: bool,
    stroke_width: f32,
    stroke_cap: StrokeCap,
    stroke_join: StrokeJoin,
    fill_rule: FillRule,
    cmd_count: usize,
    cmd_words: &'a [u32],
}

impl<'a> VectorShapeView<'a> {
    /// Returns the shape's optional solid or `currentColor` fill paint.
    #[inline(always)]
    pub const fn fill(self) -> Option<Paint> {
        self.fill
    }

    /// Returns the shape's optional solid or `currentColor` stroke paint.
    #[inline(always)]
    pub const fn stroke(self) -> Option<Paint> {
        self.stroke
    }

    /// Returns `true` when this shape's fill uses a gradient paint server.
    #[inline(always)]
    pub const fn has_fill_gradient(self) -> bool {
        self.fill_gradient
    }

    /// Returns `true` when this shape's stroke uses a gradient paint server.
    #[inline(always)]
    pub const fn has_stroke_gradient(self) -> bool {
        self.stroke_gradient
    }

    /// Returns the stroke width in `viewBox` units.
    #[inline(always)]
    pub const fn stroke_width(self) -> f32 {
        self.stroke_width
    }

    /// Returns the stroke line-cap style.
    #[inline(always)]
    pub const fn stroke_cap(self) -> StrokeCap {
        self.stroke_cap
    }

    /// Returns the stroke line-join style.
    #[inline(always)]
    pub const fn stroke_join(self) -> StrokeJoin {
        self.stroke_join
    }

    /// Returns the polygon fill rule.
    #[inline(always)]
    pub const fn fill_rule(self) -> FillRule {
        self.fill_rule
    }

    /// Returns the number of path commands belonging to this shape.
    #[inline(always)]
    pub const fn cmd_count(self) -> usize {
        self.cmd_count
    }

    /// Resolves effective `(fill, stroke)` under an optional icon `tint` (see
    /// [`VectorShape::effective_colors`]).
    #[inline(always)]
    pub fn effective_colors(self, tint: Option<ColorRgba>) -> (Option<ColorRgba>, Option<ColorRgba>) {
        crate::shape::effective_colors(self.fill, self.stroke, tint)
    }

    /// Returns a zero-allocation iterator over this shape's [`VectorPathCmd`]s.
    #[inline]
    pub fn cmds(self) -> VectorPathCmdsIter<'a> {
        VectorPathCmdsIter {
            words: self.cmd_words,
            pos: 0,
        }
    }
}

/// Zero-allocation iterator yielding [`VectorShapeView`]s in draw order from an [`SvgPictureView`].
#[derive(Debug, Clone)]
pub struct VectorShapesIter<'a> {
    words: &'a [u32],
    pos: usize,
}

impl<'a> Iterator for VectorShapesIter<'a> {
    type Item = VectorShapeView<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut start = self.pos;
        let mut cursor = start;
        let mut cmd_count = 0usize;
        loop {
            let tag = *self.words.get(cursor)?;
            let next = cursor + 1 + op_payload_words(tag)?;
            match tag {
                OP_MOVE_TO | OP_LINE_TO | OP_QUAD_TO | OP_CUBIC_TO | OP_CLOSE => {
                    cmd_count += 1;
                }
                OP_PUSH_CLIP => {
                    // Preceding path commands belonged to the clip path, not the next shape.
                    start = next;
                    cmd_count = 0;
                }
                OP_POP_CLIP | OP_PUSH_LAYER | OP_POP_LAYER => {
                    if cmd_count == 0 {
                        start = next;
                    }
                }
                OP_PAINT_PATH => {
                    let paint = self.words.get(cursor + 1..next)?;
                    self.pos = next;
                    let flags = paint[0];
                    let fill_gradient = (flags & PAINT_FILL_GRADIENT) != 0;
                    let stroke_gradient = (flags & PAINT_STROKE_GRADIENT) != 0;
                    return Some(VectorShapeView {
                        fill: if fill_gradient {
                            None
                        } else {
                            PaintSlot::FILL.decode(flags, paint[1])
                        },
                        stroke: if stroke_gradient {
                            None
                        } else {
                            PaintSlot::STROKE.decode(flags, paint[2])
                        },
                        fill_gradient,
                        stroke_gradient,
                        stroke_width: f32::from_bits(paint[3]),
                        stroke_cap: StrokeCap::try_from_u8(((flags >> 5) & 0b11) as u8)
                            .unwrap_or(StrokeCap::Round),
                        stroke_join: StrokeJoin::try_from_u8(((flags >> 7) & 0b11) as u8)
                            .unwrap_or(StrokeJoin::Round),
                        fill_rule: if (flags & PAINT_EVEN_ODD) != 0 {
                            FillRule::EvenOdd
                        } else {
                            FillRule::NonZero
                        },
                        cmd_count,
                        cmd_words: self.words.get(start..cursor)?,
                    });
                }
                _ => {}
            }
            cursor = next;
        }
    }
}

/// Zero-allocation iterator yielding [`VectorPathCmd`]s from a [`VectorShapeView`].
#[derive(Debug, Clone)]
pub struct VectorPathCmdsIter<'a> {
    pub(crate) words: &'a [u32],
    pub(crate) pos: usize,
}

impl Iterator for VectorPathCmdsIter<'_> {
    type Item = VectorPathCmd;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let tag = *self.words.get(self.pos)?;
            let p = self.pos + 1;
            let end = p + op_payload_words(tag)?;
            let a = self.words.get(p..end)?;
            self.pos = end;
            let f = |i: usize| f32::from_bits(a[i]);
            let cmd = match tag {
                OP_MOVE_TO => VectorPathCmd::MoveTo(f(0), f(1)),
                OP_LINE_TO => VectorPathCmd::LineTo(f(0), f(1)),
                OP_QUAD_TO => VectorPathCmd::QuadTo(f(0), f(1), f(2), f(3)),
                OP_CUBIC_TO => VectorPathCmd::CubicTo(f(0), f(1), f(2), f(3), f(4), f(5)),
                OP_CLOSE => VectorPathCmd::Close,
                _ => continue,
            };
            return Some(cmd);
        }
    }
}

/// Where one optional [`Paint`] of a `PaintPath` lives: its presence flag, its `currentColor`
/// flag, and its color word.
#[derive(Clone, Copy)]
pub(crate) struct PaintSlot {
    present: u32,
    current_color: u32,
}

impl PaintSlot {
    pub(crate) const FILL: Self = Self {
        present: PAINT_FILL,
        current_color: PAINT_FILL_CURRENT_COLOR,
    };
    pub(crate) const STROKE: Self = Self {
        present: PAINT_STROKE,
        current_color: PAINT_STROKE_CURRENT_COLOR,
    };

    /// `(flags, word)`: the slot's flags and the paint's untinted color.
    #[inline]
    pub(crate) fn encode(self, paint: Option<Paint>) -> (u32, u32) {
        paint.map_or((0, 0), |p| {
            let current = if p.is_current_color() {
                self.current_color
            } else {
                0
            };
            (self.present | current, p.resolve(None).to_u32())
        })
    }

    #[inline]
    pub(crate) fn decode(self, flags: u32, word: u32) -> Option<Paint> {
        let color = ColorRgba::from_u32(word);
        (flags & self.present != 0).then_some(if flags & self.current_color != 0 {
            Paint::CurrentColor { alpha: color.a }
        } else {
            Paint::Color(color)
        })
    }
}

impl FlatResource for SvgPicture {
    const KIND: Key64 = SVG_PICTURE_KIND;
    type View<'a> = SvgPictureView<'a>;

    #[inline]
    fn validated_words_with_hash(&self) -> Option<PrevalidatedWords<'_, Self>> {
        self.prevalidated_words_and_hash().map(|(words, hash)| {
            // SAFETY: `Static` and `OwnedWords` representations are only constructed from words
            // validated by `validate_svg_words_const` (whose `MAX_SVG_OPS` bound is statically
            // proven `<= MAX_RESOURCE_WORDS` in `validate.rs`), with `hash` computed via
            // `compute_svg_resource_hash_const(words)` matching `xxh64(le_bytes, Self::KIND.0)`,
            // and `SvgPicture` embeds zero child resources.
            unsafe { PrevalidatedWords::new_unchecked(words, hash) }
        })
    }

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if let Some((words, _)) = self.prevalidated_words_and_hash() {
            out.extend_from_slice(words);
            return true;
        }
        if let Some(shapes) = self.shapes_slice() {
            let ops = count_shapes_ops(shapes);
            if shapes.len() > MAX_SVG_SHAPES
                || shapes.iter().any(|s| s.path.len() > MAX_SVG_CMDS)
                || ops > MAX_SVG_OPS
            {
                return false;
            }
            let start = out.len();
            out.extend_from_slice(&[
                ops as u32,
                self.content_hash as u32,
                (self.content_hash >> 32) as u32,
            ]);
            emit_body_words(self.view_box, shapes, &mut |w| out.push(w));
            if !Self::validate(&out[start..]) {
                out.truncate(start);
                return false;
            }
            return true;
        }
        if let Some(items) = self.items_slice() {
            let (ops, shapes) = count_items_ops(items);
            if shapes > MAX_SVG_SHAPES || ops > MAX_SVG_OPS {
                return false;
            }
            let start = out.len();
            out.extend_from_slice(&[
                ops as u32,
                self.content_hash as u32,
                (self.content_hash >> 32) as u32,
            ]);
            emit_items_body_words(self.view_box, items, &mut |w| out.push(w));
            if !Self::validate(&out[start..]) {
                out.truncate(start);
                return false;
            }
            return true;
        }
        false
    }

    #[inline]
    fn validate(words: &[u32]) -> bool {
        validate_svg_words_const(words).is_some()
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> SvgPictureView<'_> {
        SvgPictureView(words.as_slice())
    }
}

#[cfg(test)]
mod morphology_defs_tests {
    use super::*;
    use crate::{LayerEffect, MorphologyEffect, MorphologyOperator, SvgItem, VectorPathCmd, VectorShape};

    fn assert_standalone_morphology_owned_matches_flat(op: MorphologyOperator, expected_op_attr: &str) {
        let shape = VectorShape::filled(
            vec![
                VectorPathCmd::MoveTo(2.0, 2.0),
                VectorPathCmd::LineTo(20.0, 2.0),
                VectorPathCmd::LineTo(20.0, 20.0),
                VectorPathCmd::Close,
            ],
            Paint::Color(ColorRgba::rgba(255, 0, 0, 255)),
        );
        let pic = SvgPicture::from_items(
            (0.0, 0.0, 24.0, 24.0),
            vec![SvgItem::Layer {
                effect: LayerEffect {
                    morphology: Some(MorphologyEffect::new(op, 1.5, 2.0)),
                    ..LayerEffect::default()
                },
                children: Arc::from([SvgItem::Shape(shape)]),
            }],
        );
        let mut owned = String::new();
        pic.write_svg_children_into(None, &mut owned);
        let mut words = Vec::new();
        assert!(pic.write_words(&mut words), "morphology picture must encode cleanly");
        assert!(SvgPicture::validate(&words), "encoded morphology words must validate");
        let view = SvgPictureView::from_validated_slice(&words);
        assert!(view.has_defs(), "morphology-only flat picture must report has_defs() == true");
        let mut flat = String::new();
        view.write_svg_children_into(None, &mut flat);
        assert_eq!(flat, owned, "flat and owned morphology SVG output must match identically");
        assert!(flat.contains("<defs><filter id=\""), "missing <defs><filter>: {flat}");
        assert!(flat.contains(expected_op_attr), "missing feMorphology op {expected_op_attr}: {flat}");
        assert!(flat.contains("filter=\"url(#"), "missing filter reference: {flat}");
    }

    #[test]
    fn standalone_morphology_erode_and_dilate_emit_defs_and_match_owned() {
        assert_standalone_morphology_owned_matches_flat(MorphologyOperator::Erode, "operator=\"erode\"");
        assert_standalone_morphology_owned_matches_flat(MorphologyOperator::Dilate, "operator=\"dilate\"");
    }
}
