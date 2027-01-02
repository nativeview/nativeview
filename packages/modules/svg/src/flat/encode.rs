//! Canonical flat op-stream encoder and XXH64 content hashing for [`VectorShape`] and [`SvgItem`].

use nativeview_abi::Xxh64Hasher;

use crate::desc::{
    op_payload_words, GRADIENT_SLOT_FILL, GRADIENT_SLOT_STROKE, OP_BEGIN_LINEAR_GRADIENT,
    OP_BEGIN_RADIAL_GRADIENT, OP_CLOSE, OP_CUBIC_TO, OP_GRADIENT_STOP, OP_LINE_TO, OP_MOVE_TO,
    OP_PAINT_PATH, OP_POP_CLIP, OP_POP_LAYER, OP_PUSH_CLIP, OP_PUSH_LAYER, OP_QUAD_TO,
    OP_SET_LAYER_MORPHOLOGY, OP_STROKE_DASH_OFFSET, OP_STROKE_DASH_PAIR, PAINT_EVEN_ODD, PAINT_FILL, PAINT_FILL_GRADIENT,
    PAINT_STROKE, PAINT_STROKE_CAP_BUTT, PAINT_STROKE_CAP_SQUARE, PAINT_STROKE_GRADIENT,
    PAINT_STROKE_JOIN_BEVEL, PAINT_STROKE_JOIN_MITER,
};
use crate::gradient::Gradient;
use crate::shape::{FillRule, StrokeCap, StrokeJoin, SvgItem, VectorPathCmd, VectorShape};

use super::PaintSlot;

const _: () = {
    assert!((StrokeJoin::Round as u32) << 7 == 0);
    assert!((StrokeJoin::Miter as u32) << 7 == PAINT_STROKE_JOIN_MITER);
    assert!((StrokeJoin::Bevel as u32) << 7 == PAINT_STROKE_JOIN_BEVEL);
};

#[inline]
const fn encode_stroke_cap(cap: StrokeCap) -> u32 {
    match cap {
        StrokeCap::Round => 0,
        StrokeCap::Butt => PAINT_STROKE_CAP_BUTT,
        StrokeCap::Square => PAINT_STROKE_CAP_SQUARE,
    }
}

#[inline]
const fn encode_stroke_join(join: StrokeJoin) -> u32 {
    (join as u32) << 7
}

/// The cap and join of a paint op, the inverse of what [`emit_body_words`] writes.
#[inline]
pub(crate) fn decode_stroke_ends(flags: u32) -> (StrokeCap, StrokeJoin) {
    let cap = match flags & (PAINT_STROKE_CAP_BUTT | PAINT_STROKE_CAP_SQUARE) {
        PAINT_STROKE_CAP_BUTT => StrokeCap::Butt,
        PAINT_STROKE_CAP_SQUARE => StrokeCap::Square,
        _ => StrokeCap::Round,
    };
    let join = StrokeJoin::try_from_u8(((flags >> 7) & 0b11) as u8).unwrap_or(StrokeJoin::Round);
    (cap, join)
}

fn emit_path_cmds(cmds: &[VectorPathCmd], sink: &mut impl FnMut(u32)) {
    for &cmd in cmds {
        let (tag, coords) = match cmd {
            VectorPathCmd::MoveTo(x, y) => (OP_MOVE_TO, [x, y, 0.0, 0.0, 0.0, 0.0]),
            VectorPathCmd::LineTo(x, y) => (OP_LINE_TO, [x, y, 0.0, 0.0, 0.0, 0.0]),
            VectorPathCmd::QuadTo(cx, cy, x, y) => (OP_QUAD_TO, [cx, cy, x, y, 0.0, 0.0]),
            VectorPathCmd::CubicTo(a, b, c, d, x, y) => (OP_CUBIC_TO, [a, b, c, d, x, y]),
            VectorPathCmd::Close => (OP_CLOSE, [0.0; 6]),
        };
        sink(tag);
        let arity = op_payload_words(tag).unwrap_or(0);
        for &c in &coords[..arity] {
            sink(c.to_bits());
        }
    }
}

