//! Strict `const fn` validator for canonical flat `nv.res.svg_picture` op streams (zero heap allocation).

use nativeview_abi::Xxh64Hasher;
use nativeview_codec::validate_flat_op_bit_flags;
use nativeview_store::MAX_RESOURCE_WORDS;

use crate::desc::{
    op_payload_words, GRADIENT_SLOT_FILL, MAX_SVG_DASH_PAIRS, MAX_SVG_FILTER_SIGMA,
    MAX_SVG_GRADIENT_STOPS, MAX_SVG_MORPHOLOGY_RADIUS, MAX_SVG_SCOPE_DEPTH,
    OP_BEGIN_LINEAR_GRADIENT, OP_BEGIN_RADIAL_GRADIENT, OP_CLOSE, OP_CUBIC_TO, OP_GRADIENT_STOP,
    OP_LINE_TO, OP_MOVE_TO, OP_PAINT_PATH, OP_POP_CLIP, OP_POP_LAYER, OP_PUSH_CLIP, OP_PUSH_LAYER,
    OP_QUAD_TO, OP_SET_LAYER_MORPHOLOGY, OP_STROKE_DASH_OFFSET, OP_STROKE_DASH_PAIR, PAINT_FILL, PAINT_FILL_CURRENT_COLOR,
    PAINT_FILL_GRADIENT, PAINT_FLAG_BITS, PAINT_STROKE, PAINT_STROKE_CAP_BUTT,
    PAINT_STROKE_CAP_SQUARE, PAINT_STROKE_CURRENT_COLOR, PAINT_STROKE_GRADIENT,
    PAINT_STROKE_JOIN_BEVEL, PAINT_STROKE_JOIN_MITER,
};
use crate::path_parser::MAX_SVG_COORD_ABS;
use crate::{MAX_SVG_CMDS, MAX_SVG_OPS, MAX_SVG_SHAPES};

use super::{SvgPictureView, HASHED_FROM, HEADER_WORDS, SVG_PICTURE_KIND};

const SCOPE_CLIP: u8 = 1;
const SCOPE_LAYER: u8 = 2;

// Each SVG op encodes at most 15 words (`BeginRadialGradient`: 1 tag + 14 scalars); prove
// `validate_svg_words_const` can never accept a stream exceeding `MAX_RESOURCE_WORDS`.
const _: () = assert!(HEADER_WORDS + MAX_SVG_OPS * 15 <= MAX_RESOURCE_WORDS);

#[inline(always)]
const fn is_finite_f32_bits(w: u32) -> bool {
    (w & 0x7F80_0000) != 0x7F80_0000
}

#[inline(always)]
const fn is_positive_finite_f32_bits(w: u32) -> bool {
    is_finite_f32_bits(w) && (w & 0x8000_0000) == 0 && (w & 0x7FFF_FFFF) != 0
}

#[inline(always)]
const fn is_non_negative_finite_f32_bits(w: u32) -> bool {
    is_finite_f32_bits(w) && ((w & 0x8000_0000) == 0 || (w & 0x7FFF_FFFF) == 0)
}

#[inline(always)]
const fn is_paint_slot_canonical(
    flags: u32,
    word: u32,
    present: u32,
    current_color: u32,
    gradient: u32,
    has_pending_grad: bool,
) -> bool {
    if (flags & present) == 0 {
        (flags & current_color) == 0 && (flags & gradient) == 0 && word == 0 && !has_pending_grad
    } else if (flags & gradient) != 0 {
        (flags & current_color) == 0 && word == 0 && has_pending_grad
    } else if has_pending_grad {
        false
    } else {
        (flags & current_color) == 0 || (word & 0x00FF_FFFF) == 0
    }
}

/// Validated header metadata extracted from canonical flat `nv.res.svg_picture` words.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ValidatedSvgMeta {
    pub(crate) content_hash: u64,
    pub(crate) view_box: (f32, f32, f32, f32),
    pub(crate) has_current_color: bool,
    pub(crate) has_defs: bool,
}

