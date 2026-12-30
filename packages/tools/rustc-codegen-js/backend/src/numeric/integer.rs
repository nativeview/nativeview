//! The intrinsics on integers.
//!
//! What a number needs is spelled out where it is used. What a `BigInt` needs is a function of the
//! runtime (`runtime/core.js`), which goes over its 32 bit words.

use super::*;
use crate::ir::body::{IrBinOp, IrUnOp};

pub(super) fn intrinsic(call: &impl Call, name: &str, int: Int) -> Option<Expr> {
    let arg = |index| call.arg(index);
    let bits = jsast::num(int.bits);
    // The runtime's function of that name, for a `BigInt`.
    let wide = |name: &str| jsast::rt_call(name, vec![arg(0), bits.clone()]);
    let choose = |op| jsast::cond(jsast::binary(op, arg(0), arg(1)), arg(0), arg(1));
    Some(match name {
        "exact_div" => binary(IrBinOp::Div, int.into(), arg(0), arg(1), int.into())?,
        // The operands have no bit in common.
        "disjoint_bitor" => binary(IrBinOp::BitOr, int.into(), arg(0), arg(1), int.into())?,
        "integer_min" => choose(BinOp::Lt),
        "integer_max" => choose(BinOp::Gt),
        "saturating_add" => saturating(call, int, BinOp::Add),
        "saturating_sub" => saturating(call, int, BinOp::Sub),
        "carrying_mul_add" => {
            let mut args: Vec<_> = (0..4).map(arg).collect();
            args.extend([bits, jsast::boolean(int.signed)]);
            jsast::rt_call("carrying_mul_add", args)
        }
        "rotate_left" => rotate(call, int, true),
        "rotate_right" => rotate(call, int, false),
        "ctpop" if int.is_wide() => wide("ctpop"),
        "ctpop" => ones(call, int.pattern(arg(0))),
        "ctlz" | "ctlz_nonzero" if int.is_wide() => wide("ctlz"),
        // It counts in 32 bits. A narrower type has that many leading zeros fewer.
        "ctlz" | "ctlz_nonzero" => {
            let leading = math("clz32", vec![int.pattern(arg(0))]);
            match 32 - int.bits {
                0 => leading,
                unused => jsast::binary(BinOp::Sub, leading, jsast::num(unused)),
            }
        }
        "cttz" | "cttz_nonzero" if int.is_wide() => wide("cttz"),
        // `x & -x` is the lowest bit that is set.
        "cttz" | "cttz_nonzero" => {
            let value = call.temp(arg(0));
            let lowest = jsast::binary(BinOp::BitAnd, value.clone(), jsast::neg(value.clone()));
            let index = jsast::binary(BinOp::Sub, jsast::num(31), math("clz32", vec![lowest]));
            if name == "cttz_nonzero" {
                index
            } else {
                jsast::cond(jsast::binary(BinOp::StrictEq, value, jsast::num(0)), bits, index)
            }
        }
        "bswap" if int.is_wide() => int.wrap(wide("bswap")),
        "bswap" => swap_bytes(call, int),
        "bitreverse" if int.is_wide() => int.wrap(wide("bitreverse")),
        "bitreverse" => reverse_bits(call, int),
        _ => return None,
    })
}

/// What the update `name` of an atomic makes of the value `old`.
pub(crate) fn update(name: &str, int: Int, old: Expr, operand: Expr) -> Option<Expr> {
    let choose = |op, old: Expr, operand: Expr| {
        jsast::cond(jsast::binary(op, operand.clone(), old.clone()), operand, old)
    };
    let op = match name {
        "xadd" => IrBinOp::Add,
        "xsub" => IrBinOp::Sub,
        "and" => IrBinOp::BitAnd,
        "or" => IrBinOp::BitOr,
        "xor" => IrBinOp::BitXor,
        "nand" => {
            let both = binary(IrBinOp::BitAnd, int.into(), old, operand, int.into())?;
            return unary(IrUnOp::Not, int.into(), both);
        }
        // The type says whether the order is the signed one.
        "max" | "umax" => return Some(choose(BinOp::Gt, old, operand)),
        "min" | "umin" => return Some(choose(BinOp::Lt, old, operand)),
        _ => return None,
    };
    binary(op, int.into(), old, operand, int.into())
}

