//! Flat-buffer [`FlatResource`] serialization (`nv.res.box_shape`) and zero-copy borrowed views
//! ([`BoxShapeView`]) for [`BoxShape`].

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ValidatedWords};

use crate::shape::rect::{WordSink, write_rect_like};
use crate::shape::types::{
    BoxShape, CornerKind, CornerSpec, DimCoord, PolyVertex, ShapeCmd, ShapeFillRule, ShapePath,
};
use crate::tables::resources::MAX_ITEMS;

const TAG_NONE: u32 = 0;
pub(crate) const TAG_RECT: u32 = 1;
const TAG_ROUNDED_POLYGON: u32 = 2;
const TAG_CAPSULE: u32 = 3;
const TAG_CIRCLE: u32 = 4;
const TAG_ELLIPSE: u32 = 5;
pub(crate) const TAG_INSET: u32 = 6;
const TAG_PATH: u32 = 7;
const TAG_PATH_NONZERO: u32 = 8;

const CMD_MOVE_TO: u32 = 0;
const CMD_LINE_TO: u32 = 1;
const CMD_QUAD_TO: u32 = 2;
const CMD_CUBIC_TO: u32 = 3;
const CMD_CLOSE: u32 = 4;

/// Owned [`BoxShape`] wrapper stored as a flat [`FlatResource`] (`nv.res.box_shape`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BoxShapeRes(pub BoxShape);

/// Zero-copy borrowed view over flat [`PolyVertex`] words (6 words per vertex).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolyVerticesView<'a>(&'a [u32]);

impl<'a> PolyVerticesView<'a> {
    /// Returns the number of polygon vertices.
    #[inline(always)]
    pub const fn len(self) -> usize {
        self.0.len() / 6
    }

    /// Returns `true` when there are no vertices.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Decodes vertex `index`, or `None` if out of bounds.
    #[inline]
    pub fn get(self, index: usize) -> Option<PolyVertex> {
        let b = index.checked_mul(6)?;
        if b + 6 > self.0.len() {
            return None;
        }
        Some(PolyVertex {
            x: DimCoord { pct: f32::from_bits(self.0[b]), px: f32::from_bits(self.0[b + 1]) },
            y: DimCoord { pct: f32::from_bits(self.0[b + 2]), px: f32::from_bits(self.0[b + 3]) },
            radius: f32::from_bits(self.0[b + 4]),
            smoothing: f32::from_bits(self.0[b + 5]),
        })
    }

    /// Collects all vertices into an owned `Arc<[PolyVertex]>`.
    pub fn to_arc(self) -> Arc<[PolyVertex]> {
        (0..self.len()).filter_map(|i| self.get(i)).collect()
    }
}

/// Zero-copy borrowed view over flat [`ShapeCmd`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShapeCmdsView<'a> {
    count: usize,
    fill_rule: ShapeFillRule,
    words: &'a [u32],
}

impl<'a> ShapeCmdsView<'a> {
    /// Returns the path's [`ShapeFillRule`].
    #[inline(always)]
    pub const fn fill_rule(self) -> ShapeFillRule {
        self.fill_rule
    }

    /// Returns the number of path commands.
    #[inline(always)]
    pub const fn len(self) -> usize {
        self.count
    }

    /// Returns `true` when there are no path commands.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.count == 0
    }

    /// Visits every [`ShapeCmd`] with zero heap allocations.
    #[inline]
    pub fn for_each(self, mut f: impl FnMut(ShapeCmd)) {
        let mut i = 0usize;
        let w = self.words;
        while i < w.len() {
            match w[i] {
                CMD_MOVE_TO if i + 5 <= w.len() => {
                    f(ShapeCmd::MoveTo(read_coord(w, i + 1), read_coord(w, i + 3)));
                    i += 5;
                }
                CMD_LINE_TO if i + 5 <= w.len() => {
                    f(ShapeCmd::LineTo(read_coord(w, i + 1), read_coord(w, i + 3)));
                    i += 5;
                }
                CMD_QUAD_TO if i + 9 <= w.len() => {
                    f(ShapeCmd::QuadTo {
                        cx: read_coord(w, i + 1),
                        cy: read_coord(w, i + 3),
                        x: read_coord(w, i + 5),
                        y: read_coord(w, i + 7),
                    });
                    i += 9;
                }
                CMD_CUBIC_TO if i + 13 <= w.len() => {
                    f(ShapeCmd::CubicTo {
                        c1x: read_coord(w, i + 1),
                        c1y: read_coord(w, i + 3),
                        c2x: read_coord(w, i + 5),
                        c2y: read_coord(w, i + 7),
                        x: read_coord(w, i + 9),
                        y: read_coord(w, i + 11),
                    });
                    i += 13;
                }
                CMD_CLOSE => {
                    f(ShapeCmd::Close);
                    i += 1;
                }
                _ => break,
            }
        }
    }

    /// Collects all commands into an owned `Arc<[ShapeCmd]>`.
    pub fn to_arc(self) -> Arc<[ShapeCmd]> {
        let mut out = Vec::with_capacity(self.count);
        self.for_each(|c| out.push(c));
        out.into()
    }
}

