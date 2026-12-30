//! Numbers: what a Rust scalar is in JavaScript, and what everything Rust can do with one is.
//!
//! A program is lowered by two code generators: `rvalue/` and `intrinsics/` work on rustc's types
//! when a crate is compiled, and `lower/` works on the [`TypeTable`](crate::ir::TypeTable) when a
//! function that touches linear memory is lowered again at link time. A scalar is a [`ScalarKind`]
//! to both, and both ask here, so that one operation is one JavaScript expression wherever it is
//! lowered.
//!
//! # Integers
//!
//! A JS number is a `f64`, so it holds every integer up to 2^53 exactly and not all above it. That
//! covers everything up to 32 bits with room to spare: `i32` and `u32` arithmetic is done in
//! doubles and truncated afterwards, with `| 0` or `>>> 0`. It does not cover 64 and 128 bits.
//! Those are `BigInt`s end to end: a literal ends in `n`, the truncation is `BigInt.asIntN` or
//! `asUintN`, and a value crosses over through an explicit `BigInt()` or `Number()`, because
//! JavaScript throws on `1n + 1`.
//!
//! `isize` and `usize` are 32 bits wide, as on every `wasm32` target.
//!
//! # Floats
//!
//! JavaScript arithmetic is `f64` throughout. An `f32` result is rounded with `Math.fround`, and
//! rounding the `f64` result of one `f32` operation is rounding the exact one. `f16` and `f128`
//! have no representation at all.

mod cast;
mod float;
mod integer;
mod ops;
#[cfg(test)]
mod tests;

pub(crate) use cast::{cast, resize, transmute};
pub(crate) use integer::update;
pub(crate) use ops::{binary, overflowing, unary};

