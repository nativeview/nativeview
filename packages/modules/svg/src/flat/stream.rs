//! Zero-allocation streaming op iterator, visitor trait, and typed IR materializers over
//! validated flat `nv.res.svg_picture` word streams.

use std::sync::Arc;

use nativeview_abi::ColorRgba;

use crate::desc::{
    op_payload_words, GRADIENT_SLOT_FILL, OP_BEGIN_LINEAR_GRADIENT, OP_BEGIN_RADIAL_GRADIENT,
    OP_CLOSE, OP_CUBIC_TO, OP_GRADIENT_STOP, OP_LINE_TO, OP_MOVE_TO, OP_PAINT_PATH, OP_POP_CLIP,
    OP_POP_LAYER, OP_PUSH_CLIP, OP_PUSH_LAYER, OP_QUAD_TO, OP_SET_LAYER_MORPHOLOGY,
    OP_STROKE_DASH_OFFSET, OP_STROKE_DASH_PAIR, PAINT_EVEN_ODD, PAINT_FILL_GRADIENT,
    PAINT_STROKE_GRADIENT,
};
use crate::gradient::{
    Affine2D, DropShadow, Gradient, GradientStop, LayerEffect, LinearGradient, MorphologyEffect,
    MorphologyOperator, RadialGradient, SpreadMethod, StrokeDash,
};
use crate::shape::{FillRule, Paint, StrokeCap, StrokeJoin, SvgItem, VectorPathCmd, VectorShape};

use super::PaintSlot;

/// One decoded flat operation yielded by [`SvgOpIter`] / [`SvgOpVisitor`] with zero heap allocation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SvgStreamOp {
    /// Moves the current point to `(x, y)` without drawing.
    MoveTo(f32, f32),
    /// Draws a straight line segment to `(x, y)`.
    LineTo(f32, f32),
    /// Draws a quadratic Bézier curve `(cx, cy, x, y)`.
    QuadTo(f32, f32, f32, f32),
    /// Draws a cubic Bézier curve `(c1x, c1y, c2x, c2y, x, y)`.
    CubicTo(f32, f32, f32, f32, f32, f32),
    /// Closes the current subpath.
    Close,
    /// Paints the accumulated path (with optional solid/`currentColor`/gradient fill & stroke and
    /// dash pattern) and resets per-shape state.
    PaintPath {
        /// Raw `PAINT_*` bitflags word.
        flags: u32,
        /// Optional solid or `currentColor` fill (`None` when unfilled or gradient-filled).
        fill: Option<Paint>,
        /// Optional solid or `currentColor` stroke (`None` when unstroked or gradient-stroked).
        stroke: Option<Paint>,
        /// Stroke width in `viewBox` units.
        stroke_width: f32,
        /// Stroke line-cap style.
        stroke_cap: StrokeCap,
        /// Stroke line-join style.
        stroke_join: StrokeJoin,
        /// Polygon fill rule.
        fill_rule: FillRule,
        /// `true` when fill uses the preceding [`GRADIENT_SLOT_FILL`] gradient.
        fill_gradient: bool,
        /// `true` when stroke uses the preceding [`crate::GRADIENT_SLOT_STROKE`] gradient.
        stroke_gradient: bool,
    },
    /// Begins a linear gradient definition targeting `slot` (`0 = fill`, `1 = stroke`).
    BeginLinearGradient {
        /// Target paint slot (`GRADIENT_SLOT_FILL` or `GRADIENT_SLOT_STROKE`).
        slot: u32,
        /// Out-of-range spread method.
        spread: SpreadMethod,
        /// Start X coordinate.
        x1: f32,
        /// Start Y coordinate.
        y1: f32,
        /// End X coordinate.
        x2: f32,
        /// End Y coordinate.
        y2: f32,
        /// Affine gradient transform.
        transform: Affine2D,
    },
    /// Begins a radial gradient definition targeting `slot` (`0 = fill`, `1 = stroke`).
    BeginRadialGradient {
        /// Target paint slot (`GRADIENT_SLOT_FILL` or `GRADIENT_SLOT_STROKE`).
        slot: u32,
        /// Out-of-range spread method.
        spread: SpreadMethod,
        /// Outer circle center X.
        cx: f32,
        /// Outer circle center Y.
        cy: f32,
        /// Outer circle radius.
        r: f32,
        /// Focal circle center X.
        fx: f32,
        /// Focal circle center Y.
        fy: f32,
        /// Focal circle radius.
        fr: f32,
        /// Affine gradient transform.
        transform: Affine2D,
    },
    /// Appends one color stop to the currently open gradient.
    GradientStop {
        /// Stop offset in `[0.0, 1.0]`.
        offset: f32,
        /// Straight RGBA stop color.
        color: ColorRgba,
    },
    /// Appends one `(on, off)` dash pair to the upcoming stroked shape.
    StrokeDashPair {
        /// Dash length (`>= 0.0`).
        on: f32,
        /// Gap length (`>= 0.0`).
        off: f32,
    },
    /// Sets the dash phase offset for the upcoming stroked shape.
    StrokeDashOffset(f32),
    /// Consumes the accumulated current path as a clip scope and resets the path.
    PushClip {
        /// Clip path fill rule.
        fill_rule: FillRule,
    },
    /// Pops the innermost clip scope.
    PopClip,
    /// Pushes an isolated compositing/filter layer scope.
    PushLayer {
        /// Layer opacity and filter effects.
        effect: LayerEffect,
    },
    /// Pops the innermost layer scope.
    PopLayer,
}

