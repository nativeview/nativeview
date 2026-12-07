//! Flat 4-byte-aligned [`FlatResource`] implementation for [`SvgPicture`] in the
//! [`SVG_PICTURE_CODEC_DESC`](crate::SVG_PICTURE_CODEC_DESC) op-stream layout, plus zero-copy
//! [`SvgPictureView`] / [`VectorShapeView`] readers.
//!
//! ```text
//! [op_count, hash_lo, hash_hi, vx, vy, vw, vh, op*]
//! op = MoveTo x y | LineTo x y | QuadTo cx cy x y | CubicTo c1x c1y c2x c2y x y | Close
//!    | PaintPath flags fill_rgba stroke_rgba stroke_width   (paints and resets the current path)
//! ```
//! A `currentColor` paint ([`Paint::CurrentColor`]) sets its `*_CURRENT_COLOR` flag and stores its
//! untinted color (`rgb == 0`, `a` = its opacity), so untinted hosts draw every word as is.
//! `content_hash` is XXH64 over every word after it, so it is a faithful picture identity.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, Key64, Xxh64Hasher};
use nativeview_codec::validate_flat_op_bit_flags;
use nativeview_store::{FlatResource, ValidatedWords};

use crate::desc::{
    op_payload_words, OP_CLOSE, OP_CUBIC_TO, OP_LINE_TO, OP_MOVE_TO, OP_PAINT_PATH, OP_QUAD_TO,
    PAINT_EVEN_ODD, PAINT_FILL, PAINT_FILL_CURRENT_COLOR, PAINT_FLAG_BITS, PAINT_STROKE,
    PAINT_STROKE_CURRENT_COLOR, SVG_PICTURE_CODEC_DESC,
};
use crate::picture::{
    view_box_transform, write_shape_into, write_shape_paints_into, write_view_box_into, FillRule,
    Paint, SvgPicture, VectorPathCmd, VectorShape,
};
use crate::{MAX_SVG_CMDS, MAX_SVG_OPS, MAX_SVG_SHAPES};

/// `[op_count, hash_lo, hash_hi, vx, vy, vw, vh]`.
const HEADER_WORDS: usize = 7;
/// First word covered by `content_hash` (the `viewBox`).
const HASHED_FROM: usize = 3;

/// Zero-copy borrowed view over validated flat [`SvgPicture`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SvgPictureView<'a>(&'a [u32]);

impl<'a> SvgPictureView<'a> {
    /// Canonical flat words backing this view (the cache identity of the picture).
    #[inline(always)]
    pub fn words(self) -> &'a [u32] {
        self.0
    }

    #[inline(always)]
    pub fn content_hash(self) -> u64 {
        u64::from(self.0[1]) | (u64::from(self.0[2]) << 32)
    }

    #[inline(always)]
    pub fn view_box(self) -> (f32, f32, f32, f32) {
        (
            f32::from_bits(self.0[3]),
            f32::from_bits(self.0[4]),
            f32::from_bits(self.0[5]),
            f32::from_bits(self.0[6]),
        )
    }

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

    /// Writes canonical `viewBox` attribute value (`"vx vy vw vh"`) into `out`.
    pub fn write_view_box_into(self, out: &mut String) {
        write_view_box_into(self.view_box(), out);
    }

    /// Writes `<path .../>` child elements directly from the flat slab without allocating.
    pub fn write_svg_children_into(self, tint: Option<ColorRgba>, out: &mut String) {
        for shape in self.shapes() {
            let (fill, stroke) = shape.effective_colors(tint);
            write_shape_into(
                shape.cmds(),
                fill,
                stroke,
                shape.stroke_width(),
                shape.fill_rule(),
                out,
            );
        }
    }

    /// Writes `<path .../>` child elements preserving `Paint::CurrentColor` as
    /// `currentColor` (with `fill-opacity` / `stroke-opacity` when `alpha < 255`) so the enclosing
    /// `<svg>`'s CSS `color` (explicit tint or inherited text color) controls tinting across theme
    /// polarities without rewriting inner HTML.
    pub fn write_svg_children_current_color_into(self, out: &mut String) {
        for shape in self.shapes() {
            write_shape_paints_into(
                shape.cmds(),
                shape.fill(),
                shape.stroke(),
                shape.stroke_width(),
                shape.fill_rule(),
                out,
            );
        }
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

    /// Materializes an owned [`SvgPicture`] from this zero-copy view.
    pub fn to_owned(self) -> SvgPicture {
        let shapes: Vec<VectorShape> = self
            .shapes()
            .map(|s| VectorShape {
                path: Arc::from(s.cmds().collect::<Vec<_>>()),
                fill: s.fill(),
                stroke: s.stroke(),
                stroke_width: s.stroke_width(),
                fill_rule: s.fill_rule(),
            })
            .collect();
        SvgPicture::new(self.view_box(), shapes)
    }
}

