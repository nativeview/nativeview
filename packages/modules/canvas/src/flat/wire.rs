//! Flat 4-byte-aligned [`FlatResource`] validation and raw [`CanvasOp`] wire encoding.

use nativeview_abi::Key64;
use nativeview_codec::FloatConstraint;
use nativeview_store::{FlatResource, ValidatedWords};

use crate::desc::{
    DRAW_LIST_CODEC_DESC, OP_CLEAR, OP_CLIP_RECT, OP_FILL_CIRCLE, OP_FILL_RECT,
    OP_FILL_ROUNDED_RECT, OP_RESTORE_CLIP, OP_STROKE_LINE, OP_STROKE_POLYLINE,
};
use crate::{CanvasOp, DrawList, MAX_DRAW_OPS, MAX_POLYLINE_POINTS};

use super::DrawListView;

#[inline]
fn word_finite(word: u32) -> bool {
    FloatConstraint::Finite.check(f32::from_bits(word))
}

#[inline]
fn word_non_negative(word: u32) -> bool {
    FloatConstraint::NonNegative.check(f32::from_bits(word))
}

/// Validates and encodes a raw slice of [`CanvasOp`] into canonical flat `nv.res.draw_list` words.
/// Rolls `out` back to its initial length and returns `false` if any operation violates wire bounds.
pub(crate) fn encode_ops_into(ops: &[CanvasOp], out: &mut Vec<u32>) -> bool {
    if ops.len() > MAX_DRAW_OPS {
        return false;
    }
    let start = out.len();
    out.push(ops.len() as u32);
    for op in ops {
        match op {
            CanvasOp::Clear { color } => out.extend_from_slice(&[OP_CLEAR, color.to_u32()]),
            CanvasOp::FillRect { x, y, w, h, color } => {
                if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() {
                    out.truncate(start);
                    return false;
                }
                out.extend_from_slice(&[
                    OP_FILL_RECT,
                    x.to_bits(),
                    y.to_bits(),
                    w.to_bits(),
                    h.to_bits(),
                    color.to_u32(),
                ]);
            }
            CanvasOp::FillRoundedRect { x, y, w, h, radius, color } => {
                if !x.is_finite()
                    || !y.is_finite()
                    || !w.is_finite()
                    || !h.is_finite()
                    || !FloatConstraint::NonNegative.check(*radius)
                {
                    out.truncate(start);
                    return false;
                }
                out.extend_from_slice(&[
                    OP_FILL_ROUNDED_RECT,
                    x.to_bits(),
                    y.to_bits(),
                    w.to_bits(),
                    h.to_bits(),
                    radius.to_bits(),
                    color.to_u32(),
                ]);
            }
            CanvasOp::FillCircle { cx, cy, radius, color } => {
                if !cx.is_finite()
                    || !cy.is_finite()
                    || !FloatConstraint::NonNegative.check(*radius)
                {
                    out.truncate(start);
                    return false;
                }
                out.extend_from_slice(&[
                    OP_FILL_CIRCLE,
                    cx.to_bits(),
                    cy.to_bits(),
                    radius.to_bits(),
                    color.to_u32(),
                ]);
            }
            CanvasOp::StrokeLine { x0, y0, x1, y1, width, color } => {
                if !x0.is_finite()
                    || !y0.is_finite()
                    || !x1.is_finite()
                    || !y1.is_finite()
                    || !FloatConstraint::NonNegative.check(*width)
                {
                    out.truncate(start);
                    return false;
                }
                out.extend_from_slice(&[
                    OP_STROKE_LINE,
                    x0.to_bits(),
                    y0.to_bits(),
                    x1.to_bits(),
                    y1.to_bits(),
                    width.to_bits(),
                    color.to_u32(),
                ]);
            }
            CanvasOp::StrokePolyline { points, width, color } => {
                if points.len() > MAX_POLYLINE_POINTS
                    || !FloatConstraint::NonNegative.check(*width)
                {
                    out.truncate(start);
                    return false;
                }
                out.reserve(4 + points.len() * 2);
                out.push(OP_STROKE_POLYLINE);
                out.push(width.to_bits());
                out.push(color.to_u32());
                out.push(points.len() as u32);
                for &(px, py) in points {
                    if !px.is_finite() || !py.is_finite() {
                        out.truncate(start);
                        return false;
                    }
                    out.push(px.to_bits());
                    out.push(py.to_bits());
                }
            }
            CanvasOp::ClipRect { x, y, w, h } => {
                if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() {
                    out.truncate(start);
                    return false;
                }
                out.extend_from_slice(&[
                    OP_CLIP_RECT,
                    x.to_bits(),
                    y.to_bits(),
                    w.to_bits(),
                    h.to_bits(),
                ]);
            }
            CanvasOp::RestoreClip => out.push(OP_RESTORE_CLIP),
        }
    }
    true
}