fn emit_gradient(slot: u32, grad: &Gradient, sink: &mut impl FnMut(u32)) {
    match grad {
        Gradient::Linear(g) => {
            sink(OP_BEGIN_LINEAR_GRADIENT);
            sink(slot);
            sink(g.spread.as_u32());
            for v in [
                g.x1,
                g.y1,
                g.x2,
                g.y2,
                g.transform.a,
                g.transform.b,
                g.transform.c,
                g.transform.d,
                g.transform.e,
                g.transform.f,
            ] {
                sink(v.to_bits());
            }
            for stop in g.stops.iter() {
                sink(OP_GRADIENT_STOP);
                sink(stop.offset.to_bits());
                sink(stop.color.to_u32());
            }
        }
        Gradient::Radial(g) => {
            sink(OP_BEGIN_RADIAL_GRADIENT);
            sink(slot);
            sink(g.spread.as_u32());
            for v in [
                g.cx,
                g.cy,
                g.r,
                g.fx,
                g.fy,
                g.fr,
                g.transform.a,
                g.transform.b,
                g.transform.c,
                g.transform.d,
                g.transform.e,
                g.transform.f,
            ] {
                sink(v.to_bits());
            }
            for stop in g.stops.iter() {
                sink(OP_GRADIENT_STOP);
                sink(stop.offset.to_bits());
                sink(stop.color.to_u32());
            }
        }
    }
}

fn emit_shape(shape: &VectorShape, sink: &mut impl FnMut(u32)) {
    emit_path_cmds(&shape.path, sink);
    if let Some(ref g) = shape.fill_gradient {
        emit_gradient(GRADIENT_SLOT_FILL, g, sink);
    }
    if let Some(ref g) = shape.stroke_gradient {
        emit_gradient(GRADIENT_SLOT_STROKE, g, sink);
    }
    if let Some(ref dash) = shape.stroke_dash
        && !dash.pairs.is_empty()
    {
        for &(on, off) in dash.pairs.iter() {
            sink(OP_STROKE_DASH_PAIR);
            sink(on.to_bits());
            sink(off.to_bits());
        }
        if dash.offset != 0.0 {
            sink(OP_STROKE_DASH_OFFSET);
            sink(dash.offset.to_bits());
        }
    }
    let (fill_flags, fill) = match (shape.fill, shape.fill_gradient.is_some()) {
        (None, true) => (PAINT_FILL | PAINT_FILL_GRADIENT, 0),
        (Some(p), true) => {
            // Mutually exclusive: mark invalid so `validate` rejects it rather than silently dropping.
            let (f, w) = PaintSlot::FILL.encode(Some(p));
            (f | PAINT_FILL_GRADIENT, w | 1)
        }
        (p, false) => PaintSlot::FILL.encode(p),
    };
    let (stroke_flags, stroke) = match (shape.stroke, shape.stroke_gradient.is_some()) {
        (None, true) => (PAINT_STROKE | PAINT_STROKE_GRADIENT, 0),
        (Some(p), true) => {
            let (f, w) = PaintSlot::STROKE.encode(Some(p));
            (f | PAINT_STROKE_GRADIENT, w | 1)
        }
        (p, false) => PaintSlot::STROKE.encode(p),
    };
    let cap_join_flags = if stroke_flags != 0 {
        encode_stroke_cap(shape.stroke_cap) | encode_stroke_join(shape.stroke_join)
    } else {
        0
    };
    let even_odd = if shape.fill_rule == FillRule::EvenOdd {
        PAINT_EVEN_ODD
    } else {
        0
    };
    sink(OP_PAINT_PATH);
    sink(fill_flags | stroke_flags | cap_join_flags | even_odd);
    sink(fill);
    sink(stroke);
    sink(shape.stroke_width.to_bits());
}

fn emit_items(items: &[SvgItem], sink: &mut impl FnMut(u32)) {
    for item in items {
        match item {
            SvgItem::Shape(shape) => emit_shape(shape, sink),
            SvgItem::Clip {
                path,
                fill_rule,
                children,
            } => {
                emit_path_cmds(path, sink);
                sink(OP_PUSH_CLIP);
                sink(u32::from(*fill_rule == FillRule::EvenOdd));
                emit_items(children, sink);
                sink(OP_POP_CLIP);
            }
            SvgItem::Layer { effect, children } => {
                if effect.has_morphology_or_spread() {
                    let (op, rx, ry) = match effect.morphology.filter(|m| m.is_active()) {
                        Some(m) => (m.operator.as_u32(), m.rx, m.ry),
                        None => (0, 0.0, 0.0),
                    };
                    let spread = if effect.drop_shadow.is_some_and(|s| s.color.a > 0) {
                        effect.shadow_spread
                    } else {
                        0.0
                    };
                    sink(OP_SET_LAYER_MORPHOLOGY);
                    sink(op);
                    sink(rx.to_bits());
                    sink(ry.to_bits());
                    sink(spread.to_bits());
                }
                let (sdx, sdy, ssigma, scolor) = match effect.drop_shadow {
                    Some(sh) => (sh.dx, sh.dy, sh.sigma, sh.color.to_u32()),
                    None => (0.0, 0.0, 0.0, 0),
                };
                sink(OP_PUSH_LAYER);
                sink(effect.opacity.to_bits());
                sink(effect.blur_sigma.to_bits());
                sink(sdx.to_bits());
                sink(sdy.to_bits());
                sink(ssigma.to_bits());
                sink(scolor);
                emit_items(children, sink);
                sink(OP_POP_LAYER);
            }
        }
    }
}