/// Zero-allocation visitor callback for [`crate::SvgPictureView::visit_ops`].
pub trait SvgOpVisitor {
    /// Invoked once per decoded [`SvgStreamOp`] in canonical stream order.
    fn on_op(&mut self, op: SvgStreamOp);
}

impl<F: FnMut(SvgStreamOp)> SvgOpVisitor for F {
    #[inline]
    fn on_op(&mut self, op: SvgStreamOp) {
        self(op);
    }
}

/// Zero-allocation iterator yielding every [`SvgStreamOp`] in a validated [`crate::SvgPictureView`].
#[derive(Debug, Clone)]
pub struct SvgOpIter<'a> {
    pub(crate) words: &'a [u32],
    pub(crate) pos: usize,
}

impl Iterator for SvgOpIter<'_> {
    type Item = SvgStreamOp;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let tag = *self.words.get(self.pos)?;
        let p = self.pos + 1;
        let end = p + op_payload_words(tag)?;
        let a = self.words.get(p..end)?;
        let f = |i: usize| f32::from_bits(a[i]);
        let op = match tag {
            OP_MOVE_TO => SvgStreamOp::MoveTo(f(0), f(1)),
            OP_LINE_TO => SvgStreamOp::LineTo(f(0), f(1)),
            OP_QUAD_TO => SvgStreamOp::QuadTo(f(0), f(1), f(2), f(3)),
            OP_CUBIC_TO => SvgStreamOp::CubicTo(f(0), f(1), f(2), f(3), f(4), f(5)),
            OP_CLOSE => SvgStreamOp::Close,
            OP_PAINT_PATH => {
                let flags = a[0];
                let fill_gradient = (flags & PAINT_FILL_GRADIENT) != 0;
                let stroke_gradient = (flags & PAINT_STROKE_GRADIENT) != 0;
                SvgStreamOp::PaintPath {
                    flags,
                    fill: if fill_gradient {
                        None
                    } else {
                        PaintSlot::FILL.decode(flags, a[1])
                    },
                    stroke: if stroke_gradient {
                        None
                    } else {
                        PaintSlot::STROKE.decode(flags, a[2])
                    },
                    stroke_width: f(3),
                    stroke_cap: StrokeCap::try_from_u8(((flags >> 5) & 0b11) as u8)
                        .unwrap_or(StrokeCap::Round),
                    stroke_join: StrokeJoin::try_from_u8(((flags >> 7) & 0b11) as u8)
                        .unwrap_or(StrokeJoin::Round),
                    fill_rule: if (flags & PAINT_EVEN_ODD) != 0 {
                        FillRule::EvenOdd
                    } else {
                        FillRule::NonZero
                    },
                    fill_gradient,
                    stroke_gradient,
                }
            }
            OP_BEGIN_LINEAR_GRADIENT => SvgStreamOp::BeginLinearGradient {
                slot: a[0],
                spread: SpreadMethod::from_u32(a[1]),
                x1: f(2),
                y1: f(3),
                x2: f(4),
                y2: f(5),
                transform: Affine2D::new(f(6), f(7), f(8), f(9), f(10), f(11)),
            },
            OP_BEGIN_RADIAL_GRADIENT => SvgStreamOp::BeginRadialGradient {
                slot: a[0],
                spread: SpreadMethod::from_u32(a[1]),
                cx: f(2),
                cy: f(3),
                r: f(4),
                fx: f(5),
                fy: f(6),
                fr: f(7),
                transform: Affine2D::new(f(8), f(9), f(10), f(11), f(12), f(13)),
            },
            OP_GRADIENT_STOP => SvgStreamOp::GradientStop {
                offset: f(0),
                color: ColorRgba::from_u32(a[1]),
            },
            OP_STROKE_DASH_PAIR => SvgStreamOp::StrokeDashPair { on: f(0), off: f(1) },
            OP_STROKE_DASH_OFFSET => SvgStreamOp::StrokeDashOffset(f(0)),
            OP_PUSH_CLIP => SvgStreamOp::PushClip {
                fill_rule: if a[0] != 0 {
                    FillRule::EvenOdd
                } else {
                    FillRule::NonZero
                },
            },
            OP_POP_CLIP => SvgStreamOp::PopClip,
            OP_SET_LAYER_MORPHOLOGY => {
                let morph_op = MorphologyOperator::from_u32(a[0]);
                let rx = f(1);
                let ry = f(2);
                let shadow_spread = f(3);
                let morphology = (rx > 0.0 || ry > 0.0).then_some(MorphologyEffect {
                    operator: morph_op,
                    rx,
                    ry,
                });
                // Validated streams guarantee `OP_PUSH_LAYER` immediately follows.
                let next_tag = *self.words.get(end)?;
                if next_tag != OP_PUSH_LAYER {
                    return None;
                }
                let lp = end + 1;
                let lend = lp + op_payload_words(OP_PUSH_LAYER)?;
                let la = self.words.get(lp..lend)?;
                let lf = |i: usize| f32::from_bits(la[i]);
                let color = ColorRgba::from_u32(la[5]);
                let drop_shadow = (color.a > 0).then_some(DropShadow {
                    dx: lf(2),
                    dy: lf(3),
                    sigma: lf(4),
                    color,
                });
                self.pos = lend;
                return Some(SvgStreamOp::PushLayer {
                    effect: LayerEffect {
                        opacity: lf(0),
                        blur_sigma: lf(1),
                        drop_shadow,
                        morphology,
                        shadow_spread,
                    },
                });
            }
            OP_PUSH_LAYER => {
                let color = ColorRgba::from_u32(a[5]);
                let drop_shadow = (color.a > 0).then_some(DropShadow {
                    dx: f(2),
                    dy: f(3),
                    sigma: f(4),
                    color,
                });
                SvgStreamOp::PushLayer {
                    effect: LayerEffect {
                        opacity: f(0),
                        blur_sigma: f(1),
                        drop_shadow,
                        morphology: None,
                        shadow_spread: 0.0,
                    },
                }
            }
            OP_POP_LAYER => SvgStreamOp::PopLayer,
            _ => return None,
        };
        self.pos = end;
        Some(op)
    }
}

