//! `as`, between scalars.

use super::*;

/// The scalar values of a `char` fit in 21 bits.
const CHAR: Int = Int { bits: 21, signed: false };

/// `value as to`, or `None` if Rust has no such cast.
pub(crate) fn cast(from: ScalarKind, to: ScalarKind, value: Expr) -> Option<Expr> {
    let from_int = match from {
        ScalarKind::Char => Some(CHAR),
        _ => from.int(),
    };
    Some(match (from_int, from, to) {
        // Only a `u8` can become a `char`, and every one is.
        (Some(_), _, ScalarKind::Char) => value,
        (_, ScalarKind::Bool, ScalarKind::Int(to)) => {
            jsast::cond(value, to.literal(1), to.literal(0))
        }
        (Some(from), _, ScalarKind::Int(to)) => resize(from, to, value),
        (Some(from), _, ScalarKind::Float { bits: bits @ (32 | 64) }) => {
            match (from.is_wide(), bits) {
                // A detour over a double would round twice.
                (true, 32) => jsast::rt_call("big_f32", vec![value]),
                (true, _) => jsast::to_number(value),
                (false, _) => round(bits, value),
            }
        }
        (_, ScalarKind::Float { bits: 64 }, ScalarKind::Float { bits: 32 }) => round(32, value),
        (_, ScalarKind::Float { bits: 32 | 64 }, ScalarKind::Float { bits: 32 | 64 }) => value,
        (_, ScalarKind::Float { bits: 32 | 64 }, ScalarKind::Int(to)) => saturate(to, value),
        _ => return None,
    })
}

/// An integer in another width and signedness.
///
/// A `BigInt` is truncated before it becomes a number, never after: `Number(2n ** 64n - 1n)` is
/// rounded to `2 ** 64`, whose lowest 32 bits are not the ones that the cast owes.
pub(crate) fn resize(from: Int, to: Int, value: Expr) -> Expr {
    match (from.is_wide(), to.is_wide()) {
        (true, false) => jsast::to_number(to.wrap_wide(value)),
        (false, true) if to.contains(from) => jsast::to_bigint(value),
        (false, true) => to.wrap(jsast::to_bigint(value)),
        _ if to.contains(from) => value,
        _ => to.wrap(value),
    }
}

/// The integer closest to a float, which is 0 for `NaN`.
fn saturate(to: Int, value: Expr) -> Expr {
    if to.is_wide() {
        let args = vec![value, jsast::num(to.bits), jsast::boolean(to.signed)];
        return jsast::rt_call("f2i_big", args);
    }
    let (min, max) = to.bounds();
    jsast::rt_call("f2i", vec![value, to.literal(min), to.literal(max)])
}

/// A float that is promised to be in range without its fraction.
pub(super) fn truncate(to: Int, value: Expr) -> Option<Expr> {
    Some(match to.is_wide() {
        true => jsast::to_bigint(math("trunc", vec![value])),
        false => to.wrap(value),
    })
}

/// The bits of `value` as a scalar of the same size, or `None` if `to` is of another one.
pub(crate) fn transmute(from: ScalarKind, to: ScalarKind, value: Expr) -> Option<Expr> {
    if from == to {
        return Some(value);
    }
    Some(match (from, to) {
        (ScalarKind::Bool, ScalarKind::Int(to)) if to.bits == 8 => {
            jsast::cond(value, to.literal(1), to.literal(0))
        }
        (ScalarKind::Int(from), ScalarKind::Bool) if from.bits == 8 => {
            jsast::binary(BinOp::StrictNe, value, jsast::num(0))
        }
        // A `char` is its scalar value, which every type of 32 bits holds.
        (ScalarKind::Char, ScalarKind::Int(int)) | (ScalarKind::Int(int), ScalarKind::Char)
            if int.bits == 32 =>
        {
            value
        }
        (ScalarKind::Int(from), ScalarKind::Int(to)) if from.bits == to.bits => to.wrap(value),
        (ScalarKind::Float { bits: bits @ (32 | 64) }, ScalarKind::Int(to)) if bits == to.bits => {
            let sign = if to.signed { 'i' } else { 'u' };
            jsast::rt_call(format!("f{bits}_{sign}{bits}"), vec![value])
        }
        (ScalarKind::Int(from), ScalarKind::Float { bits: bits @ (32 | 64) })
            if bits == from.bits =>
        {
            jsast::rt_call(format!("u{bits}_f{bits}"), vec![value])
        }
        _ => return None,
    })
}