/// Zero-copy borrowed view over flat [`BoxShapeRes`] words.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BoxShapeView<'a> {
    /// No shape.
    None,
    /// Per-corner rectangle.
    Rect {
        /// Corners `[TL, TR, BR, BL]`.
        corners: [CornerSpec; 4],
    },
    /// Rounded polygon vertex view.
    RoundedPolygon(PolyVerticesView<'a>),
    /// Capsule / pill.
    Capsule,
    /// Responsive circle.
    Circle {
        /// Horizontal center.
        cx: DimCoord,
        /// Vertical center.
        cy: DimCoord,
        /// Radius.
        radius: DimCoord,
    },
    /// Responsive ellipse.
    Ellipse {
        /// Horizontal center.
        cx: DimCoord,
        /// Vertical center.
        cy: DimCoord,
        /// Horizontal semi-axis.
        rx: DimCoord,
        /// Vertical semi-axis.
        ry: DimCoord,
    },
    /// Responsive inset rectangle.
    Inset {
        /// Top inset.
        top: DimCoord,
        /// Right inset.
        right: DimCoord,
        /// Bottom inset.
        bottom: DimCoord,
        /// Left inset.
        left: DimCoord,
        /// Corners `[TL, TR, BR, BL]`.
        corners: [CornerSpec; 4],
    },
    /// Arbitrary responsive path commands.
    Path(ShapeCmdsView<'a>),
}

impl BoxShapeView<'_> {
    /// Returns `true` when this view represents [`BoxShapeView::None`].
    #[inline]
    pub const fn is_none(self) -> bool {
        matches!(self, Self::None)
    }

    /// Materializes an owned [`BoxShape`].
    pub fn to_owned(self) -> BoxShape {
        match self {
            Self::None => BoxShape::None,
            Self::Rect { corners } => BoxShape::Rect { corners },
            Self::RoundedPolygon(v) => BoxShape::RoundedPolygon(v.to_arc()),
            Self::Capsule => BoxShape::Capsule,
            Self::Circle { cx, cy, radius } => BoxShape::Circle { cx, cy, radius },
            Self::Ellipse { cx, cy, rx, ry } => BoxShape::Ellipse { cx, cy, rx, ry },
            Self::Inset { top, right, bottom, left, corners } => {
                BoxShape::Inset { top, right, bottom, left, corners }
            }
            Self::Path(cmds) => BoxShape::Path(ShapePath {
                cmds: cmds.to_arc(),
                fill_rule: cmds.fill_rule(),
            }),
        }
    }
}

#[inline]
pub(crate) fn push_coord(out: &mut impl WordSink, c: DimCoord) {
    out.push(c.pct.to_bits());
    out.push(c.px.to_bits());
}

#[inline]
fn read_coord(w: &[u32], i: usize) -> DimCoord {
    DimCoord {
        pct: f32::from_bits(w.get(i).copied().unwrap_or(0)),
        px: f32::from_bits(w.get(i + 1).copied().unwrap_or(0)),
    }
}

#[inline]
fn validate_coord(w: &[u32], i: usize) -> bool {
    w.get(i).is_some_and(|&a| f32::from_bits(a).is_finite())
        && w.get(i + 1).is_some_and(|&b| f32::from_bits(b).is_finite())
}

#[inline]
fn validate_non_neg_coord(w: &[u32], i: usize) -> bool {
    w.get(i).is_some_and(|&a| {
        let v = f32::from_bits(a);
        v.is_finite() && v >= 0.0
    }) && w.get(i + 1).is_some_and(|&b| {
        let v = f32::from_bits(b);
        v.is_finite() && v >= 0.0
    })
}