impl FlatResource for DrawList {
    const KIND: Key64 = Key64::of(DRAW_LIST_CODEC_DESC.kind_name);
    type View<'a> = DrawListView<'a>;

    /// Copies the pre-encoded flat word stream in one `memcpy` (zero re-encoding pass).
    #[inline]
    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let words = self.words();
        if words.is_empty() {
            return false;
        }
        out.extend_from_slice(words);
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&count_u32) = words.first() else {
            return false;
        };
        let count = count_u32 as usize;
        if count > MAX_DRAW_OPS || words.len() - 1 < count {
            return false;
        }
        let mut pos = 1usize;
        for _ in 0..count {
            let Some(&op) = words.get(pos) else {
                return false;
            };
            pos += 1;
            match op {
                OP_CLEAR => {
                    if words.get(pos).is_none() {
                        return false;
                    }
                    pos += 1;
                }
                OP_FILL_RECT => {
                    let Some(s) = words.get(pos..pos + 5) else {
                        return false;
                    };
                    if !word_finite(s[0])
                        || !word_finite(s[1])
                        || !word_finite(s[2])
                        || !word_finite(s[3])
                    {
                        return false;
                    }
                    pos += 5;
                }
                OP_FILL_ROUNDED_RECT => {
                    let Some(s) = words.get(pos..pos + 6) else {
                        return false;
                    };
                    if !word_finite(s[0])
                        || !word_finite(s[1])
                        || !word_finite(s[2])
                        || !word_finite(s[3])
                        || !word_non_negative(s[4])
                    {
                        return false;
                    }
                    pos += 6;
                }
                OP_FILL_CIRCLE => {
                    let Some(s) = words.get(pos..pos + 4) else {
                        return false;
                    };
                    if !word_finite(s[0]) || !word_finite(s[1]) || !word_non_negative(s[2]) {
                        return false;
                    }
                    pos += 4;
                }
                OP_STROKE_LINE => {
                    let Some(s) = words.get(pos..pos + 6) else {
                        return false;
                    };
                    if !word_finite(s[0])
                        || !word_finite(s[1])
                        || !word_finite(s[2])
                        || !word_finite(s[3])
                        || !word_non_negative(s[4])
                    {
                        return false;
                    }
                    pos += 6;
                }
                OP_STROKE_POLYLINE => {
                    let Some(hdr) = words.get(pos..pos + 3) else {
                        return false;
                    };
                    if !word_non_negative(hdr[0]) {
                        return false;
                    }
                    let pt_count = hdr[2] as usize;
                    if pt_count > MAX_POLYLINE_POINTS {
                        return false;
                    }
                    let Some(coord_words) = pt_count.checked_mul(2) else {
                        return false;
                    };
                    let pts_start = pos + 3;
                    let Some(pts_end) = pts_start.checked_add(coord_words) else {
                        return false;
                    };
                    let Some(pts) = words.get(pts_start..pts_end) else {
                        return false;
                    };
                    if pts.iter().any(|&w| !word_finite(w)) {
                        return false;
                    }
                    pos = pts_end;
                }
                OP_CLIP_RECT => {
                    let Some(s) = words.get(pos..pos + 4) else {
                        return false;
                    };
                    if !word_finite(s[0])
                        || !word_finite(s[1])
                        || !word_finite(s[2])
                        || !word_finite(s[3])
                    {
                        return false;
                    }
                    pos += 4;
                }
                OP_RESTORE_CLIP => {}
                _ => return false,
            }
        }
        pos == words.len()
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> DrawListView<'_> {
        DrawListView(words.as_slice())
    }
}