use crate::ir::types::{Int, ScalarKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

impl Int {
    pub(crate) const U32: Int = Int { bits: 32, signed: false };

    /// Whether the values are `BigInt`s rather than numbers.
    pub(crate) fn is_wide(self) -> bool {
        self.bits > 32
    }

    /// The integer that a bit pattern stands for, of which only the lowest bits count.
    ///
    /// Rust stores every integer, a constant like a `match` arm, as an unsigned bit pattern: `-1i64`
    /// is `18446744073709551615`. This is what puts the sign back. A `u128` past `i128::MAX` comes
    /// out negative.
    pub(crate) fn value(self, raw: u128) -> i128 {
        let unused = 128 - u32::from(self.bits);
        match self.signed {
            true => ((raw << unused) as i128) >> unused,
            false => ((raw << unused) >> unused) as i128,
        }
    }

    /// The literal of a bit pattern.
    pub(crate) fn literal(self, raw: u128) -> Expr {
        let value = self.value(raw);
        match (self.is_wide(), self.signed) {
            (false, _) => jsast::num(value as f64),
            (true, true) => jsast::bigint(value),
            (true, false) => jsast::bigint(value as u128),
        }
    }

    /// What a bit pattern is combined with, by exclusive or, for patterns to be in the order of the
    /// values they stand for.
    pub(crate) fn bias(self) -> u128 {
        if self.signed { 1 << (self.bits - 1) } else { 0 }
    }

    /// The smallest and the largest value, as bit patterns.
    fn bounds(self) -> (u128, u128) {
        let all = u128::MAX >> (128 - u32::from(self.bits));
        if self.signed { (all / 2 + 1, all / 2) } else { (0, all) }
    }

    /// `value` modulo the width, which is what makes arithmetic wrap the way Rust's does. A number
    /// is truncated toward zero first.
    pub(crate) fn wrap(self, value: Expr) -> Expr {
        let bits = u32::from(self.bits);
        match (self.is_wide(), self.signed) {
            (true, signed) => jsast::bigint_mask(signed, bits, value),
            (false, true) if bits == 32 => jsast::i32_wrap(value),
            (false, true) => jsast::sign_extend(bits, value),
            (false, false) if bits == 32 => jsast::u32_wrap(value),
            (false, false) => jsast::zero_extend(bits, value),
        }
    }

    /// Whether every value of `other` is one of this type, too.
    fn contains(self, other: Int) -> bool {
        match (self.signed, other.signed) {
            (true, false) => other.bits < self.bits,
            (false, true) => false,
            _ => other.bits <= self.bits,
        }
    }

    pub(crate) fn unsigned(self) -> Int {
        Int { signed: false, ..self }
    }

    /// The bit pattern of `value`, as a number that is not negative.
    fn pattern(self, value: Expr) -> Expr {
        if self.signed { self.unsigned().wrap(value) } else { value }
    }

    /// `lhs * rhs`, right in the bits that [`Int::wrap`] keeps. A double cannot hold the product of
    /// two 32 bit integers.
    fn product(self, lhs: Expr, rhs: Expr) -> Expr {
        match self.bits {
            32 => jsast::imul(lhs, rhs),
            _ => jsast::binary(BinOp::Mul, lhs, rhs),
        }
    }

    /// `value >> amount`, which needs no wrapping. A `BigInt` has no `>>>` and no use for one: the
    /// shift of a value that is not negative is the logical one.
    fn shift_right(self, value: Expr, amount: Expr) -> Expr {
        let op = if self.signed || self.is_wide() { BinOp::Shr } else { BinOp::UShr };
        jsast::binary(op, value, amount)
    }
}

impl From<Int> for ScalarKind {
    fn from(int: Int) -> Self {
        ScalarKind::Int(int)
    }
}

impl ScalarKind {
    pub(crate) fn int(self) -> Option<Int> {
        match self {
            ScalarKind::Int(int) => Some(int),
            _ => None,
        }
    }

    /// `value`, wrapped if this is an integer.
    pub(crate) fn wrap(self, value: Expr) -> Expr {
        self.int().map_or(value.clone(), |int| int.wrap(value))
    }

    /// The literal of a bit pattern; `None` for a function, which has none.
    pub(crate) fn literal(self, raw: u128) -> Option<Expr> {
        Some(match self {
            ScalarKind::Bool => jsast::boolean(raw != 0),
            ScalarKind::Char => Int::U32.literal(raw),
            ScalarKind::Int(int) => int.literal(raw),
            ScalarKind::Float { bits: 32 } => jsast::num(f32::from_bits(raw as u32)),
            ScalarKind::Float { bits: 64 } => jsast::num(f64::from_bits(raw as u64)),
            ScalarKind::Float { .. } | ScalarKind::FnPtr => return None,
        })
    }
}

/// A call of an intrinsic, as the code generator that lowers it sees it.
pub(crate) trait Call {
    /// The argument at `index`, which can be read any number of times.
    fn arg(&self, index: usize) -> Expr;
    /// The generic argument at `index`, if it is a scalar.
    fn generic(&self, index: usize) -> Option<ScalarKind>;
    /// Evaluates `value` before the call, and returns the name of the result.
    fn temp(&self, value: Expr) -> Expr;
    /// Runs `stmt` before the call.
    fn run(&self, stmt: Stmt);
}

/// The value of a call of the numeric intrinsic `name`, or `None` if there is none of that name for
/// its types.
///
/// Those that MIR has an operator for (`wrapping_*`, `unchecked_*`, `*_with_overflow`,
/// `three_way_compare`) never get here: rustc's `LowerIntrinsics` rewrites them for every crate.
pub(crate) fn intrinsic(call: &impl Call, name: &str) -> Option<Expr> {
    if name == "float_to_int_unchecked" {
        let ScalarKind::Float { bits: 32 | 64 } = call.generic(0)? else { return None };
        return cast::truncate(call.generic(1)?.int()?, call.arg(0));
    }
    match call.generic(0)? {
        ScalarKind::Int(int) => integer::intrinsic(call, name, int),
        ScalarKind::Float { bits: bits @ (32 | 64) } => float::intrinsic(call, name, bits),
        // The operands have no bit in common.
        ScalarKind::Bool if name == "disjoint_bitor" => {
            Some(jsast::binary(BinOp::Or, call.arg(0), call.arg(1)))
        }
        _ => None,
    }
}

/// `value` as a float of `bits` bits. It is exact, or the result of one operation on such floats.
fn round(bits: u16, value: Expr) -> Expr {
    if bits == 32 { jsast::fround(value) } else { value }
}

/// `Math.name(args...)`.
fn math(name: &str, args: Vec<Expr>) -> Expr {
    jsast::method_call(jsast::id("Math"), name, args)
}
