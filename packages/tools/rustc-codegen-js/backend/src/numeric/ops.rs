//! The operators.

use super::*;
use crate::ir::body::{IrBinOp, IrUnOp};

/// `lhs op rhs` where `op` is a comparison. Every scalar compares by value: a function is the same
/// object wherever its address is taken.
fn relation(op: IrBinOp, lhs: Expr, rhs: Expr) -> Option<Expr> {
    let js_op = match op {
        IrBinOp::Eq => BinOp::StrictEq,
        IrBinOp::Ne => BinOp::StrictNe,
        IrBinOp::Lt => BinOp::Lt,
        IrBinOp::Le => BinOp::Le,
        IrBinOp::Gt => BinOp::Gt,
        IrBinOp::Ge => BinOp::Ge,
        IrBinOp::Cmp => return Some(three_way(lhs, rhs)),
        _ => return None,
    };
    Some(jsast::binary(js_op, lhs, rhs))
}

/// The `core::cmp::Ordering` of two scalars. It is `repr(i8)`, so its values are plain numbers.
fn three_way(lhs: Expr, rhs: Expr) -> Expr {
    let is_less = jsast::binary(BinOp::Lt, lhs.clone(), rhs.clone());
    let is_equal = jsast::binary(BinOp::StrictEq, lhs, rhs);
    jsast::cond(is_less, jsast::num(-1), jsast::cond(is_equal, jsast::num(0), jsast::num(1)))
}

/// `lhs op rhs` between two values of `kind`, except that the amount of a shift has a type of its
/// own. `None` if Rust has no such operator for them.
pub(crate) fn binary(
    op: IrBinOp,
    kind: ScalarKind,
    lhs: Expr,
    rhs: Expr,
    amount: ScalarKind,
) -> Option<Expr> {
    if op == IrBinOp::Cmp && !matches!(kind, ScalarKind::Int(_) | ScalarKind::Bool | ScalarKind::Char) {
        return None;
    }
    if let Some(value) = relation(op, lhs.clone(), rhs.clone()) {
        return Some(value);
    }
    let js_op = match op {
        IrBinOp::Add | IrBinOp::AddUnchecked => BinOp::Add,
        IrBinOp::Sub | IrBinOp::SubUnchecked => BinOp::Sub,
        IrBinOp::Mul | IrBinOp::MulUnchecked => BinOp::Mul,
        IrBinOp::Div => BinOp::Div,
        IrBinOp::Rem => BinOp::Rem,
        IrBinOp::BitAnd => BinOp::BitAnd,
        IrBinOp::BitOr => BinOp::BitOr,
        IrBinOp::BitXor => BinOp::BitXor,
        IrBinOp::Shl | IrBinOp::ShlUnchecked => BinOp::Shl,
        IrBinOp::Shr | IrBinOp::ShrUnchecked => BinOp::Shr,
        _ => return None,
    };
    let int = match kind {
        ScalarKind::Int(int) => int,
        ScalarKind::Bool => {
            let js_op = match js_op {
                BinOp::BitAnd => BinOp::And,
                BinOp::BitOr => BinOp::Or,
                BinOp::BitXor => BinOp::StrictNe,
                _ => return None,
            };
            return Some(jsast::binary(js_op, lhs, rhs));
        }
        ScalarKind::Float { bits: bits @ (32 | 64) } => {
            let is_arithmetic =
                matches!(js_op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem);
            return is_arithmetic.then(|| round(bits, jsast::binary(js_op, lhs, rhs)));
        }
        _ => return None,
    };
    Some(match js_op {
        // `Math.imul` returns an `i32`.
        BinOp::Mul if int.bits == 32 && int.signed => int.product(lhs, rhs),
        BinOp::Mul => int.wrap(int.product(lhs, rhs)),
        BinOp::Shl => {
            let shifted = jsast::binary(js_op, lhs, shift_amount(int, amount.int()?, rhs));
            if int.bits == 32 && int.signed { shifted } else { int.wrap(shifted) }
        }
        BinOp::Shr => int.shift_right(lhs, shift_amount(int, amount.int()?, rhs)),
        // The bits of two values in range are in range, but for `u32`: JavaScript returns an `i32`.
        BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor if int != Int::U32 => {
            jsast::binary(js_op, lhs, rhs)
        }
        // A division of numbers is truncated toward zero by the wrapping, as Rust's is.
        _ => int.wrap(jsast::binary(js_op, lhs, rhs)),
    })
}

