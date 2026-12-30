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
/// helper takes the copy as a function ([`crate::copy`]), and the argument is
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
    let clone = fx.cgu.copy_fn(pointee);
    vec![copy_call(name, dst, src, count, clone, elem_spec_of(fx, pointee))]
}

/// `__rt.copy(dst, src, count, clone, spec)`, for both lowerers. `spec` is what the elements are
/// ([`elem_spec`]): either pointer may turn out to name linear memory, where an element is as many
/// bytes as its type says rather than one JavaScript value.
pub(crate) fn copy_call(
    helper: &str,
    dst: Expr,
    src: Expr,
    count: Expr,
    clone: Option<Expr>,
    spec: Option<Expr>,
) -> Stmt {
    let mut args = vec![dst, src, count];
    if clone.is_some() || spec.is_some() {
        args.push(clone.unwrap_or_else(jsast::undefined));
    }
    args.extend(spec);
    jsast::expr_stmt(jsast::rt_call(helper, args))
}

/// The element spec of a run over `pointee`.
fn elem_spec_of<'tcx>(fx: &FnCx<'_, 'tcx>, pointee: Ty<'tcx>) -> Option<Expr> {
    elem_spec(fx.cgu.elem_kind(pointee), size_of(fx.tcx, pointee).unwrap_or(1))
}

/// `ptr::write_bytes(dst, byte, count)`, as the statement that performs the fill.
///
/// A byte pattern names a value when the element has a kind, which says how to read it, and for a
/// `u8` it *is* the value. An aggregate in the object model has no bytes, but it does have a zero,
/// which is what `mem::zeroed` and every fill in the standard library ask for; the byte is rarely a
/// literal by the time it arrives here, so the runtime refuses any other pattern.
pub(crate) fn write_bytes<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointee: Ty<'tcx>,
    dst: Expr,
    byte: Expr,
    count: Expr,
) -> Vec<Stmt> {
    if is_zst(fx.tcx, pointee) {
        return Vec::new();
    }
    // Arrays are filled by their elements, which know what any byte makes of them.
    if let ty::Array(element, width) = peel_pattern(peel_transparent(fx.tcx, pointee)).kind() {
        let width = width.try_to_target_usize(fx.tcx).unwrap_or(0);
        let first = array_call(fx, "unwindow", vec![dst], width, element);
        let count = jsast::binary(JsBinOp::Mul, count, jsast::num(width as f64));
        return write_bytes(fx, element, first, byte, count);
    }
    let zero = crate::alloc_support::vec_zero_arg(fx.cgu, pointee);
    if zero == jsast::null() {
        return vec![jsast::expr_stmt(fx.zombie(format!(
            "`write_bytes` on `{pointee}` is not supported by rustc_codegen_js: the type has no \
             zero value to fill with"
        )))];
    }
    vec![fill_call(dst, byte, count, zero, elem_spec_of(fx, pointee))]
}

/// `__rt.write_bytes(dst, byte, count, zero, spec)`, for both lowerers. A `u8` needs neither.
pub(crate) fn fill_call(
    dst: Expr,
    byte: Expr,
    count: Expr,
    zero: Expr,
    spec: Option<Expr>,
) -> Stmt {
    let mut args = vec![dst, byte, count];
    if let Some(spec) = spec {
        args.extend([zero, spec]);
    }
    jsast::expr_stmt(jsast::rt_call("write_bytes", args))
}

/// Whether two JavaScript arrays of scalars hold the same values. `rhs` is named once per element.
pub(crate) fn arrays_equal(lhs: Expr, rhs: Expr) -> Expr {
    let same =
        jsast::binary(JsBinOp::StrictEq, jsast::id("$e"), jsast::index(rhs, jsast::id("$i")));
    let test = jsast::arrow(vec!["$e".to_owned(), "$i".to_owned()], same);
    jsast::method_call(lhs, "every", vec![test])
}

/// A slice of `len` elements starting `byte_offset` bytes into a `static`, whose storage is an
/// array or, once the link has decided so, linear memory: `__rt.slice` asks the binding.
pub(crate) fn static_slice(
    binding: Expr,
    len: u64,
    kind: Option<Expr>,
    byte_offset: u64,
    stride: u64,
) -> Expr {
    let mut args = vec![binding, jsast::num(len as f64)];
    let kind = kind.filter(|k| *k != jsast::string("u8"));
    if kind.is_some() || byte_offset != 0 {
        args.push(kind.unwrap_or_else(jsast::null));
    }
    if byte_offset != 0 {
        args.push(jsast::num(byte_offset.checked_div(stride).unwrap_or(0) as f64));
        args.push(jsast::num(byte_offset as f64));
    }
    jsast::rt_call("slice", args)
}

/// `compare_bytes(a, b, count)`: the lexicographic comparison of two runs of bytes, as a negative,
/// zero or positive number.
///
/// The intrinsic is declared over `*const u8`, so both pointers arrive as whatever the cast to a
/// byte pointer produced, and `__rt.compare_bytes` compares the bytes there, in linear memory or
/// encoded from the values that hold them.
pub(crate) fn compare_bytes(lhs: Expr, rhs: Expr, count: Expr) -> Expr {
    jsast::rt_call("compare_bytes", vec![lhs, rhs, count])
}

// ---------------------------------------------------------------------------------------------
// Converting between pointer forms
// ---------------------------------------------------------------------------------------------