/// Zero-copy view of one [`crate::VectorShape`] (its path commands and closing `PaintPath`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VectorShapeView<'a> {
    fill: Option<Paint>,
    stroke: Option<Paint>,
    stroke_width: f32,
    fill_rule: FillRule,
    cmd_count: usize,
    cmd_words: &'a [u32],
}

impl<'a> VectorShapeView<'a> {
    #[inline(always)]
    pub const fn fill(self) -> Option<Paint> {
        self.fill
    }

    #[inline(always)]
    pub const fn stroke(self) -> Option<Paint> {
        self.stroke
    }

    #[inline(always)]
    pub const fn stroke_width(self) -> f32 {
        self.stroke_width
    }

    #[inline(always)]
    pub const fn fill_rule(self) -> FillRule {
        self.fill_rule
    }

    #[inline(always)]
    pub const fn cmd_count(self) -> usize {
        self.cmd_count
    }

    /// Resolves effective `(fill, stroke)` under an optional icon `tint` (see
    /// [`VectorShape::effective_colors`]).
    #[inline(always)]
    pub fn effective_colors(self, tint: Option<ColorRgba>) -> (Option<ColorRgba>, Option<ColorRgba>) {
        crate::picture::effective_colors(self.fill, self.stroke, tint)
    }

    #[inline]
    pub fn cmds(self) -> VectorPathCmdsIter<'a> {
        VectorPathCmdsIter {
            words: self.cmd_words,
            pos: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct VectorShapesIter<'a> {
    words: &'a [u32],
    pos: usize,
}

impl<'a> Iterator for VectorShapesIter<'a> {
    type Item = VectorShapeView<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let start = self.pos;
        let mut cursor = start;
        let mut cmd_count = 0usize;
        loop {
            let tag = *self.words.get(cursor)?;
            let next = cursor + 1 + op_payload_words(tag)?;
            if tag == OP_PAINT_PATH {
                let paint = self.words.get(cursor + 1..next)?;
                self.pos = next;
                let flags = paint[0];
                return Some(VectorShapeView {
                    fill: PaintSlot::FILL.decode(flags, paint[1]),
                    stroke: PaintSlot::STROKE.decode(flags, paint[2]),
                    stroke_width: f32::from_bits(paint[3]),
                    fill_rule: if flags & PAINT_EVEN_ODD != 0 {
                        FillRule::EvenOdd
                    } else {
                        FillRule::NonZero
                    },
                    cmd_count,
                    cmd_words: self.words.get(start..cursor)?,
                });
            }
            cmd_count += 1;
            cursor = next;
        }
    }
}

#[derive(Debug, Clone)]
pub struct VectorPathCmdsIter<'a> {
    words: &'a [u32],
    pos: usize,
}

