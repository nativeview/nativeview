//! Zero-allocation two-pass inline `<svg>` child emitter over a validated flat [`SvgPictureView`].

use nativeview_abi::ColorRgba;

use crate::desc::{
    op_payload_words, GRADIENT_SLOT_FILL, MAX_SVG_DASH_PAIRS, OP_BEGIN_LINEAR_GRADIENT,
    OP_BEGIN_RADIAL_GRADIENT, OP_CLOSE, OP_CUBIC_TO, OP_GRADIENT_STOP, OP_LINE_TO, OP_MOVE_TO,
    OP_PAINT_PATH, OP_POP_CLIP, OP_POP_LAYER, OP_PUSH_CLIP, OP_PUSH_LAYER, OP_QUAD_TO,
    OP_SET_LAYER_MORPHOLOGY, OP_STROKE_DASH_OFFSET, OP_STROKE_DASH_PAIR, PAINT_EVEN_ODD,
    PAINT_FILL_GRADIENT, PAINT_STROKE_GRADIENT,
};
use crate::flat::{PaintSlot, SvgPictureView, VectorPathCmdsIter, HEADER_WORDS};
use crate::gradient::{
    Affine2D, DropShadow, GradientStop, LayerEffect, MorphologyEffect, MorphologyOperator,
    SpreadMethod,
};
use crate::shape::{FillRule, StrokeCap, StrokeJoin};

use super::{
    PaintEmitMode, resolve_mode, write_clip_def, write_filter_def, write_full_path_into,
    write_gradient_stop, write_id, write_layer_open, write_linear_grad_open,
    write_radial_grad_open,
};

/// Writes inner `<defs>` children (gradients, clip paths, filters — without wrapping `<defs>`)
/// for a validated flat [`SvgPictureView`] using `id_prefix`.
pub(crate) fn write_ops_svg_defs_inner_into(
    view: SvgPictureView<'_>,
    id_prefix: &str,
    out: &mut String,
) {
    let words = &view.words()[HEADER_WORDS..];
    if !view.has_defs() {
        return;
    }
    write_ops_defs_inner(words, view.view_box(), id_prefix, out);
}