/// Wire tag of a [`CornerKind`] (its `param` word carries the superellipse exponent or the G2
/// smoothing).
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi::ReprEnum)]
enum CornerTag {
    Round = 0,
    Squircle = 1,
    Bevel = 2,
    Scoop = 3,
    Notch = 4,
    Superellipse = 5,
    Smooth = 6,
}

impl CornerTag {
    /// Exhaustive both ways, so a new [`CornerKind`] fails to compile until it gets a tag.
    const fn of(kind: CornerKind) -> (Self, f32) {
        match kind {
            CornerKind::Round => (Self::Round, 0.0),
            CornerKind::Squircle => (Self::Squircle, 0.0),
            CornerKind::Bevel => (Self::Bevel, 0.0),
            CornerKind::Scoop => (Self::Scoop, 0.0),
            CornerKind::Notch => (Self::Notch, 0.0),
            CornerKind::Superellipse(k) => (Self::Superellipse, k),
            CornerKind::Smooth(s) => (Self::Smooth, s),
        }
    }

    /// The kind `self` encodes with `param`; `None` for a non-finite superellipse exponent.
    fn kind(self, param: f32) -> Option<CornerKind> {
        Some(match self {
            Self::Round => CornerKind::Round,
            Self::Squircle => CornerKind::Squircle,
            Self::Bevel => CornerKind::Bevel,
            Self::Scoop => CornerKind::Scoop,
            Self::Notch => CornerKind::Notch,
            Self::Superellipse if param.is_finite() => CornerKind::Superellipse(param),
            Self::Superellipse => return None,
            Self::Smooth if (0.0..=1.0).contains(&param) => CornerKind::Smooth(param),
            Self::Smooth => return None,
        })
    }
}

pub(crate) fn push_corner(out: &mut impl WordSink, c: CornerSpec) -> bool {
    if !c.radius.is_finite() || c.radius.pct < 0.0 || c.radius.px < 0.0 {
        return false;
    }
    let (tag, param) = CornerTag::of(c.kind);
    if !param.is_finite() {
        return false;
    }
    push_coord(out, c.radius);
    out.push(tag.as_u32());
    out.push(param.to_bits());
    true
}

fn decode_corner_kind(w: &[u32], i: usize) -> Option<CornerKind> {
    let tag = CornerTag::try_from_u32(*w.get(i + 2)?)?;
    tag.kind(f32::from_bits(w.get(i + 3).copied().unwrap_or(0)))
}

fn validate_corner(w: &[u32], i: usize) -> bool {
    i + 4 <= w.len() && validate_non_neg_coord(w, i) && decode_corner_kind(w, i).is_some()
}

fn read_corner(w: &[u32], i: usize) -> CornerSpec {
    CornerSpec { radius: read_coord(w, i), kind: decode_corner_kind(w, i).unwrap_or(CornerKind::Round) }
}

fn read_corners(w: &[u32], base: usize) -> [CornerSpec; 4] {
    [
        read_corner(w, base),
        read_corner(w, base + 4),
        read_corner(w, base + 8),
        read_corner(w, base + 12),
    ]
}