/// The exact result, or the end of the range that it is beyond.
fn saturating(call: &impl Call, int: Int, op: BinOp) -> Expr {
    let exact = call.temp(jsast::binary(op, call.arg(0), call.arg(1)));
    let (min, max) = int.bounds();
    let clamp = |op, bound: u128, otherwise| {
        let bound = int.literal(bound);
        jsast::cond(jsast::binary(op, exact.clone(), bound.clone()), bound, otherwise)
    };
    clamp(BinOp::Gt, max, clamp(BinOp::Lt, min, exact.clone()))
}

/// Two shifts in opposite directions. The amount is a `u32`, and counts modulo the width.
fn rotate(call: &impl Call, int: Int, is_left: bool) -> Expr {
    let value = call.temp(int.pattern(call.arg(0)));
    let (there, back) = match call.arg(1) {
        Expr::Num(amount) => {
            let amount = amount as u128 % u128::from(int.bits);
            let rest = u128::from(int.bits) - amount;
            (int.unsigned().literal(amount), int.unsigned().literal(rest))
        }
        amount => {
            let amount = jsast::binary(BinOp::BitAnd, amount, jsast::num(int.bits - 1));
            let amount = call.temp(if int.is_wide() { jsast::to_bigint(amount) } else { amount });
            let width = int.unsigned().literal(u128::from(int.bits));
            (amount.clone(), jsast::binary(BinOp::Sub, width, amount))
        }
    };
    let (left, right) = if is_left { (there, back) } else { (back, there) };
    // Rotating by nothing needs no care: the shift by the whole width leaves a `u32` as it is, and
    // nothing of anything else.
    int.wrap(jsast::binary(
        BinOp::BitOr,
        jsast::binary(BinOp::Shl, value.clone(), left),
        int.unsigned().shift_right(value, right),
    ))
}

fn and(value: Expr, mask: u32) -> Expr {
    jsast::binary(BinOp::BitAnd, value, jsast::num(mask))
}

fn or(lhs: Expr, rhs: Expr) -> Expr {
    jsast::binary(BinOp::BitOr, lhs, rhs)
}

fn down(value: &Expr, by: u16) -> Expr {
    jsast::binary(BinOp::UShr, value.clone(), jsast::num(by))
}

fn up(value: &Expr, by: u16) -> Expr {
    jsast::binary(BinOp::Shl, value.clone(), jsast::num(by))
}

/// How many bits of a number are set: summed up in pairs, in fours and in bytes, whose sum ends up
/// in the highest byte of a product.
fn ones(call: &impl Call, value: Expr) -> Expr {
    let x = call.temp(value);
    let add = |lhs, rhs| jsast::binary(BinOp::Add, lhs, rhs);
    let steps = [
        jsast::binary(BinOp::Sub, x.clone(), and(down(&x, 1), 0x5555_5555)),
        add(and(x.clone(), 0x3333_3333), and(down(&x, 2), 0x3333_3333)),
        and(add(x.clone(), down(&x, 4)), 0x0f0f_0f0f),
    ];
    for step in steps {
        call.run(jsast::assign_stmt(x.clone(), step));
    }
    down(&jsast::imul(x, jsast::num(0x0101_0101)), 24)
}

fn swap_bytes(call: &impl Call, int: Int) -> Expr {
    if int.bits == 8 {
        return call.arg(0);
    }
    let x = call.temp(int.pattern(call.arg(0)));
    if int.bits == 16 {
        return int.wrap(or(down(&x, 8), up(&x, 8)));
    }
    int.wrap(or(
        or(down(&x, 24), and(down(&x, 8), 0xff00)),
        or(and(up(&x, 8), 0xff_0000), up(&x, 24)),
    ))
}

fn reverse_bits(call: &impl Call, int: Int) -> Expr {
    let x = call.temp(int.pattern(call.arg(0)));
    let swaps = [(1, 0x5555_5555), (2, 0x3333_3333), (4, 0x0f0f_0f0f), (8, 0x00ff_00ff)];
    for (by, mask) in swaps {
        let swapped = or(and(down(&x, by), mask), up(&and(x.clone(), mask), by));
        call.run(jsast::assign_stmt(x.clone(), swapped));
    }
    call.run(jsast::assign_stmt(x.clone(), or(down(&x, 16), up(&x, 16))));
    // It happened in 32 bits, so a narrower value is at their upper end.
    int.wrap(if int.bits == 32 { x } else { down(&x, 32 - int.bits) })
}
