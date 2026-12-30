//! The rows of `ptr::cast_pointer` for a struct as something else: a header with a tail, a field, another
//! struct, or the one value that it consists of.

use super::super::*;
use super::fat::tail_element_size;
use super::{CAST_DEPTH, sequenced};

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

/// The reprojection row of [`super::cast_pointer`]: a pointer to a struct, as one to something at its
/// start or to a struct whose fields are where it has some, too.
pub(super) fn reproject<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from: Ty<'tcx>,
    to: Ty<'tcx>,
    value: &Expr,
) -> Option<Expr> {
    Some(apply(fx, fx.cgu.reproject(from, to)?, value.clone()))
}

/// The pointer that `value` is once it was taken where `found` says.
pub(super) fn apply(fx: &FnCx<'_, '_>, found: Reprojected, value: Expr) -> Expr {
    if let Some((from, to)) = found.alias {
        fx.record_seed(crate::ir::ByteSeed::Alias { from, to });
    }
    if let Some(view) = found.view {
        return jsast::rt_call("restruct", vec![value, view]);
    }
    if let Some(size) = found.bytes {
        return first_bytes(value, size, found.path);
    }
    if found.path.is_empty() {
        return value;
    }
    let (setup, value) = reread(fx, value, &[BUF, OFF]);
    let into = |pointer, key| slot(slot_element(pointer), key);
    sequenced(setup, found.path.into_iter().fold(value, into))
}

/// A pointer to a struct that is nothing but one value, as a pointer to a value of another type:
/// `*mut Align1<u8>` to `*mut bool`, which is what `AtomicBool::as_ptr` does. Not to a byte, which
/// is as often a step towards freeing the struct or towards getting it back.
pub(super) fn recast_sole_value<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from: Ty<'tcx>,
    to: Ty<'tcx>,
    value: &Expr,
) -> Option<Expr> {
    if to == fx.tcx.types.u8 || fx.cgu.elem_kind(to).is_none() {
        return None;
    }
    let (inner, chain) = sole_value(fx, from)?;
    let sizes = (size_of(fx.tcx, inner)?, size_of(fx.tcx, to)?);
    let pointer = apply_reproject_chain(value.clone(), chain);
    super::scalar_cast(fx, pointer, (inner, sizes.0), (to, sizes.1))
}

/// A pointer to a value, as a pointer to a struct that is nothing but such a value: `*mut u32` to
/// `*mut AtomicU32`. The struct has to be made up around the place (`__rt.wrap`).
pub(super) fn wrap_sole_value<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    (from, from_size): (Ty<'tcx>, u64),
    to: Ty<'tcx>,
    value: &Expr,
) -> Option<Expr> {
    fx.cgu.elem_kind(from)?;
    let (inner, chain) = sole_value(fx, to)?;
    let inner_size = size_of(fx.tcx, inner).filter(|size| *size == from_size)?;
    let pointer = super::scalar_cast(fx, value.clone(), (from, from_size), (inner, inner_size))?;
    let path = chain.into_iter().filter_map(|key| match key {
        crate::value::FieldKey::Name(name) => Some(jsast::string(name)),
        crate::value::FieldKey::Index(index) => Some(jsast::num(index as f64)),
        crate::value::FieldKey::Transparent => None,
    });
    let mut args = vec![pointer, jsast::array(path.collect())];
    if from_size == 1 {
        args.push(crate::alloc_support::zero_factory(fx.cgu, to));
    }
    Some(jsast::rt_call("wrap", args))
}

/// The value a struct consists of, which has an element kind, and the fields that lead there.
fn sole_value<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    ty: Ty<'tcx>,
) -> Option<(Ty<'tcx>, Vec<crate::value::FieldKey>)> {
    let size = size_of(fx.tcx, ty)?;
    let mut chain = Vec::new();
    let mut current = ty;
    for _ in 0..CAST_DEPTH {
        let (field_ty, key) = crate::intrinsics::sole_field(fx, current)?;
        chain.push(key);
        current = peel_pattern(peel_transparent(fx.tcx, field_ty));
        if fx.cgu.elem_kind(current).is_some() {
            return (size_of(fx.tcx, current) == Some(size)).then_some((current, chain));
        }
    }
    None
}

fn apply_reproject_chain(mut pointer: Expr, chain: Vec<crate::value::FieldKey>) -> Expr {
    for key in chain {
        pointer = match key {
            crate::value::FieldKey::Name(name) => slot(slot_element(pointer), jsast::string(name)),
            crate::value::FieldKey::Index(index) => {
                slot(slot_element(pointer), jsast::num(index as f64))
            }
            crate::value::FieldKey::Transparent => pointer,
        };
    }
    pointer
}