impl Iterator for VectorPathCmdsIter<'_> {
    type Item = VectorPathCmd;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let tag = *self.words.get(self.pos)?;
        let p = self.pos + 1;
        let end = p + op_payload_words(tag)?;
        let a = self.words.get(p..end)?;
        let f = |i: usize| f32::from_bits(a[i]);
        let cmd = match tag {
            OP_MOVE_TO => VectorPathCmd::MoveTo(f(0), f(1)),
            OP_LINE_TO => VectorPathCmd::LineTo(f(0), f(1)),
            OP_QUAD_TO => VectorPathCmd::QuadTo(f(0), f(1), f(2), f(3)),
            OP_CUBIC_TO => VectorPathCmd::CubicTo(f(0), f(1), f(2), f(3), f(4), f(5)),
            OP_CLOSE => VectorPathCmd::Close,
            _ => return None,
        };
        self.pos = end;
        Some(cmd)
    }
}

/// Where one optional [`Paint`] of a `PaintPath` lives: its presence flag, its `currentColor`
/// flag, and its color word.
#[derive(Clone, Copy)]
struct PaintSlot {
    present: u32,
    current_color: u32,
}

impl PaintSlot {
    const FILL: Self = Self { present: PAINT_FILL, current_color: PAINT_FILL_CURRENT_COLOR };
    const STROKE: Self = Self { present: PAINT_STROKE, current_color: PAINT_STROKE_CURRENT_COLOR };

    /// `(flags, word)`: the slot's flags and the paint's untinted color.
    #[inline]
    fn encode(self, paint: Option<Paint>) -> (u32, u32) {
        paint.map_or((0, 0), |p| {
            let current = if p.is_current_color() { self.current_color } else { 0 };
            (self.present | current, p.resolve(None).to_u32())
        })
    }

    #[inline]
    fn decode(self, flags: u32, word: u32) -> Option<Paint> {
        let color = ColorRgba::from_u32(word);
        (flags & self.present != 0).then_some(if flags & self.current_color != 0 {
            Paint::CurrentColor { alpha: color.a }
        } else {
            Paint::Color(color)
        })
    }

    /// Canonical: an absent paint is all zero, a `currentColor` word carries only alpha.
    #[inline]
    const fn is_canonical(self, flags: u32, word: u32) -> bool {
        if flags & self.present == 0 {
            flags & self.current_color == 0 && word == 0
        } else {
            flags & self.current_color == 0 || word & 0x00FF_FFFF == 0
        }
    }
}

/// Streams the hashed body words (`viewBox`, then every shape's commands and `PaintPath`) of a
/// picture into `sink`: the single encoder behind both [`FlatResource::write_words`] and
/// [`compute_svg_content_hash`].
fn emit_body_words(
    view_box: (f32, f32, f32, f32),
    shapes: &[VectorShape],
    sink: &mut impl FnMut(u32),
) {
    for v in [view_box.0, view_box.1, view_box.2, view_box.3] {
        sink(v.to_bits());
    }
    for shape in shapes {
        for &cmd in shape.path.iter() {
            let (tag, coords) = match cmd {
                VectorPathCmd::MoveTo(x, y) => (OP_MOVE_TO, [x, y, 0.0, 0.0, 0.0, 0.0]),
                VectorPathCmd::LineTo(x, y) => (OP_LINE_TO, [x, y, 0.0, 0.0, 0.0, 0.0]),
                VectorPathCmd::QuadTo(cx, cy, x, y) => (OP_QUAD_TO, [cx, cy, x, y, 0.0, 0.0]),
                VectorPathCmd::CubicTo(a, b, c, d, x, y) => (OP_CUBIC_TO, [a, b, c, d, x, y]),
                VectorPathCmd::Close => (OP_CLOSE, [0.0; 6]),
            };
            sink(tag);
            let arity = op_payload_words(tag).unwrap_or(0);
            coords[..arity].iter().for_each(|c| sink(c.to_bits()));
        }
        let (fill_flags, fill) = PaintSlot::FILL.encode(shape.fill);
        let (stroke_flags, stroke) = PaintSlot::STROKE.encode(shape.stroke);
        let even_odd = if shape.fill_rule == FillRule::EvenOdd { PAINT_EVEN_ODD } else { 0 };
        sink(OP_PAINT_PATH);
        sink(fill_flags | stroke_flags | even_odd);
        sink(fill);
        sink(stroke);
        sink(shape.stroke_width.to_bits());
    }
}

