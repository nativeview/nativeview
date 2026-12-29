//! Integers: number or `BigInt`, masks and literals.

use super::*;

/// Which JavaScript numeric type holds a Rust integer.
///
/// A JS number is a `f64`, so it represents every integer up to 2^53 exactly and none above it.
/// That covers everything up to 32 bits with room to spare, which is why `i32`/`u32` arithmetic
/// can be done in doubles and truncated afterwards with `| 0` / `>>> 0`. It does not cover 64 or
/// 128 bit integers, which are therefore `BigInt`s end to end: literals print with a trailing `n`,
/// truncation is `BigInt.asIntN`/`asUintN`, and every value crossing the boundary in either
/// direction goes through an explicit `BigInt()`/`Number()` conversion (see `rvalue/`).
///
/// `isize`/`usize` are *not* wide: the backend compiles for `wasm32-unknown-unknown`, so they are
/// exactly 32 bits. That is the whole reason for the target choice — it makes the pointer width a
/// fact of the compilation rather than an assumption the JS side has to uphold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IntRepr {
    /// A JS number, truncated with the bitwise operators.
    Number,
    /// A JS `BigInt`, truncated with `BigInt.asIntN`/`BigInt.asUintN`.
    BigInt,
}

/// How values of `ty` are represented, for any integer type. Non-integers report [`IntRepr::Number`],
/// which is what `bool`, `char` and the floats all are.
pub(crate) fn int_repr<'tcx>(ty: Ty<'tcx>) -> IntRepr {
    match ty.kind() {
        ty::Int(ty::IntTy::I64 | ty::IntTy::I128) | ty::Uint(ty::UintTy::U64 | ty::UintTy::U128) => {
            IntRepr::BigInt
        }
        _ => IntRepr::Number,
    }
}

/// The signedness and width of an integer type, or `None` if `ty` is not an integer.
///
/// `isize`/`usize` report the target's pointer width, read off `tcx.data_layout` rather than
/// assumed: on `wasm32-unknown-unknown` that is 32, and everything downstream — masking, casts,
/// switch case values — follows from it.
pub(crate) fn int_info<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<(bool, u32)> {
    let pointer_bits = tcx.data_layout.pointer_size().bits() as u32;
    let bits = |width: Option<u64>| width.map_or(pointer_bits, |w| w as u32);
    match ty.kind() {
        ty::Int(int_ty) => Some((true, bits(int_ty.bit_width()))),
        ty::Uint(uint_ty) => Some((false, bits(uint_ty.bit_width()))),
        _ => None,
    }
}

/// Truncates `value` to an integer of the given width and signedness, in the given representation.
///
/// Every arithmetic result goes through this, which is what makes the emitted JavaScript wrap the
/// way Rust does.
pub(crate) fn mask(repr: IntRepr, signed: bool, bits: u32, value: Expr) -> Expr {
    match repr {
        IntRepr::BigInt => jsast::bigint_mask(signed, bits, value),
        // A number-repr integer is at most 32 bits wide (see `IntRepr`), so the bitwise operators
        // — which convert to int32/uint32 first — truncate exactly.
        IntRepr::Number => match (signed, bits) {
            (_, 33..) => value,
            (true, 32) => jsast::i32_wrap(value),
            (true, _) => jsast::sign_extend(bits, value),
            (false, 32) => jsast::u32_wrap(value),
            (false, _) => jsast::zero_extend(bits, value),
        },
    }
}

/// Whether an integer cast from `(from_signed, from_bits)` to `(to_signed, to_bits)` is strictly
/// value-preserving and therefore needs no width/sign truncation mask in JavaScript.
///
/// - Same signedness and same or wider destination (`u8 -> u32`, `u32 -> usize`, `i8 -> i32`,
///   `i32 -> i64`, `u64 -> u128`, etc.): every source value already lies in the destination range.
/// - Unsigned to strictly wider signed (`u8 -> i16/i32/i64`, `u16 -> i32/i64`, `u32 -> i64/i128`,
///   `u64 -> i128`): `[0, 2^N - 1] ⊂ [-2^(M-1), 2^(M-1) - 1]` for `N < M`.
pub(crate) fn int_cast_is_noop(
    from_signed: bool,
    from_bits: u32,
    to_signed: bool,
    to_bits: u32,
) -> bool {
    (from_signed == to_signed && from_bits <= to_bits)
        || (!from_signed && to_signed && from_bits < to_bits)
}

/// Truncates a value of type `ty` if `ty` is an integer, and leaves it alone otherwise.
pub(crate) fn mask_ty<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>, value: Expr) -> Expr {
    match int_info(tcx, ty) {
        Some((signed, bits)) => mask(int_repr(ty), signed, bits, value),
        None => value,
    }
}

/// Reinterprets the low `bits` bits of a raw bit pattern as an integer of that signedness.
///
/// MIR stores every integer scalar — a constant, a `SwitchInt` case value — as an unsigned bit
/// pattern, so `-1i64` arrives as `18446744073709551615`. This is the one place that puts the sign
/// back.
pub(crate) fn resign(signed: bool, bits: u32, raw: u128) -> i128 {
    if signed && bits < 128 && (raw >> (bits - 1)) & 1 == 1 {
        (raw as i128).wrapping_sub(1i128 << bits)
    } else {
        raw as i128
    }
}

/// A `BigInt` literal for a raw bit pattern of the given width and signedness.
pub(crate) fn wide_int_literal(signed: bool, bits: u32, raw: u128) -> Expr {
    if signed { jsast::bigint(resign(true, bits, raw)) } else { jsast::bigint(raw) }
}

/// A literal for a raw integer bit pattern of type `ty`, in whichever representation `ty` uses.
///
/// This is the one place that knows how an integer literal is spelled; `constant/` and the
/// `SwitchInt` lowering both go through it, so a `i64` value comes out as `123n` and a `usize` one
/// as `123`. Returns `None` when `ty` is not an integer type.
pub(crate) fn int_literal<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>, raw: u128) -> Option<Expr> {
    let (signed, bits) = int_info(tcx, ty)?;
    Some(match int_repr(ty) {
        IntRepr::BigInt => wide_int_literal(signed, bits, raw),
        IntRepr::Number => jsast::num(resign(signed, bits, raw) as f64),
    })
}

/// A literal for an already decoded integer scalar of type `ty`.
pub(crate) fn scalar_int_literal<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: Ty<'tcx>,
    int: ScalarInt,
) -> Option<Expr> {
    int_literal(tcx, ty, int.to_uint(int.size()))
}
