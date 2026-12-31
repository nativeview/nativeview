//! Pointer arithmetic, comparison and addresses.

use super::*;

/// `pointer.add(count)`: the pointer moved by `count` elements of `pointee`.
///
/// `MIR`'s `BinOp::Offset` and the `offset` intrinsic land here; the wrapping form,
/// `arith_offset`, is [`wrapping_add`].
///
/// A slot record is immutable, so the result is a *new* record over the same buffer,
/// `{ buf: p.buf, off: p.off + count }`, with the offset counted in pointee units. `count` is a
/// signed element count, so a subtraction reaches this with a negated operand. The inverse is
/// `ptr_offset_from`, which is `a.off - b.off` in elements and `(a.off - b.off) * size` in bytes.
///
/// A byte pointer into wider values has to stay one, or it could never be cast back, so a pointee
/// of one byte goes through `__rt.offset`.
///
/// **A pointer that is an address gets a record here rather than `address + count * size`**, and
/// that is a deliberate division of labour with [`wrapping_add`]. The three forms cannot be told
/// apart at compile time, so answering for all of them costs a run time test at every offset —
/// which also costs the peephole that folds `{ buf: p.buf, off: p.off + n }.buf[...]` down to
/// `p.buf[p.off + n]`, the shape every slice loop is made of. This function is the *strict* offset
/// (`ptr::add`, `ptr::offset`, `BinOp::Offset`), where Rust requires the pointer to be derived
/// from an allocated object whenever the count is non-zero: an address cannot reach it in a
/// program that is not already undefined behaviour, and a zero count folds to the pointer above.
/// The wrapping form, which Rust *does* allow on a provenance free pointer, pays for the test.
///
/// A degenerate record built here anyway — `null().add(1)` in a program that is already wrong —
/// is not silently answered: it has an `off` and no `buf`, and `__rt.addr`, `__rt.ptr_eq` and
/// `__rt.ptr_cmp` throw when they are handed one.
pub(crate) fn add<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointee: Ty<'tcx>,
    pointer: Expr,
    count: Expr,
) -> Expr {
    // `p.add(0)` is `p`, which is worth folding: an empty range's `end` is spelled that way.
    if count == jsast::num(0) {
        return pointer;
    }
    let size = size_of(fx.tcx, pointee);
    // Offsetting a pointer to a zero sized type moves it by no bytes at all.
    if size == Some(0) {
        return pointer;
    }
    if matches!(peel_pattern(peel_transparent(fx.tcx, pointee)).kind(), ty::Array(..)) {
        return jsast::rt_call("offset", vec![pointer, count, jsast::num(size.unwrap_or(1) as f64)]);
    }
    match size {
        // Under the hybrid memory model, `*mut u8` / `*const u8` (1-byte pointees) cross
        // between Object-model `core`/`alloc` helpers and linear memory addresses (numbers).
        // `__rt.offset` handles both, and byte slots.
        Some(1) => jsast::rt_call("offset", vec![pointer, count, jsast::num(1)]),
        _ => {
            let off = jsast::binary(JsBinOp::Add, slot_off(pointer.clone()), count);
            slot(slot_buf(pointer), off)
        }
    }
}

/// `pointer.wrapping_add(count)`: the same offset, on a pointer that may be an address.
///
/// `arith_offset` — which is what `ptr::wrapping_add`, `wrapping_offset` and `wrapping_byte_add`
/// call — is the offset Rust allows on a pointer with no provenance, so this is the one place that
/// has to tell a record from an address, and `__rt.offset(p, count, size)` does it at run time: a
/// number moves by `count * size` bytes, a slot gets a new record, and a byte slot stays
/// one. The strict form ([`add`]) stays inline for the sake of the fold; the division of labour
/// is spelled out there.
///
/// The address arm is not a curiosity: a slice of a zero sized element counts its length by
/// `wrapping_byte_add`ing a dangling pointer, and that is arithmetic on a number.
pub(crate) fn wrapping_add<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointee: Ty<'tcx>,
    pointer: Expr,
    count: Expr,
) -> Expr {
    if count == jsast::num(0) {
        return pointer;
    }
    // The size is the multiplier the address arm needs; a slot never looks at it. An unsized
    // pointee cannot reach a thin offset at all, so the fallback is only there to have one.
    let size = size_of(fx.tcx, pointee).unwrap_or(1);
    jsast::rt_call("offset", vec![pointer, count, jsast::num(size as f64)])
}