/// Counts the exact number of ops emitted for one shape.
pub(crate) fn count_shape_ops(shape: &VectorShape) -> usize {
    let mut ops = shape.path.len() + 1; // path cmds + PaintPath
    if let Some(ref g) = shape.fill_gradient {
        ops = ops.saturating_add(1 + g.stops().len());
    }
    if let Some(ref g) = shape.stroke_gradient {
        ops = ops.saturating_add(1 + g.stops().len());
    }
    if let Some(ref dash) = shape.stroke_dash
        && !dash.pairs.is_empty()
    {
        ops = ops.saturating_add(dash.pairs.len() + usize::from(dash.offset != 0.0));
    }
    ops
}

/// Counts `(op_count, shape_count)` emitted for a slice of shapes.
pub(crate) fn count_shapes_ops(shapes: &[VectorShape]) -> usize {
    shapes.iter().map(count_shape_ops).fold(0usize, usize::saturating_add)
}

/// Counts `(op_count, shape_count)` emitted for a slice of items.
pub(crate) fn count_items_ops(items: &[SvgItem]) -> (usize, usize) {
    let mut ops = 0usize;
    let mut shapes = 0usize;
    for item in items {
        match item {
            SvgItem::Shape(s) => {
                ops = ops.saturating_add(count_shape_ops(s));
                shapes = shapes.saturating_add(1);
            }
            SvgItem::Clip { path, children, .. } => {
                let (c_ops, c_shapes) = count_items_ops(children);
                ops = ops
                    .saturating_add(path.len())
                    .saturating_add(2)
                    .saturating_add(c_ops);
                shapes = shapes.saturating_add(c_shapes);
            }
            SvgItem::Layer { effect, children } => {
                let (c_ops, c_shapes) = count_items_ops(children);
                let extra = usize::from(effect.has_morphology_or_spread());
                ops = ops.saturating_add(2 + extra).saturating_add(c_ops);
                shapes = shapes.saturating_add(c_shapes);
            }
        }
    }
    (ops, shapes)
}

/// Streams the hashed body words (`viewBox`, then every shape's ops) into `sink`.
pub(crate) fn emit_body_words(
    view_box: (f32, f32, f32, f32),
    shapes: &[VectorShape],
    sink: &mut impl FnMut(u32),
) {
    for v in [view_box.0, view_box.1, view_box.2, view_box.3] {
        sink(v.to_bits());
    }
    for shape in shapes {
        emit_shape(shape, sink);
    }
}

/// Streams the hashed body words (`viewBox`, then every item's ops) into `sink`.
pub(crate) fn emit_items_body_words(
    view_box: (f32, f32, f32, f32),
    items: &[SvgItem],
    sink: &mut impl FnMut(u32),
) {
    for v in [view_box.0, view_box.1, view_box.2, view_box.3] {
        sink(v.to_bits());
    }
    emit_items(items, sink);
}

/// Deterministic XXH64 content hash of a flat shape list: hash of its canonical flat body words.
pub fn compute_svg_content_hash(view_box: (f32, f32, f32, f32), shapes: &[VectorShape]) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    emit_body_words(view_box, shapes, &mut |w| h.update_u32(w));
    h.digest()
}

/// Deterministic XXH64 content hash of an [`SvgItem`] tree: hash of its canonical flat body words.
pub fn compute_svg_items_content_hash(view_box: (f32, f32, f32, f32), items: &[SvgItem]) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    emit_items_body_words(view_box, items, &mut |w| h.update_u32(w));
    h.digest()
}

#[cfg(test)]
mod tests {
    use super::{StrokeCap, StrokeJoin, decode_stroke_ends, encode_stroke_cap, encode_stroke_join};

    #[test]
    fn every_cap_and_join_survives_the_paint_flags() {
        for cap in [StrokeCap::Butt, StrokeCap::Round, StrokeCap::Square] {
            for join in [StrokeJoin::Round, StrokeJoin::Miter, StrokeJoin::Bevel] {
                let flags = encode_stroke_cap(cap) | encode_stroke_join(join);
                assert_eq!(decode_stroke_ends(flags | !(0b1111 << 5)), (cap, join));
            }
        }
        // The platforms read no cap and no join as round.
        assert_eq!(decode_stroke_ends(0), (StrokeCap::Round, StrokeJoin::Round));
    }
}