fn write_ops_defs_inner(
    words: &[u32],
    view_box: (f32, f32, f32, f32),
    id_prefix: &str,
    out: &mut String,
) {
    let mut grad_idx = 0usize;
    let mut clip_idx = 0usize;
    let mut filter_idx = 0usize;
    let mut open_grad_tag: Option<&'static str> = None;
    let mut path_start = 0usize;
    let mut has_path = false;
    let mut pending_morph: Option<(Option<MorphologyEffect>, f32)> = None;
    let mut pos = 0usize;
    while pos < words.len() {
        let tag = words[pos];
        let Some(payload) = op_payload_words(tag) else {
            break;
        };
        let p = pos + 1;
        let next = p + payload;
        if tag != OP_GRADIENT_STOP
            && let Some(close) = open_grad_tag.take()
        {
            out.push_str(close);
        }
        let f = |i: usize| f32::from_bits(words[p + i]);
        match tag {
            OP_MOVE_TO | OP_LINE_TO | OP_QUAD_TO | OP_CUBIC_TO | OP_CLOSE => {
                if !has_path {
                    path_start = pos;
                    has_path = true;
                }
            }
            OP_BEGIN_LINEAR_GRADIENT => {
                let spread = SpreadMethod::from_u32(words[p + 1]);
                let tr = Affine2D::new(f(6), f(7), f(8), f(9), f(10), f(11));
                write_linear_grad_open(
                    id_prefix,
                    grad_idx,
                    f(2),
                    f(3),
                    f(4),
                    f(5),
                    spread,
                    tr,
                    out,
                );
                grad_idx += 1;
                open_grad_tag = Some("</linearGradient>");
            }
            OP_BEGIN_RADIAL_GRADIENT => {
                let spread = SpreadMethod::from_u32(words[p + 1]);
                let tr = Affine2D::new(f(8), f(9), f(10), f(11), f(12), f(13));
                write_radial_grad_open(
                    id_prefix,
                    grad_idx,
                    f(2),
                    f(3),
                    f(4),
                    f(5),
                    f(6),
                    f(7),
                    spread,
                    tr,
                    out,
                );
                grad_idx += 1;
                open_grad_tag = Some("</radialGradient>");
            }
            OP_GRADIENT_STOP => {
                write_gradient_stop(
                    GradientStop::new(f(0), ColorRgba::from_u32(words[p + 1])),
                    out,
                );
            }
            OP_PUSH_CLIP => {
                let rule = if words[p] != 0 {
                    FillRule::EvenOdd
                } else {
                    FillRule::NonZero
                };
                let iter = VectorPathCmdsIter {
                    words: &words[path_start..pos],
                    pos: 0,
                };
                write_clip_def(id_prefix, clip_idx, iter, rule, out);
                clip_idx += 1;
                has_path = false;
            }
            OP_SET_LAYER_MORPHOLOGY => {
                let op = MorphologyOperator::from_u32(words[p]);
                let rx = f(1);
                let ry = f(2);
                let morph = (rx > 0.0 || ry > 0.0).then_some(MorphologyEffect {
                    operator: op,
                    rx,
                    ry,
                });
                pending_morph = Some((morph, f(3)));
            }
            OP_PUSH_LAYER => {
                let (morphology, shadow_spread) = pending_morph.take().unwrap_or((None, 0.0));
                let color = ColorRgba::from_u32(words[p + 5]);
                let effect = LayerEffect {
                    opacity: f(0),
                    blur_sigma: f(1),
                    drop_shadow: (color.a > 0).then_some(DropShadow {
                        dx: f(2),
                        dy: f(3),
                        sigma: f(4),
                        color,
                    }),
                    morphology,
                    shadow_spread,
                };
                if effect.needs_filter_def() {
                    write_filter_def(id_prefix, filter_idx, effect, view_box, out);
                    filter_idx += 1;
                }
                has_path = false;
            }
            OP_PAINT_PATH | OP_POP_CLIP | OP_POP_LAYER => {
                has_path = false;
            }
            _ => {}
        }
        pos = next;
    }
    if let Some(close) = open_grad_tag.take() {
        out.push_str(close);
    }
}

/// Zero-allocation two-pass inline `<svg>` child emitter over a validated flat [`SvgPictureView`].
pub(crate) fn write_ops_svg_children_into(
    view: SvgPictureView<'_>,
    mode: PaintEmitMode,
    id_prefix: &str,
    out: &mut String,
) {
    if view.has_defs() {
        out.push_str("<defs>");
        write_ops_svg_defs_inner_into(view, id_prefix, out);
        out.push_str("</defs>");
    }
    write_ops_svg_body_into(view, mode, id_prefix, out);
}

