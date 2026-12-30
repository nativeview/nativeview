//! The intrinsics on floats.

use super::*;

/// Every double from here on is an integer.
const INTEGERS: f64 = (1u64 << 52) as f64;

pub(super) fn intrinsic(call: &impl Call, name: &str, bits: u16) -> Option<Expr> {
    let arg = |index| call.arg(index);
    let args = |count| (0..count).map(arg).collect();
    let operate = |op| jsast::binary(op, arg(0), arg(1));
    let value = match name {
        // These turn an `f32` into one, although they compute in `f64`.
        "floor" | "ceil" | "trunc" => return Some(math(name, args(1))),
        "fabs" => return Some(math("abs", args(1))),
        // Both are IEEE 754's `minimum` and `maximum`: `-0` is less than `0`, and `NaN` wins.
        "minimum" => return Some(math("min", args(2))),
        "maximum" => return Some(math("max", args(2))),
        "minimum_number_nsz" => return Some(number(call, BinOp::Lt)),
        "maximum_number_nsz" => return Some(number(call, BinOp::Gt)),
        "round" => return Some(half_away(call)),
        "round_ties_even" => return Some(half_even(call)),
        "copysign" => return Some(jsast::rt_call("copysign", args(2))),
        "sqrt" | "sin" | "cos" | "exp" | "log" | "log2" | "log10" => math(name, args(1)),
        "exp2" => math("pow", vec![jsast::num(2), arg(0)]),
        "powi" => math("pow", args(2)),
        "powf" => jsast::rt_call("pow", args(2)),
        "fma" => return Some(jsast::rt_call(if bits == 32 { "fmaf" } else { "fma" }, args(3))),
        // This one may be rounded twice.
        "fmuladd" => {
            let product = jsast::binary(BinOp::Mul, arg(0), arg(1));
            jsast::binary(BinOp::Add, product, arg(2))
        }
        "fadd_fast" | "fadd_algebraic" => operate(BinOp::Add),
        "fsub_fast" | "fsub_algebraic" => operate(BinOp::Sub),
        "fmul_fast" | "fmul_algebraic" => operate(BinOp::Mul),
        "fdiv_fast" | "fdiv_algebraic" => operate(BinOp::Div),
        "frem_fast" | "frem_algebraic" => operate(BinOp::Rem),
        _ => return None,
    };
    Some(round(bits, value))
}

/// The operand that `op` holds for, or the one that is not `NaN`.
fn number(call: &impl Call, op: BinOp) -> Expr {
    let (x, y) = (call.arg(0), call.arg(1));
    let is_nan = jsast::binary(BinOp::StrictNe, y.clone(), y.clone());
    let take_x = jsast::binary(BinOp::Or, jsast::binary(op, x.clone(), y.clone()), is_nan);
    jsast::cond(take_x, x, y)
}

/// Rust rounds a half away from zero, and `Math.round` rounds it up.
fn half_away(call: &impl Call) -> Expr {
    let x = call.temp(call.arg(0));
    let round = |value| math("round", vec![value]);
    let is_negative = jsast::binary(BinOp::Lt, x.clone(), jsast::num(0));
    jsast::cond(is_negative, jsast::neg(round(jsast::neg(x.clone()))), round(x))
}

/// The nearest integer, and the even one of two that are equally near.
///
/// A sum with 2^52 has no bits left for a fraction, so the addition itself rounds that way. Zero
/// and whatever is an integer anyway stay as they are, `NaN` too.
fn half_even(call: &impl Call) -> Expr {
    let x = call.temp(call.arg(0));
    let large = || jsast::num(INTEGERS);
    let is_fraction = jsast::binary(
        BinOp::And,
        x.clone(),
        jsast::binary(BinOp::Lt, math("abs", vec![x.clone()]), large()),
    );
    let nearest = |sum| jsast::binary(BinOp::Sub, sum, large());
    let positive = nearest(jsast::binary(BinOp::Add, x.clone(), large()));
    let negative = jsast::neg(nearest(jsast::binary(BinOp::Sub, large(), x.clone())));
    let is_negative = jsast::binary(BinOp::Lt, x.clone(), jsast::num(0));
    jsast::cond(is_fraction, jsast::cond(is_negative, negative, positive), x)
}
