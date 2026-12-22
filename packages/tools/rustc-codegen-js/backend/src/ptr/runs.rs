//! Runs of elements: copies, fills and byte comparisons.

use super::*;

/// `ptr::copy(src, dst, count)` and `ptr::copy_nonoverlapping(src, dst, count)`, as the statement
/// that performs the move. `overlapping` picks between the two.
///
/// The helper moves `count` *elements*, because `off` counts elements: `__rt.copy` is correct when
/// the two ranges overlap (it copies away from the overlap, or hands the whole run to
/// `copyWithin`), and `__rt.copy_nonoverlapping` is the same loop without the direction test.
///
/// A byte for byte copy of an aggregate produces an independent value, and assigning a JavaScript
/// object would produce an alias, so an aggregate element is *cloned* on the way across — the
/// helper takes the clone as a function, built here from `value::clone_expr`, and the argument is
/// absent for the element types that copy by value.
///
/// The two pointers must agree on their scale: a copy between a plain slot and the byte view of a
/// wider buffer has no meaning in a model where a buffer holds values rather than bytes, and the
/// helper throws rather than guessing.
pub(crate) fn copy<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointee: Ty<'tcx>,
    dst: Expr,
    src: Expr,
    count: Expr,
    overlapping: bool,
) -> Vec<Stmt> {
    let tcx = fx.tcx;
    // Moving a run of zero sized values moves nothing at all; the arguments are places, so there
    // is nothing left to evaluate either.
    if is_zst(tcx, pointee) {
        return Vec::new();
    }
    let name = if overlapping { "copy" } else { "copy_nonoverlapping" };
    let mut args = vec![dst, src, count];
    if crate::value::needs_clone(tcx, pointee) {
        args.push(jsast::arrow(
            vec![CLONE_PARAM.to_string()],
            crate::value::clone_expr(tcx, pointee, jsast::id(CLONE_PARAM)),
        ));
    }
    vec![jsast::expr_stmt(jsast::rt_call(name, args))]
}

/// The parameter of the clone function [`copy`] hands the runtime, named the way `value/` names
/// the one it builds for an array copy: `$`-prefixed, so it cannot shadow a local.
pub(super) const CLONE_PARAM: &str = "$e";

/// `ptr::write_bytes(dst, byte, count)`, as the statement that performs the fill.
///
/// A byte pattern only names a value in a model where a value is bytes. Two cases do survive the
/// translation, and they are the two the standard library actually uses:
///
/// * a one byte pointee, where the pattern *is* the value — sign extended for an `i8`, so that
///   `write_bytes(p, 0xff, n)` leaves `-1`s behind;
/// * a zero pattern on any other scalar, which is that scalar's zero — `0`, `0n`, `false`, or the
///   null address for a pointer. The test that the pattern really is zero is left to run time,
///   because the byte is rarely a literal by the time it arrives here.
///
/// An aggregate pointee is a zombie: `{ x: 0, y: 0 }` is not something a byte count can describe,
/// and a program that zeroes a struct through a raw pointer is doing something this model has no
/// answer for.
pub(crate) fn write_bytes<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointee: Ty<'tcx>,
    dst: Expr,
    byte: Expr,
    count: Expr,
) -> Vec<Stmt> {
    let tcx = fx.tcx;
    if is_zst(tcx, pointee) {
        return Vec::new();
    }
    let pointee = peel_pattern(peel_transparent(tcx, pointee));
    let one_byte = size_of(tcx, pointee) == Some(1)
        && matches!(pointee.kind(), ty::Int(_) | ty::Uint(_) | ty::Bool);
    let args = if one_byte {
        // `bool` is one byte and its only valid patterns are 0 and 1, which `!!` maps to `false`
        // and `true`; an `i8` needs the pattern read as signed.
        let value = match pointee.kind() {
            ty::Bool => jsast::not(jsast::not(byte)),
            _ => match crate::value::int_info(tcx, pointee) {
                Some((true, bits)) => {
                    crate::value::mask(crate::value::int_repr(pointee), true, bits, byte)
                }
                _ => byte,
            },
        };
        vec![dst, value, count]
    } else {
        let Some(zero) = zero_value(tcx, pointee) else {
            return vec![jsast::expr_stmt(fx.zombie(format!(
                "`write_bytes` on `{pointee}` is not supported by rustc_codegen_js: a byte \
                 pattern names a value only for a one byte pointee, and zero for a scalar one"
            )))];
        };
        vec![dst, byte, count, zero]
    };
    vec![jsast::expr_stmt(jsast::rt_call("write_bytes", args))]
}

/// The value a zeroed `ty` holds, for the types where zeroing means something here.
pub(super) fn zero_value<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<Expr> {
    match ty.kind() {
        ty::Int(_) | ty::Uint(_) => crate::value::int_literal(tcx, ty, 0),
        ty::Float(_) | ty::Char => Some(jsast::num(0)),
        ty::Bool => Some(jsast::boolean(false)),
        // A zeroed pointer is the null address, which is the number zero.
        ty::RawPtr(..) => Some(jsast::num(0)),
        _ => None,
    }
}

/// `compare_bytes(a, b, count)`: the lexicographic comparison of two runs of bytes, as a negative,
/// zero or positive number.
///
/// The intrinsic is declared over `*const u8`, so both pointers arrive as whatever the cast to a
/// byte pointer produced, and `__rt.compare_bytes` reads the answer off that: two unscaled byte
/// buffers compare element by element, because for a byte buffer the byte count *is* the element
/// count, which is what makes the bytewise `PartialEq` of `str` and `[u8]` exact; two scaled slots
/// of equal `sc` compare `count / sc` elements, which is what makes `[i32] == [i32]` work; and a
/// pair that agrees on neither throws rather than answering about bytes that do not exist.
pub(crate) fn compare_bytes(lhs: Expr, rhs: Expr, count: Expr) -> Expr {
    jsast::rt_call("compare_bytes", vec![lhs, rhs, count])
}

// ---------------------------------------------------------------------------------------------
// Converting between pointer forms
// ---------------------------------------------------------------------------------------------
