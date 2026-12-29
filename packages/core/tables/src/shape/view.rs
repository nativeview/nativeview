//! Zero-copy borrowed views ([`BoxShapeView`], [`PolyVerticesView`], [`ShapeCmdsView`]) over
//! validated flat `nv.res.box_shape` words.

use std::sync::Arc;

use crate::shape::resource::{
    read_coord, CMD_CLOSE, CMD_CUBIC_TO, CMD_LINE_TO, CMD_MOVE_TO, CMD_QUAD_TO,
};
use crate::shape::types::{
    BoxShape, CornerSpec, DimCoord, PolyVertex, ShapeCmd, ShapeFillRule, ShapePath,
};

/// Zero-copy borrowed view over flat [`PolyVertex`] words (6 words per vertex).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolyVerticesView<'a>(pub(crate) &'a [u32]);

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
            x: DimCoord {
                pct: f32::from_bits(self.0[b]),
                px: f32::from_bits(self.0[b + 1]),
            },
            y: DimCoord {
                pct: f32::from_bits(self.0[b + 2]),
                px: f32::from_bits(self.0[b + 3]),
            },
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
    pub(crate) count: usize,
    pub(crate) fill_rule: ShapeFillRule,
    pub(crate) words: &'a [u32],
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

/// Zero-copy borrowed view over flat [`crate::shape::BoxShapeRes`] words.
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
            Self::Inset {
                top,
                right,
                bottom,
                left,
                corners,
            } => BoxShape::Inset {
                top,
                right,
                bottom,
                left,
                corners,
            },
            Self::Path(cmds) => BoxShape::Path(ShapePath {
                cmds: cmds.to_arc(),
                fill_rule: cmds.fill_rule(),
            }),
        }
    }
}