impl FlatResource for BoxShapeRes {
    const KIND: Key64 = Key64::of("nv.res.box_shape");
    type View<'a> = BoxShapeView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let start = out.len();
        match &self.0 {
            BoxShape::None => out.push(TAG_NONE),
            BoxShape::Rect { corners } => {
                out.reserve(17);
                if !write_rect_like(out, None, corners) {
                    out.truncate(start);
                    return false;
                }
            }
            BoxShape::RoundedPolygon(verts) => {
                if verts.len() > MAX_ITEMS {
                    return false;
                }
                out.reserve(2 + verts.len() * 6);
                out.push(TAG_ROUNDED_POLYGON);
                out.push(verts.len() as u32);
                for &v in verts.iter() {
                    if !v.x.is_finite()
                        || !v.y.is_finite()
                        || !v.radius.is_finite()
                        || v.radius < 0.0
                        || !v.smoothing.is_finite()
                        || !(0.0..=1.0).contains(&v.smoothing)
                    {
                        out.truncate(start);
                        return false;
                    }
                    push_coord(out, v.x);
                    push_coord(out, v.y);
                    out.push(v.radius.to_bits());
                    out.push(v.smoothing.to_bits());
                }
            }
            BoxShape::Capsule => out.push(TAG_CAPSULE),
            BoxShape::Circle { cx, cy, radius } => {
                if !cx.is_finite()
                    || !cy.is_finite()
                    || !radius.is_finite()
                    || radius.pct < 0.0
                    || radius.px < 0.0
                {
                    return false;
                }
                out.reserve(7);
                out.push(TAG_CIRCLE);
                push_coord(out, *cx);
                push_coord(out, *cy);
                push_coord(out, *radius);
            }
            BoxShape::Ellipse { cx, cy, rx, ry } => {
                if !cx.is_finite()
                    || !cy.is_finite()
                    || !rx.is_finite()
                    || !ry.is_finite()
                    || rx.pct < 0.0
                    || rx.px < 0.0
                    || ry.pct < 0.0
                    || ry.px < 0.0
                {
                    return false;
                }
                out.reserve(9);
                out.push(TAG_ELLIPSE);
                push_coord(out, *cx);
                push_coord(out, *cy);
                push_coord(out, *rx);
                push_coord(out, *ry);
            }
            BoxShape::Inset { top, right, bottom, left, corners } => {
                out.reserve(crate::shape::RECT_SHAPE_WORDS);
                if !write_rect_like(out, Some([*top, *right, *bottom, *left]), corners) {
                    out.truncate(start);
                    return false;
                }
            }
            BoxShape::Path(path) => {
                if path.cmds.len() > MAX_ITEMS {
                    return false;
                }
                out.push(match path.fill_rule {
                    ShapeFillRule::EvenOdd => TAG_PATH,
                    ShapeFillRule::NonZero => TAG_PATH_NONZERO,
                });
                out.push(path.cmds.len() as u32);
                for &cmd in path.cmds.iter() {
                    match cmd {
                        ShapeCmd::MoveTo(x, y) => {
                            if !x.is_finite() || !y.is_finite() {
                                out.truncate(start);
                                return false;
                            }
                            out.push(CMD_MOVE_TO);
                            push_coord(out, x);
                            push_coord(out, y);
                        }
                        ShapeCmd::LineTo(x, y) => {
                            if !x.is_finite() || !y.is_finite() {
                                out.truncate(start);
                                return false;
                            }
                            out.push(CMD_LINE_TO);
                            push_coord(out, x);
                            push_coord(out, y);
                        }
                        ShapeCmd::QuadTo { cx, cy, x, y } => {
                            if !cx.is_finite() || !cy.is_finite() || !x.is_finite() || !y.is_finite()
                            {
                                out.truncate(start);
                                return false;
                            }
                            out.push(CMD_QUAD_TO);
                            push_coord(out, cx);
                            push_coord(out, cy);
                            push_coord(out, x);
                            push_coord(out, y);
                        }
                        ShapeCmd::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                            if !c1x.is_finite()
                                || !c1y.is_finite()
                                || !c2x.is_finite()
                                || !c2y.is_finite()
                                || !x.is_finite()
                                || !y.is_finite()
                            {
                                out.truncate(start);
                                return false;
                            }
                            out.push(CMD_CUBIC_TO);
                            push_coord(out, c1x);
                            push_coord(out, c1y);
                            push_coord(out, c2x);
                            push_coord(out, c2y);
                            push_coord(out, x);
                            push_coord(out, y);
                        }
                        ShapeCmd::Close => out.push(CMD_CLOSE),
                    }
                }
            }
        }
        debug_assert!(Self::validate(&out[start..]));
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&tag) = words.first() else { return false };
        match tag {
            TAG_NONE | TAG_CAPSULE => words.len() == 1,
            TAG_RECT => {
                words.len() == 17
                    && validate_corner(words, 1)
                    && validate_corner(words, 5)
                    && validate_corner(words, 9)
                    && validate_corner(words, 13)
            }
            TAG_ROUNDED_POLYGON => {
                let Some(&count_u32) = words.get(1) else { return false };
                let count = count_u32 as usize;
                let Some(expected) = count.checked_mul(6).and_then(|n| n.checked_add(2)) else {
                    return false;
                };
                if count > MAX_ITEMS || words.len() != expected {
                    return false;
                }
                for i in 0..count {
                    let b = 2 + i * 6;
                    if !validate_coord(words, b) || !validate_coord(words, b + 2) {
                        return false;
                    }
                    let r = f32::from_bits(words[b + 4]);
                    let s = f32::from_bits(words[b + 5]);
                    if !r.is_finite() || r < 0.0 || !s.is_finite() || !(0.0..=1.0).contains(&s) {
                        return false;
                    }
                }
                true
            }
            TAG_CIRCLE => {
                words.len() == 7
                    && validate_coord(words, 1)
                    && validate_coord(words, 3)
                    && validate_non_neg_coord(words, 5)
            }
            TAG_ELLIPSE => {
                words.len() == 9
                    && validate_coord(words, 1)
                    && validate_coord(words, 3)
                    && validate_non_neg_coord(words, 5)
                    && validate_non_neg_coord(words, 7)
            }
            TAG_INSET => {
                words.len() == 25
                    && validate_coord(words, 1)
                    && validate_coord(words, 3)
                    && validate_coord(words, 5)
                    && validate_coord(words, 7)
                    && validate_corner(words, 9)
                    && validate_corner(words, 13)
                    && validate_corner(words, 17)
                    && validate_corner(words, 21)
            }
            TAG_PATH | TAG_PATH_NONZERO => {
                let Some(&count_u32) = words.get(1) else { return false };
                let count = count_u32 as usize;
                if count > MAX_ITEMS {
                    return false;
                }
                let mut i = 2usize;
                let mut seen = 0usize;
                while i < words.len() && seen < count {
                    match words[i] {
                        CMD_MOVE_TO | CMD_LINE_TO => {
                            if i + 5 > words.len()
                                || !validate_coord(words, i + 1)
                                || !validate_coord(words, i + 3)
                            {
                                return false;
                            }
                            i += 5;
                        }
                        CMD_QUAD_TO => {
                            if i + 9 > words.len()
                                || !validate_coord(words, i + 1)
                                || !validate_coord(words, i + 3)
                                || !validate_coord(words, i + 5)
                                || !validate_coord(words, i + 7)
                            {
                                return false;
                            }
                            i += 9;
                        }
                        CMD_CUBIC_TO => {
                            if i + 13 > words.len()
                                || !validate_coord(words, i + 1)
                                || !validate_coord(words, i + 3)
                                || !validate_coord(words, i + 5)
                                || !validate_coord(words, i + 7)
                                || !validate_coord(words, i + 9)
                                || !validate_coord(words, i + 11)
                            {
                                return false;
                            }
                            i += 13;
                        }
                        CMD_CLOSE => i += 1,
                        _ => return false,
                    }
                    seen += 1;
                }
                seen == count && i == words.len()
            }
            _ => false,
        }
    }

    #[inline]
    fn view(words: ValidatedWords<'_, Self>) -> BoxShapeView<'_> {
        Self::view_words(words.as_slice())
    }
}