/// Validates canonical flat `nv.res.svg_picture` words in `const fn`, returning
/// [`ValidatedSvgMeta`] on success.
pub(crate) const fn validate_svg_words_const(words: &[u32]) -> Option<ValidatedSvgMeta> {
    if words.len() < HEADER_WORDS {
        return None;
    }
    if !is_finite_f32_bits(words[3])
        || !is_finite_f32_bits(words[4])
        || !is_positive_finite_f32_bits(words[5])
        || !is_positive_finite_f32_bits(words[6])
    {
        return None;
    }
    let op_count = words[0] as usize;
    if op_count > MAX_SVG_OPS {
        return None;
    }
    let mut pos = HEADER_WORDS;
    let mut shapes = 0usize;
    let mut cmds = 0usize;
    let mut has_current_color = false;
    let mut has_defs = false;

    let mut has_fill_grad = false;
    let mut has_stroke_grad = false;
    let mut open_grad = false;
    let mut open_grad_stops = 0usize;
    let mut open_grad_prev_offset = 0.0f32;

    let mut dash_pairs = 0usize;
    let mut dash_has_positive = false;
    let mut has_dash_offset = false;

    let mut scope_stack = [0u8; MAX_SVG_SCOPE_DEPTH];
    let mut scope_depth = 0usize;
    let mut pending_layer_morph = false;
    let mut pending_layer_spread = false;

    let mut op_idx = 0usize;
    while op_idx < op_count {
        if pos >= words.len() {
            return None;
        }
        let tag = words[pos];
        if pending_layer_morph && tag != OP_PUSH_LAYER {
            return None;
        }
        let Some(payload) = op_payload_words(tag) else {
            return None;
        };
        let next = pos + 1 + payload;
        if next > words.len() {
            return None;
        }

        // Any non-stop op closes an open gradient definition, which must have >= 2 stops.
        if tag != OP_GRADIENT_STOP && open_grad {
            if open_grad_stops < 2 {
                return None;
            }
            open_grad = false;
            open_grad_stops = 0;
            open_grad_prev_offset = 0.0;
        }

        match tag {
            OP_MOVE_TO | OP_LINE_TO | OP_QUAD_TO | OP_CUBIC_TO | OP_CLOSE => {
                cmds += 1;
                if cmds > MAX_SVG_CMDS {
                    return None;
                }
                let mut k = 0usize;
                while k < payload {
                    if !is_finite_f32_bits(words[pos + 1 + k]) {
                        return None;
                    }
                    k += 1;
                }
            }
            OP_BEGIN_LINEAR_GRADIENT => {
                let slot = words[pos + 1];
                let spread = words[pos + 2];
                if slot > 1 || spread > 2 {
                    return None;
                }
                if slot == GRADIENT_SLOT_FILL {
                    if has_fill_grad {
                        return None;
                    }
                    has_fill_grad = true;
                } else {
                    if has_stroke_grad {
                        return None;
                    }
                    has_stroke_grad = true;
                }
                let mut k = 2usize;
                while k < payload {
                    if !is_finite_f32_bits(words[pos + 1 + k]) {
                        return None;
                    }
                    k += 1;
                }
                open_grad = true;
                open_grad_stops = 0;
                open_grad_prev_offset = 0.0;
                has_defs = true;
            }
            OP_BEGIN_RADIAL_GRADIENT => {
                let slot = words[pos + 1];
                let spread = words[pos + 2];
                if slot > 1 || spread > 2 {
                    return None;
                }
                if slot == GRADIENT_SLOT_FILL {
                    if has_fill_grad {
                        return None;
                    }
                    has_fill_grad = true;
                } else {
                    if has_stroke_grad {
                        return None;
                    }
                    has_stroke_grad = true;
                }
                // cx, cy (finite), r (non-neg), fx, fy (finite), fr (non-neg), a..f (finite)
                if !is_finite_f32_bits(words[pos + 3])
                    || !is_finite_f32_bits(words[pos + 4])
                    || !is_non_negative_finite_f32_bits(words[pos + 5])
                    || !is_finite_f32_bits(words[pos + 6])
                    || !is_finite_f32_bits(words[pos + 7])
                    || !is_non_negative_finite_f32_bits(words[pos + 8])
                {
                    return None;
                }
                let mut k = 8usize;
                while k < payload {
                    if !is_finite_f32_bits(words[pos + 1 + k]) {
                        return None;
                    }
                    k += 1;
                }
                open_grad = true;
                open_grad_stops = 0;
                open_grad_prev_offset = 0.0;
                has_defs = true;
            }
            OP_GRADIENT_STOP => {
                if !open_grad || open_grad_stops >= MAX_SVG_GRADIENT_STOPS {
                    return None;
                }
                let offset_bits = words[pos + 1];
                if !is_non_negative_finite_f32_bits(offset_bits) {
                    return None;
                }
                let offset = f32::from_bits(offset_bits);
                if offset > 1.0 {
                    return None;
                }
                if open_grad_stops > 0 && offset < open_grad_prev_offset {
                    return None;
                }
                open_grad_prev_offset = offset;
                open_grad_stops += 1;
            }
            OP_STROKE_DASH_PAIR => {
                if dash_pairs >= MAX_SVG_DASH_PAIRS {
                    return None;
                }
                let on_bits = words[pos + 1];
                let off_bits = words[pos + 2];
                if !is_non_negative_finite_f32_bits(on_bits)
                    || !is_non_negative_finite_f32_bits(off_bits)
                {
                    return None;
                }
                if f32::from_bits(on_bits) > 0.0 || f32::from_bits(off_bits) > 0.0 {
                    dash_has_positive = true;
                }
                dash_pairs += 1;
            }
            OP_STROKE_DASH_OFFSET => {
                if has_dash_offset || !is_finite_f32_bits(words[pos + 1]) {
                    return None;
                }
                has_dash_offset = true;
            }
            OP_PAINT_PATH => {
                let flags = words[pos + 1];
                let fill = words[pos + 2];
                let stroke = words[pos + 3];
                let width_bits = words[pos + 4];
                shapes += 1;
                if !validate_flat_op_bit_flags(PAINT_FLAG_BITS, flags)
                    || (flags & (PAINT_STROKE_CAP_BUTT | PAINT_STROKE_CAP_SQUARE))
                        == (PAINT_STROKE_CAP_BUTT | PAINT_STROKE_CAP_SQUARE)
                    || (flags & (PAINT_STROKE_JOIN_MITER | PAINT_STROKE_JOIN_BEVEL))
                        == (PAINT_STROKE_JOIN_MITER | PAINT_STROKE_JOIN_BEVEL)
                    || (flags & (PAINT_FILL_GRADIENT | PAINT_FILL_CURRENT_COLOR))
                        == (PAINT_FILL_GRADIENT | PAINT_FILL_CURRENT_COLOR)
                    || (flags & (PAINT_STROKE_GRADIENT | PAINT_STROKE_CURRENT_COLOR))
                        == (PAINT_STROKE_GRADIENT | PAINT_STROKE_CURRENT_COLOR)
                    || !is_paint_slot_canonical(
                        flags,
                        fill,
                        PAINT_FILL,
                        PAINT_FILL_CURRENT_COLOR,
                        PAINT_FILL_GRADIENT,
                        has_fill_grad,
                    )
                    || !is_paint_slot_canonical(
                        flags,
                        stroke,
                        PAINT_STROKE,
                        PAINT_STROKE_CURRENT_COLOR,
                        PAINT_STROKE_GRADIENT,
                        has_stroke_grad,
                    )
                    || !is_non_negative_finite_f32_bits(width_bits)
                    || shapes > MAX_SVG_SHAPES
                {
                    return None;
                }
                if dash_pairs > 0 && ((flags & PAINT_STROKE) == 0 || !dash_has_positive) {
                    return None;
                }
                if has_dash_offset && dash_pairs == 0 {
                    return None;
                }
                if (flags & (PAINT_FILL_CURRENT_COLOR | PAINT_STROKE_CURRENT_COLOR)) != 0 {
                    has_current_color = true;
                }
                cmds = 0;
                has_fill_grad = false;
                has_stroke_grad = false;
                dash_pairs = 0;
                dash_has_positive = false;
                has_dash_offset = false;
            }
            OP_PUSH_CLIP => {
                let even_odd = words[pos + 1];
                if even_odd > 1
                    || cmds == 0
                    || has_fill_grad
                    || has_stroke_grad
                    || dash_pairs > 0
                    || has_dash_offset
                    || scope_depth >= MAX_SVG_SCOPE_DEPTH
                {
                    return None;
                }
                scope_stack[scope_depth] = SCOPE_CLIP;
                scope_depth += 1;
                cmds = 0;
                has_defs = true;
            }
            OP_POP_CLIP => {
                if cmds != 0
                    || has_fill_grad
                    || has_stroke_grad
                    || dash_pairs > 0
                    || has_dash_offset
                    || scope_depth == 0
                    || scope_stack[scope_depth - 1] != SCOPE_CLIP
                {
                    return None;
                }
                scope_depth -= 1;
            }
            OP_SET_LAYER_MORPHOLOGY => {
                if cmds != 0
                    || has_fill_grad
                    || has_stroke_grad
                    || dash_pairs > 0
                    || has_dash_offset
                    || pending_layer_morph
                    || scope_depth >= MAX_SVG_SCOPE_DEPTH
                {
                    return None;
                }
                let morph_op = words[pos + 1];
                let rx_bits = words[pos + 2];
                let ry_bits = words[pos + 3];
                let spread_bits = words[pos + 4];
                if morph_op > 1
                    || !is_non_negative_finite_f32_bits(rx_bits)
                    || !is_non_negative_finite_f32_bits(ry_bits)
                    || !is_finite_f32_bits(spread_bits)
                {
                    return None;
                }
                let rx = f32::from_bits(rx_bits);
                let ry = f32::from_bits(ry_bits);
                let spread = f32::from_bits(spread_bits);
                if rx > MAX_SVG_MORPHOLOGY_RADIUS
                    || ry > MAX_SVG_MORPHOLOGY_RADIUS
                    || spread < -MAX_SVG_MORPHOLOGY_RADIUS
                    || spread > MAX_SVG_MORPHOLOGY_RADIUS
                {
                    return None;
                }
                let has_fg = rx > 0.0 || ry > 0.0;
                let has_spread = spread != 0.0;
                if !has_fg && !has_spread {
                    return None;
                }
                if !has_fg && morph_op != 0 {
                    return None;
                }
                pending_layer_morph = true;
                pending_layer_spread = has_spread;
                has_defs = true;
            }
            OP_PUSH_LAYER => {
                if cmds != 0
                    || has_fill_grad
                    || has_stroke_grad
                    || dash_pairs > 0
                    || has_dash_offset
                    || scope_depth >= MAX_SVG_SCOPE_DEPTH
                {
                    return None;
                }
                let had_morph = pending_layer_morph;
                let had_spread = pending_layer_spread;
                pending_layer_morph = false;
                pending_layer_spread = false;
                let opacity_bits = words[pos + 1];
                let blur_bits = words[pos + 2];
                let sdx_bits = words[pos + 3];
                let sdy_bits = words[pos + 4];
                let ssigma_bits = words[pos + 5];
                let scolor = words[pos + 6];
                if !is_non_negative_finite_f32_bits(opacity_bits)
                    || !is_non_negative_finite_f32_bits(blur_bits)
                    || !is_finite_f32_bits(sdx_bits)
                    || !is_finite_f32_bits(sdy_bits)
                    || !is_non_negative_finite_f32_bits(ssigma_bits)
                {
                    return None;
                }
                let opacity = f32::from_bits(opacity_bits);
                let blur_sigma = f32::from_bits(blur_bits);
                let shadow_dx = f32::from_bits(sdx_bits);
                let shadow_dy = f32::from_bits(sdy_bits);
                let shadow_sigma = f32::from_bits(ssigma_bits);
                let shadow_a = (scolor >> 24) as u8;
                if opacity > 1.0
                    || blur_sigma > MAX_SVG_FILTER_SIGMA
                    || shadow_sigma > MAX_SVG_FILTER_SIGMA
                    || shadow_dx < -MAX_SVG_COORD_ABS
                    || shadow_dx > MAX_SVG_COORD_ABS
                    || shadow_dy < -MAX_SVG_COORD_ABS
                    || shadow_dy > MAX_SVG_COORD_ABS
                {
                    return None;
                }
                if !(opacity < 1.0 || blur_sigma > 0.0 || shadow_a > 0 || had_morph) {
                    return None;
                }
                if shadow_a == 0
                    && (had_spread
                        || shadow_dx != 0.0
                        || shadow_dy != 0.0
                        || shadow_sigma != 0.0
                        || scolor != 0)
                {
                    return None;
                }
                if blur_sigma > 0.0 || shadow_a > 0 || had_morph {
                    has_defs = true;
                }
                scope_stack[scope_depth] = SCOPE_LAYER;
                scope_depth += 1;
            }
            OP_POP_LAYER => {
                if cmds != 0
                    || has_fill_grad
                    || has_stroke_grad
                    || dash_pairs > 0
                    || has_dash_offset
                    || scope_depth == 0
                    || scope_stack[scope_depth - 1] != SCOPE_LAYER
                {
                    return None;
                }
                scope_depth -= 1;
            }
            _ => return None,
        }
        pos = next;
        op_idx += 1;
    }

    // Stream must terminate cleanly: no dangling path, gradient, dash, or unclosed scope.
    if pos != words.len()
        || cmds != 0
        || open_grad
        || has_fill_grad
        || has_stroke_grad
        || dash_pairs != 0
        || has_dash_offset
        || pending_layer_morph
        || scope_depth != 0
    {
        return None;
    }

    let mut h = Xxh64Hasher::new(0);
    let mut i = HASHED_FROM;
    while i < words.len() {
        h.update_u32(words[i]);
        i += 1;
    }
    let view = SvgPictureView(words);
    if h.digest() != view.content_hash() {
        return None;
    }
    Some(ValidatedSvgMeta {
        content_hash: view.content_hash(),
        view_box: view.view_box(),
        has_current_color,
        has_defs,
    })
}

/// Computes the exact `ResourceStore` dedup hash (`xxh64(le_bytes(words), SvgPicture::KIND.0)`)
/// in `const fn` so baked icons intern with zero runtime hashing.
pub(crate) const fn compute_svg_resource_hash_const(words: &[u32]) -> u64 {
    let mut h = Xxh64Hasher::new(SVG_PICTURE_KIND.0);
    let mut i = 0usize;
    while i < words.len() {
        h.update_u32(words[i]);
        i += 1;
    }
    h.digest()
}