/// What an `int` is shifted by. MIR takes the amount modulo the width.
fn shift_amount(int: Int, from: Int, amount: Expr) -> Expr {
    let last = u32::from(int.bits - 1);
    let amount = match (int.is_wide(), from.is_wide()) {
        (true, false) => jsast::to_bigint(amount),
        // `Number` rounds a large `BigInt`, so its lowest bits go first.
        (false, true) => jsast::to_number(Int::U32.wrap_wide(amount)),
        _ => amount,
    };
    match int.is_wide() {
        true => jsast::binary(BinOp::BitAnd, amount, jsast::bigint(last)),
        // JavaScript takes it modulo 32 by itself.
        false if int.bits == 32 => amount,
        false => jsast::binary(BinOp::BitAnd, amount, jsast::num(last)),
    }
}

impl Int {
    /// The `BigInt` `value` modulo the width, still a `BigInt`.
    pub(super) fn wrap_wide(self, value: Expr) -> Expr {
        jsast::bigint_mask(self.signed, u32::from(self.bits), value)
    }
}

/// The parts of an operation that reports whether it overflowed.
pub(crate) struct Overflowing {
    /// Stores the exact result. The other two read it.
    pub(crate) exact: Expr,
    pub(crate) wrapped: Expr,
    pub(crate) overflowed: Expr,
}

/// `lhs op rhs` for one of the `*WithOverflow` operators, by way of the variable `exact`.
///
/// The product of two 32 bit integers may be rounded. One that is large enough for that does not fit,
/// so whether it does can be told, but not what is left of it.
pub(crate) fn overflowing(
    op: IrBinOp,
    int: Int,
    lhs: Expr,
    rhs: Expr,
    exact: Expr,
) -> Option<Overflowing> {
    let js_op = match op {
        IrBinOp::AddWithOverflow => BinOp::Add,
        IrBinOp::SubWithOverflow => BinOp::Sub,
        IrBinOp::MulWithOverflow => BinOp::Mul,
        _ => return None,
    };
    let fits = int.wrap(exact.clone());
    let wrapped = match js_op {
        BinOp::Mul if int.bits == 32 => {
            binary(IrBinOp::Mul, int.into(), lhs.clone(), rhs.clone(), int.into())?
        }
        _ => fits.clone(),
    };
    Some(Overflowing {
        exact: jsast::assign(exact.clone(), jsast::binary(js_op, lhs, rhs)),
        overflowed: jsast::binary(BinOp::StrictNe, fits, exact),
        wrapped,
    })
}

/// `op value`, or `None` if Rust has no such operator for `kind`.
pub(crate) fn unary(op: IrUnOp, kind: ScalarKind, value: Expr) -> Option<Expr> {
    Some(match (op, kind) {
        (IrUnOp::Not, ScalarKind::Bool) => jsast::not(value),
        // The complement of a value in range is in range, and JavaScript's is signed.
        (IrUnOp::Not, ScalarKind::Int(int)) if int.signed => jsast::bit_not(value),
        (IrUnOp::Not, ScalarKind::Int(int)) => int.wrap(jsast::bit_not(value)),
        (IrUnOp::Neg, ScalarKind::Int(int)) => int.wrap(jsast::neg(value)),
        (IrUnOp::Neg, ScalarKind::Float { bits: 32 | 64 }) => jsast::neg(value),
        _ => return None,
    })
}