impl BoxShapeRes {
    /// Zero-copy view over a slice already validated by [`BoxShapeRes::validate`].
    #[inline]
    pub(crate) fn view_words(w: &[u32]) -> BoxShapeView<'_> {
        match w.first().copied() {
            Some(TAG_RECT) => BoxShapeView::Rect { corners: read_corners(w, 1) },
            Some(TAG_ROUNDED_POLYGON) => {
                BoxShapeView::RoundedPolygon(PolyVerticesView(w.get(2..).unwrap_or(&[])))
            }
            Some(TAG_CAPSULE) => BoxShapeView::Capsule,
            Some(TAG_CIRCLE) => BoxShapeView::Circle {
                cx: read_coord(w, 1),
                cy: read_coord(w, 3),
                radius: read_coord(w, 5),
            },
            Some(TAG_ELLIPSE) => BoxShapeView::Ellipse {
                cx: read_coord(w, 1),
                cy: read_coord(w, 3),
                rx: read_coord(w, 5),
                ry: read_coord(w, 7),
            },
            Some(TAG_INSET) => BoxShapeView::Inset {
                top: read_coord(w, 1),
                right: read_coord(w, 3),
                bottom: read_coord(w, 5),
                left: read_coord(w, 7),
                corners: read_corners(w, 9),
            },
            Some(TAG_PATH) => BoxShapeView::Path(ShapeCmdsView {
                count: w.get(1).copied().unwrap_or(0) as usize,
                fill_rule: ShapeFillRule::EvenOdd,
                words: w.get(2..).unwrap_or(&[]),
            }),
            Some(TAG_PATH_NONZERO) => BoxShapeView::Path(ShapeCmdsView {
                count: w.get(1).copied().unwrap_or(0) as usize,
                fill_rule: ShapeFillRule::NonZero,
                words: w.get(2..).unwrap_or(&[]),
            }),
            _ => BoxShapeView::None,
        }
    }
}
