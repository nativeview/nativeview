//! Zero-copy [`DrawListView`] / [`CanvasOpRef`] slab readers, iterator, and single canonical
//! [`DrawListView::replay`].

mod wire;

pub(crate) use wire::encode_ops_into;

use nativeview_abi::ColorRgba;

use crate::desc::{
    OP_CLEAR, OP_CLIP_RECT, OP_FILL_CIRCLE, OP_FILL_RECT, OP_FILL_ROUNDED_RECT, OP_RESTORE_CLIP,
    OP_STROKE_LINE, OP_STROKE_POLYLINE,
};
use crate::painter::CanvasPainter;
use crate::polyline::PolylinePoints;
use crate::{CanvasOp, DrawList};

/// Zero-copy borrowed drawing operation yielded by [`DrawListView::ops`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CanvasOpRef<'a> {
    Clear {
        color: ColorRgba,
    },
    FillRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: ColorRgba,
    },
    FillRoundedRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: ColorRgba,
    },
    FillCircle {
        cx: f32,
        cy: f32,
        radius: f32,
        color: ColorRgba,
    },
    StrokeLine {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        width: f32,
        color: ColorRgba,
    },
    StrokePolyline {
        points: PolylinePoints<'a>,
        width: f32,
        color: ColorRgba,
    },
    ClipRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    RestoreClip,
}

impl CanvasOpRef<'_> {
    pub fn to_owned(self) -> CanvasOp {
        match self {
            Self::Clear { color } => CanvasOp::Clear { color },
            Self::FillRect { x, y, w, h, color } => CanvasOp::FillRect { x, y, w, h, color },
            Self::FillRoundedRect { x, y, w, h, radius, color } => {
                CanvasOp::FillRoundedRect { x, y, w, h, radius, color }
            }
            Self::FillCircle { cx, cy, radius, color } => {
                CanvasOp::FillCircle { cx, cy, radius, color }
            }
            Self::StrokeLine { x0, y0, x1, y1, width, color } => {
                CanvasOp::StrokeLine { x0, y0, x1, y1, width, color }
            }
            Self::StrokePolyline { points, width, color } => {
                CanvasOp::StrokePolyline { points: points.iter().collect(), width, color }
            }
            Self::ClipRect { x, y, w, h } => CanvasOp::ClipRect { x, y, w, h },
            Self::RestoreClip => CanvasOp::RestoreClip,
        }
    }
}

/// Zero-copy borrowed view over flat [`DrawList`] words (`[op_count, (opcode, args...)*]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawListView<'a>(pub(super) &'a [u32]);

impl<'a> DrawListView<'a> {
    #[inline(always)]
    pub(crate) const fn from_validated_slice(words: &'a [u32]) -> Self {
        Self(words)
    }

    /// Underlying flat `u32` word stream (`[op_count, (opcode, args...)*]`).
    #[inline(always)]
    pub const fn words(self) -> &'a [u32] {
        self.0
    }

    #[inline(always)]
    pub const fn len(self) -> usize {
        if self.0.is_empty() { 0 } else { self.0[0] as usize }
    }

    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn ops(self) -> DrawListOpsIter<'a> {
        DrawListOpsIter {
            words: if self.0.len() > 1 { &self.0[1..] } else { &[] },
            pos: 0,
            remaining: self.len(),
        }
    }

    /// Replays every operation in this validated word stream directly into `painter` with zero
    /// heap allocations. Single canonical `CanvasOpRef` dispatcher shared by all backends.
    #[inline]
    pub fn replay(self, painter: &mut (impl CanvasPainter + ?Sized)) {
        for op in self.ops() {
            match op {
                CanvasOpRef::Clear { color } => painter.clear(color),
                CanvasOpRef::FillRect { x, y, w, h, color } => painter.fill_rect(x, y, w, h, color),
                CanvasOpRef::FillRoundedRect { x, y, w, h, radius, color } => {
                    painter.fill_rounded_rect(x, y, w, h, radius, color);
                }
                CanvasOpRef::FillCircle { cx, cy, radius, color } => {
                    painter.fill_circle(cx, cy, radius, color);
                }
                CanvasOpRef::StrokeLine { x0, y0, x1, y1, width, color } => {
                    painter.stroke_line(x0, y0, x1, y1, width, color);
                }
                CanvasOpRef::StrokePolyline { points, width, color } => {
                    painter.stroke_polyline_points(points, width, color);
                }
                CanvasOpRef::ClipRect { x, y, w, h } => painter.clip_rect(x, y, w, h),
                CanvasOpRef::RestoreClip => painter.restore_clip(),
            }
        }
    }

    /// Copies the sealed flat words directly into an owned [`DrawList`] via a single `memcpy`.
    #[inline]
    pub fn to_owned(self) -> DrawList {
        DrawList::from_validated_words(self.0)
    }
}