/// Deterministic XXH64 content hash of a picture: the hash of its canonical flat body words.
pub fn compute_svg_content_hash(view_box: (f32, f32, f32, f32), shapes: &[VectorShape]) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    emit_body_words(view_box, shapes, &mut |w| h.update_u32(w));
    h.digest()
}

impl SvgPicture {
    /// Materializes a picture from canonical flat words (e.g. the `static` words
    /// `nativeview_svg_macros::svg_picture!` bakes from an SVG file at compile time); `None` when they
    /// fail [`FlatResource::validate`].
    pub fn from_words(words: &[u32]) -> Option<Self> {
        ValidatedWords::<Self>::try_new(words).map(|w| Self::view(w).to_owned())
    }
}

impl FlatResource for SvgPicture {
    const KIND: Key64 = Key64::of(SVG_PICTURE_CODEC_DESC.kind_name);
    type View<'a> = SvgPictureView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let cmds: usize = self.shapes.iter().map(|s| s.path.len()).sum();
        if self.shapes.len() > MAX_SVG_SHAPES
            || self.shapes.iter().any(|s| s.path.len() > MAX_SVG_CMDS)
            || cmds + self.shapes.len() > MAX_SVG_OPS
        {
            return false;
        }
        let start = out.len();
        out.extend_from_slice(&[
            (cmds + self.shapes.len()) as u32,
            self.content_hash as u32,
            (self.content_hash >> 32) as u32,
        ]);
        emit_body_words(self.view_box, &self.shapes, &mut |w| out.push(w));
        // Producers intern exactly what replicas accept (finite geometry, matching hash).
        if !Self::validate(&out[start..]) {
            out.truncate(start);
            return false;
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let finite = |w: &u32| f32::from_bits(*w).is_finite();
        if words.len() < HEADER_WORDS || !words[3..HEADER_WORDS].iter().all(finite) {
            return false;
        }
        let (vw, vh) = (f32::from_bits(words[5]), f32::from_bits(words[6]));
        let op_count = words[0] as usize;
        if !(vw > 0.0 && vh > 0.0) || op_count > MAX_SVG_OPS {
            return false;
        }
        let (mut pos, mut shapes, mut cmds) = (HEADER_WORDS, 0usize, 0usize);
        for _ in 0..op_count {
            let Some(&tag) = words.get(pos) else {
                return false;
            };
            let Some(payload) = op_payload_words(tag) else {
                return false;
            };
            let next = pos + 1 + payload;
            let Some(args) = words.get(pos + 1..next) else {
                return false;
            };
            if tag == OP_PAINT_PATH {
                let [flags, fill, stroke, width] = [args[0], args[1], args[2], args[3]];
                let width = f32::from_bits(width);
                shapes += 1;
                cmds = 0;
                if !validate_flat_op_bit_flags(PAINT_FLAG_BITS, flags)
                    || !PaintSlot::FILL.is_canonical(flags, fill)
                    || !PaintSlot::STROKE.is_canonical(flags, stroke)
                    || !(width.is_finite() && width >= 0.0)
                    || shapes > MAX_SVG_SHAPES
                {
                    return false;
                }
            } else {
                cmds += 1;
                if cmds > MAX_SVG_CMDS || !args.iter().all(finite) {
                    return false;
                }
            }
            pos = next;
        }
        // Every path is painted: no dangling commands after the last `PaintPath`.
        if pos != words.len() || cmds != 0 {
            return false;
        }
        let mut h = Xxh64Hasher::new(0);
        words[HASHED_FROM..].iter().for_each(|&w| h.update_u32(w));
        h.digest() == (u64::from(words[1]) | (u64::from(words[2]) << 32))
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> SvgPictureView<'_> {
        SvgPictureView(words.as_slice())
    }
}
