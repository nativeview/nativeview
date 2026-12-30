//! The rows of `ptr::cast_pointer` for a struct as something else: a header with a tail, or what
//! `ptr/structs/` finds in it.

use super::super::*;
use super::fat::tail_element_size;
use super::sequenced;

/// The row of [`super::cast_pointer`] that reshapes a heap block into a **header plus an unsized tail**.
///
/// `Rc<[T]>` and `Arc<[T]>` are the common ones: `allocate_for_slice` allocates a byte granular
/// block, casts it to the element type, rebuilds it as a `*mut [T]` of the tail's length and then
/// casts *that* to a `*mut RcInner<[T]>`. So the length arrives on the source record and nowhere
/// else -- a thin source has no metadata at all, and there is nothing to reshape by.
///
/// `__rt.retype_rc` does the reshape and returns the `{ ptr, meta }` a pointer to such a struct is;
/// `runtime/heap.js` documents the block layout and the two arrival states it accepts.
pub(super) fn reshape_to_tail<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from: Ty<'tcx>,
    to: Ty<'tcx>,
    to_pointee: Ty<'tcx>,
    value: Expr,
) -> Expr {
    let Some(element_size) = tail_element_size(fx, to) else {
        return fx.zombie(format!(
            "rustc_codegen_js cannot build a pointer to `{to_pointee}`: only a slice or `str` tail \
             of sized elements is supported"
        ));
    };
    if !matches!(from.kind(), ty::Slice(_) | ty::Str) {
        return fx.zombie(format!(
            "rustc_codegen_js cannot cast a pointer to `{from}` into a pointer to `{to_pointee}`: \
             the length of the tail is not carried by the source pointer"
        ));
    }
    let (setup, pointer) = reread(fx, value, &[BUF, OFF, LEN]);
    let len = slot_len(pointer.clone());
    let reshaped = crate::alloc_support::header_and_tail(fx.cgu, to, pointer, element_size, len);
    sequenced(setup, reshaped)
}

/// The reprojection row of [`super::cast_pointer`]: a pointer to a struct, as one to something in it or
/// to a struct whose fields are where it has some, too, and the way back from a scalar that is all of one.
pub(super) fn reproject<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from: Ty<'tcx>,
    to: Ty<'tcx>,
    value: &Expr,
) -> Option<Expr> {
    Some(apply(fx, fx.cgu.reproject(from, to)?, to, value.clone()))
}

/// A pointer to a struct as one to the first of `count` elements in a row, if it has that many. An array
/// that it starts with is not taken apart.
pub(super) fn elements<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from: Ty<'tcx>,
    array: Ty<'tcx>,
    (element, count): (Ty<'tcx>, u64),
    value: &Expr,
) -> Option<Expr> {
    if fx.cgu.reproject(from, array).is_some() {
        return None;
    }
    let found = fx.cgu.reproject(from, element).filter(|found| found.reaches(count))?;
    Some(apply(fx, found, element, value.clone()))
}

/// The pointer to a `to` that `value` is once it was taken where `found` says.
pub(super) fn apply<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    found: Reprojected,
    to: Ty<'tcx>,
    value: Expr,
) -> Expr {
    if let Some((from, to)) = found.alias {
        fx.record_seed(crate::ir::ByteSeed::Alias { from, to });
    }
    found.apply(value, || crate::alloc_support::zero_factory(fx.cgu, to))
}