enum OpenGrad {
    Linear {
        slot: u32,
        spread: SpreadMethod,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        transform: Affine2D,
        stops: Vec<GradientStop>,
    },
    Radial {
        slot: u32,
        spread: SpreadMethod,
        cx: f32,
        cy: f32,
        r: f32,
        fx: f32,
        fy: f32,
        fr: f32,
        transform: Affine2D,
        stops: Vec<GradientStop>,
    },
}

impl OpenGrad {
    fn finish(self) -> (u32, Gradient) {
        match self {
            Self::Linear {
                slot,
                spread,
                x1,
                y1,
                x2,
                y2,
                transform,
                stops,
            } => (
                slot,
                Gradient::Linear(LinearGradient {
                    x1,
                    y1,
                    x2,
                    y2,
                    stops: Arc::from(stops),
                    spread,
                    transform,
                }),
            ),
            Self::Radial {
                slot,
                spread,
                cx,
                cy,
                r,
                fx,
                fy,
                fr,
                transform,
                stops,
            } => (
                slot,
                Gradient::Radial(RadialGradient {
                    cx,
                    cy,
                    r,
                    fx,
                    fy,
                    fr,
                    stops: Arc::from(stops),
                    spread,
                    transform,
                }),
            ),
        }
    }
}

enum ScopeFrame {
    Clip {
        path: Arc<[VectorPathCmd]>,
        fill_rule: FillRule,
        parent: Vec<SvgItem>,
    },
    Layer {
        effect: LayerEffect,
        parent: Vec<SvgItem>,
    },
}