/// `a.offset_from(b)`: how many `pointee`s apart two pointers into one buffer are.
///
/// `off` counts pointee units, so this is exactly `a.off - b.off` — no division, and no rounding
/// to worry about in either direction. It answers for a byte slot too, whose `off` is in bytes and
/// whose pointee is a byte.
///
/// `ptr_offset_from_unsigned` is the same expression: Rust promises the difference is
/// non-negative, and a `usize` is the same JavaScript number a non-negative `isize` is.
///
/// Two pointers into *different* buffers are undefined behaviour in Rust, and the subtraction
/// answers with whatever the two unrelated offsets happen to be rather than paying for a check on
/// every call. A zero sized pointee makes the operation undefined behaviour as well (Rust divides
/// by the size); such a pointer is an address here, and subtracting the two addresses is both the
/// closest thing to an answer and what the zero sized slice iterator wants.
pub(crate) fn offset_from<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointee: Ty<'tcx>,
    lhs: Expr,
    rhs: Expr,
) -> Expr {
    let size = size_of(fx.tcx, pointee);
    if size == Some(0) {
        return jsast::binary(JsBinOp::Sub, lhs, rhs);
    }
    if size == Some(1) || is_indirect(fx.tcx, pointee) {
        let mut args = vec![lhs, rhs];
        if let Some(sz) = size.filter(|&s| s > 1) {
            args.push(jsast::num(sz as f64));
        }
        return jsast::rt_call("offset_from", args);
    }
    jsast::binary(JsBinOp::Sub, slot_off(lhs), slot_off(rhs))
}

/// `lhs == rhs` on two pointers of type `pointer_ty`.
///
/// `__rt.ptr_eq(a, b)` is `===` first (so two references to one object, and two numbers, answer
/// immediately), `false` when either side is not an object, and a comparison of `buf`, `off` and
/// `sc` otherwise. `len` is deliberately ignored, which makes comparing a fat pointer with a thin
/// one free.
///
/// Every `==` on a pointer routes here, including the `compares_by_value` checks in `rvalue/`
/// and `intrinsics/`.
pub(crate) fn eq<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointer_ty: Ty<'tcx>,
    lhs: Expr,
    rhs: Expr,
) -> Expr {
    let _ = (fx, pointer_ty);
    jsast::rt_call("ptr_eq", vec![lhs, rhs])
}

/// `lhs != rhs` on two pointers of type `pointer_ty`: the negation of [`eq`].
pub(crate) fn ne<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointer_ty: Ty<'tcx>,
    lhs: Expr,
    rhs: Expr,
) -> Expr {
    jsast::not(eq(fx, pointer_ty, lhs, rhs))
}

/// `lhs < rhs` and its siblings on two pointers of type `pointer_ty`. `op` is one of
/// [`JsBinOp::Lt`], [`JsBinOp::Le`], [`JsBinOp::Gt`] or [`JsBinOp::Ge`].
///
/// `__rt.ptr_cmp(a, b, size)` compares `off` when both sides share a buffer and their [`addr`]
/// otherwise, returns -1, 0 or 1, and is compared against zero with `op`.
pub(crate) fn cmp<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointer_ty: Ty<'tcx>,
    op: JsBinOp,
    lhs: Expr,
    rhs: Expr,
) -> Expr {
    let size = pointer_ty
        .builtin_deref(true)
        .and_then(|pointee| size_of(fx.tcx, pointee))
        .unwrap_or(1);
    jsast::binary(
        op,
        jsast::rt_call("ptr_cmp", vec![lhs, rhs, jsast::num(size as f64)]),
        jsast::num(0),
    )
}

/// The address of `pointer`, as the integer that `ptr.addr()` produces.
///
/// `__rt.addr(p, size_of::<pointee>())` gives every buffer a range of addresses on first sight (a
/// `WeakMap`, so the same buffer keeps it) and returns `base + off * size`, or the number itself for
/// an address.
///
/// The scheme is chosen for four guarantees rather than convenience:
///
/// * `is_null()` is false for every real pointer and true only for `null()`, because a base is
///   never zero;
/// * `NonNull::dangling()` is an alignment, which is below 4096, so it never collides with a base;
/// * an address is a multiple of the element size, so alignment predicates answer correctly;
/// * `fmt::Arguments::as_str` tests `bits & 1`, and its element is 8 bytes wide, so the answer is
///   deterministic.
pub(crate) fn addr<'tcx>(fx: &FnCx<'_, 'tcx>, pointee: Ty<'tcx>, pointer: Expr) -> Expr {
    address(fx, "addr", pointee, pointer)
}

/// The same for `ptr as usize`, which may become a pointer again: that keeps what `pointer` points to
/// where it is found by the integer.
pub(crate) fn expose<'tcx>(fx: &FnCx<'_, 'tcx>, pointee: Ty<'tcx>, pointer: Expr) -> Expr {
    address(fx, "expose", pointee, pointer)
}

fn address<'tcx>(fx: &FnCx<'_, 'tcx>, helper: &str, pointee: Ty<'tcx>, pointer: Expr) -> Expr {
    let size = size_of(fx.tcx, pointee).unwrap_or(1).max(1);
    let mut args = vec![pointer, jsast::num(size as f64)];
    if helper == "expose" {
        let (kind, leaves) = fx.cgu.address_layout(pointee);
        if kind.is_some() || leaves.is_some() {
            args.push(kind.unwrap_or_else(jsast::undefined));
            args.extend(leaves);
        }
    }
    jsast::rt_call(helper, args)
}

// ---------------------------------------------------------------------------------------------
// Runs of elements
// ---------------------------------------------------------------------------------------------