/// Zero-allocation inline `<svg>` body emitter (excluding `<defs>`) over a validated flat
/// [`SvgPictureView`], referencing `<defs>` IDs emitted under `id_prefix`.
pub(crate) fn write_ops_svg_body_into(
    view: SvgPictureView<'_>,
    mode: PaintEmitMode,
    id_prefix: &str,
    out: &mut String,
) {
    let words = &view.words()[HEADER_WORDS..];

    let mut grad_idx = 0usize;
    let mut clip_idx = 0usize;
    let mut filter_idx = 0usize;
    let mut path_start = 0usize;
    let mut has_path = false;
    let mut fill_grad_id: Option<usize> = None;
    let mut stroke_grad_id: Option<usize> = None;
    let mut dash_pairs = [(0.0f32, 0.0f32); MAX_SVG_DASH_PAIRS];
    let mut dash_len = 0usize;
    let mut dash_offset: Option<f32> = None;
    let mut pending_morph: Option<(Option<MorphologyEffect>, f32)> = None;
    let mut pos = 0usize;
    while pos < words.len() {
        let tag = words[pos];
        let Some(payload) = op_payload_words(tag) else {
            break;
        };
        let p = pos + 1;
        let next = p + payload;
        let f = |i: usize| f32::from_bits(words[p + i]);
        match tag {
            OP_MOVE_TO | OP_LINE_TO | OP_QUAD_TO | OP_CUBIC_TO | OP_CLOSE => {
                if !has_path {
                    path_start = pos;
                    has_path = true;
                }
            }
            OP_BEGIN_LINEAR_GRADIENT | OP_BEGIN_RADIAL_GRADIENT => {
                if words[p] == GRADIENT_SLOT_FILL {
                    fill_grad_id = Some(grad_idx);
                } else {
                    stroke_grad_id = Some(grad_idx);
                }
                grad_idx += 1;
            }
            OP_STROKE_DASH_PAIR => {
                if dash_len < MAX_SVG_DASH_PAIRS {
                    dash_pairs[dash_len] = (f(0), f(1));
                    dash_len += 1;
                }
            }
            OP_STROKE_DASH_OFFSET => {
                dash_offset = Some(f(0));
            }
            OP_PUSH_CLIP => {
                out.push_str("<g clip-path=\"url(#");
                write_id(id_prefix, 'c', clip_idx, out);
                out.push_str(")\">");
                clip_idx += 1;
                has_path = false;
            }
            OP_POP_CLIP | OP_POP_LAYER => {
                out.push_str("</g>");
                has_path = false;
            }
            OP_SET_LAYER_MORPHOLOGY => {
                let op = MorphologyOperator::from_u32(words[p]);
                let rx = f(1);
                let ry = f(2);
                let morph = (rx > 0.0 || ry > 0.0).then_some(MorphologyEffect {
                    operator: op,
                    rx,
                    ry,
                });
                pending_morph = Some((morph, f(3)));
            }
            OP_PUSH_LAYER => {
                let (morphology, shadow_spread) = pending_morph.take().unwrap_or((None, 0.0));
                let color = ColorRgba::from_u32(words[p + 5]);
                let effect = LayerEffect {
                    opacity: f(0),
                    blur_sigma: f(1),
                    drop_shadow: (color.a > 0).then_some(DropShadow {
                        dx: f(2),
                        dy: f(3),
                        sigma: f(4),
                        color,
                    }),
                    morphology,
                    shadow_spread,
                };
                write_layer_open(id_prefix, effect, &mut filter_idx, out);
                has_path = false;
            }
            OP_PAINT_PATH => {
                if has_path {
                    let flags = words[p];
                    let fg = (flags & PAINT_FILL_GRADIENT) != 0;
                    let sg = (flags & PAINT_STROKE_GRADIENT) != 0;
                    let fill = if fg {
                        None
                    } else {
                        resolve_mode(PaintSlot::FILL.decode(flags, words[p + 1]), mode)
                    };
                    let stroke = if sg {
                        None
                    } else {
                        resolve_mode(PaintSlot::STROKE.decode(flags, words[p + 2]), mode)
                    };
                    let stroke_width = f(3);
                    let cap = StrokeCap::try_from_u8(((flags >> 5) & 0b11) as u8)
                        .unwrap_or(StrokeCap::Round);
                    let join = StrokeJoin::try_from_u8(((flags >> 7) & 0b11) as u8)
                        .unwrap_or(StrokeJoin::Round);
                    let rule = if (flags & PAINT_EVEN_ODD) != 0 {
                        FillRule::EvenOdd
                    } else {
                        FillRule::NonZero
                    };
                    let iter = VectorPathCmdsIter {
                        words: &words[path_start..pos],
                        pos: 0,
                    };
                    write_full_path_into(
                        iter,
                        fill,
                        if fg { fill_grad_id } else { None },
                        stroke,
                        if sg { stroke_grad_id } else { None },
                        stroke_width,
                        cap,
                        join,
                        rule,
                        &dash_pairs[..dash_len],
                        dash_offset,
                        matches!(mode, PaintEmitMode::CssVar),
                        id_prefix,
                        out,
                    );
                }
                has_path = false;
                fill_grad_id = None;
                stroke_grad_id = None;
                dash_len = 0;
                dash_offset = None;
            }
            _ => {}
        }
        pos = next;
    }
}