/// Decodes an op iterator into a structured [`SvgItem`] scene tree.
pub(crate) fn decode_items_from_ops(ops: SvgOpIter<'_>) -> Vec<SvgItem> {
    let mut current: Vec<SvgItem> = Vec::new();
    let mut stack: Vec<ScopeFrame> = Vec::new();
    let mut path: Vec<VectorPathCmd> = Vec::new();
    let mut open_grad: Option<OpenGrad> = None;
    let mut fill_grad: Option<Gradient> = None;
    let mut stroke_grad: Option<Gradient> = None;
    let mut dash_pairs: Vec<(f32, f32)> = Vec::new();
    let mut dash_offset = 0.0f32;

    let flush_grad = |open: &mut Option<OpenGrad>, fg: &mut Option<Gradient>, sg: &mut Option<Gradient>| {
        if let Some(g) = open.take() {
            let (slot, grad) = g.finish();
            if slot == GRADIENT_SLOT_FILL {
                *fg = Some(grad);
            } else {
                *sg = Some(grad);
            }
        }
    };

    for op in ops {
        if !matches!(op, SvgStreamOp::GradientStop { .. }) {
            flush_grad(&mut open_grad, &mut fill_grad, &mut stroke_grad);
        }
        match op {
            SvgStreamOp::MoveTo(x, y) => path.push(VectorPathCmd::MoveTo(x, y)),
            SvgStreamOp::LineTo(x, y) => path.push(VectorPathCmd::LineTo(x, y)),
            SvgStreamOp::QuadTo(cx, cy, x, y) => path.push(VectorPathCmd::QuadTo(cx, cy, x, y)),
            SvgStreamOp::CubicTo(a, b, c, d, x, y) => {
                path.push(VectorPathCmd::CubicTo(a, b, c, d, x, y))
            }
            SvgStreamOp::Close => path.push(VectorPathCmd::Close),
            SvgStreamOp::BeginLinearGradient {
                slot,
                spread,
                x1,
                y1,
                x2,
                y2,
                transform,
            } => {
                open_grad = Some(OpenGrad::Linear {
                    slot,
                    spread,
                    x1,
                    y1,
                    x2,
                    y2,
                    transform,
                    stops: Vec::new(),
                });
            }
            SvgStreamOp::BeginRadialGradient {
                slot,
                spread,
                cx,
                cy,
                r,
                fx,
                fy,
                fr,
                transform,
            } => {
                open_grad = Some(OpenGrad::Radial {
                    slot,
                    spread,
                    cx,
                    cy,
                    r,
                    fx,
                    fy,
                    fr,
                    transform,
                    stops: Vec::new(),
                });
            }
            SvgStreamOp::GradientStop { offset, color } => {
                if let Some(g) = &mut open_grad {
                    match g {
                        OpenGrad::Linear { stops, .. } | OpenGrad::Radial { stops, .. } => {
                            stops.push(GradientStop { offset, color });
                        }
                    }
                }
            }
            SvgStreamOp::StrokeDashPair { on, off } => dash_pairs.push((on, off)),
            SvgStreamOp::StrokeDashOffset(off) => dash_offset = off,
            SvgStreamOp::PaintPath {
                fill,
                stroke,
                stroke_width,
                stroke_cap,
                stroke_join,
                fill_rule,
                ..
            } => {
                let stroke_dash = (!dash_pairs.is_empty()).then(|| StrokeDash {
                    pairs: Arc::from(std::mem::take(&mut dash_pairs)),
                    offset: dash_offset,
                });
                dash_offset = 0.0;
                current.push(SvgItem::Shape(VectorShape {
                    path: Arc::from(std::mem::take(&mut path)),
                    fill,
                    stroke,
                    stroke_width,
                    stroke_cap,
                    stroke_join,
                    fill_rule,
                    fill_gradient: fill_grad.take(),
                    stroke_gradient: stroke_grad.take(),
                    stroke_dash,
                }));
            }
            SvgStreamOp::PushClip { fill_rule } => {
                let clip_path = Arc::from(std::mem::take(&mut path));
                let parent = std::mem::take(&mut current);
                stack.push(ScopeFrame::Clip {
                    path: clip_path,
                    fill_rule,
                    parent,
                });
            }
            SvgStreamOp::PopClip => {
                if let Some(ScopeFrame::Clip {
                    path: clip_path,
                    fill_rule,
                    mut parent,
                }) = stack.pop()
                {
                    let children = Arc::from(std::mem::take(&mut current));
                    parent.push(SvgItem::Clip {
                        path: clip_path,
                        fill_rule,
                        children,
                    });
                    current = parent;
                }
            }
            SvgStreamOp::PushLayer { effect } => {
                let parent = std::mem::take(&mut current);
                stack.push(ScopeFrame::Layer { effect, parent });
            }
            SvgStreamOp::PopLayer => {
                if let Some(ScopeFrame::Layer { effect, mut parent }) = stack.pop() {
                    let children = Arc::from(std::mem::take(&mut current));
                    parent.push(SvgItem::Layer { effect, children });
                    current = parent;
                }
            }
        }
    }
    current
}

/// Flattens an [`SvgItem`] slice into [`VectorShape`]s in draw order.
pub(crate) fn collect_shapes_from_items(items: &[SvgItem], out: &mut Vec<VectorShape>) {
    for item in items {
        match item {
            SvgItem::Shape(s) => out.push(s.clone()),
            SvgItem::Clip { children, .. } | SvgItem::Layer { children, .. } => {
                collect_shapes_from_items(children, out);
            }
        }
    }
}