#[derive(Debug, Clone)]
pub struct DrawListOpsIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for DrawListOpsIter<'a> {
    type Item = CanvasOpRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let op = *self.words.get(self.pos)?;
        let p = self.pos + 1;
        let out = match op {
            OP_CLEAR => {
                let c = *self.words.get(p)?;
                self.pos = p + 1;
                CanvasOpRef::Clear { color: ColorRgba::from_u32(c) }
            }
            OP_FILL_RECT => {
                let s = self.words.get(p..p + 5)?;
                self.pos = p + 5;
                CanvasOpRef::FillRect {
                    x: f32::from_bits(s[0]),
                    y: f32::from_bits(s[1]),
                    w: f32::from_bits(s[2]),
                    h: f32::from_bits(s[3]),
                    color: ColorRgba::from_u32(s[4]),
                }
            }
            OP_FILL_ROUNDED_RECT => {
                let s = self.words.get(p..p + 6)?;
                self.pos = p + 6;
                CanvasOpRef::FillRoundedRect {
                    x: f32::from_bits(s[0]),
                    y: f32::from_bits(s[1]),
                    w: f32::from_bits(s[2]),
                    h: f32::from_bits(s[3]),
                    radius: f32::from_bits(s[4]),
                    color: ColorRgba::from_u32(s[5]),
                }
            }
            OP_FILL_CIRCLE => {
                let s = self.words.get(p..p + 4)?;
                self.pos = p + 4;
                CanvasOpRef::FillCircle {
                    cx: f32::from_bits(s[0]),
                    cy: f32::from_bits(s[1]),
                    radius: f32::from_bits(s[2]),
                    color: ColorRgba::from_u32(s[3]),
                }
            }
            OP_STROKE_LINE => {
                let s = self.words.get(p..p + 6)?;
                self.pos = p + 6;
                CanvasOpRef::StrokeLine {
                    x0: f32::from_bits(s[0]),
                    y0: f32::from_bits(s[1]),
                    x1: f32::from_bits(s[2]),
                    y1: f32::from_bits(s[3]),
                    width: f32::from_bits(s[4]),
                    color: ColorRgba::from_u32(s[5]),
                }
            }
            OP_STROKE_POLYLINE => {
                let hdr = self.words.get(p..p + 3)?;
                let pt_count = hdr[2] as usize;
                let pts_start = p + 3;
                let pts_end = pts_start.checked_add(pt_count.checked_mul(2)?)?;
                let pts = self.words.get(pts_start..pts_end)?;
                self.pos = pts_end;
                CanvasOpRef::StrokePolyline {
                    points: PolylinePoints::from_words(pts),
                    width: f32::from_bits(hdr[0]),
                    color: ColorRgba::from_u32(hdr[1]),
                }
            }
            OP_CLIP_RECT => {
                let s = self.words.get(p..p + 4)?;
                self.pos = p + 4;
                CanvasOpRef::ClipRect {
                    x: f32::from_bits(s[0]),
                    y: f32::from_bits(s[1]),
                    w: f32::from_bits(s[2]),
                    h: f32::from_bits(s[3]),
                }
            }
            OP_RESTORE_CLIP => {
                self.pos = p;
                CanvasOpRef::RestoreClip
            }
            _ => return None,
        };
        self.remaining -= 1;
        Some(out)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for DrawListOpsIter<'_> {}
