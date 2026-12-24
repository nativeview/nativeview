//! Reading and writing through a pointer.

use super::*;

/// The value behind `pointer`, which is a **raw** pointer to `pointee`.
///
/// This is the read half of `*p` for the intrinsics that take a pointer argument (`read_via_copy`,
/// `volatile_load`, the atomics, `typed_swap_nonoverlapping`), every one of which is declared over
/// `*const T`/`*mut T`. The place walk in `place.rs` reaches the same expression through a `Deref`
/// projection, where the pointer may also be a reference and the two forms part ways for an
/// aggregate pointee — see the module documentation.
///
/// A slot reads [`slot_element`], a fat pointer is its own record (the projections that follow read
/// `buf`/`off`/`len`), and a `&str` is the string. A scaled slot or an address does not name a
/// place at all, and reading one is a `TypeError` where the mistake is rather than a wrong answer.
pub(crate) fn deref_read<'tcx>(fx: &FnCx<'_, 'tcx>, pointee: Ty<'tcx>, pointer: Expr) -> Expr {
    if is_zst(fx.tcx, pointee) {
        return jsast::undefined();
    }
    // An array pointee is the one case where the slot alone does not say where the elements are:
    // a plain slot holds the whole array as its one element, while the window slot an
    // `as *const [E; N]` cast produced spans `N` elements of somebody else's buffer. `Box<[E; N]>`
    // is the second shape. `__rt.read_array` asks, exactly as the place walk in `place.rs` does.
    if let ty::Array(_, count) = peel_pattern(peel_transparent(fx.tcx, pointee)).kind()
        && is_slot_pointee(fx.tcx, pointee) {
            let width = count.try_to_target_usize(fx.tcx).unwrap_or(0);
            return jsast::rt_call("read_array", vec![pointer, jsast::num(width as f64)]);
        }
    if is_slot_pointee(fx.tcx, pointee) { slot_element(pointer) } else { pointer }
}

/// The statements that store `value` through `pointer`, a **raw** pointer to `pointee`.
///
/// The write half of [`deref_read`], and its exact counterpart. Four cases, in this order:
///
/// 1. a zero sized pointee stores nothing, but `value` may still be a call worth making;
/// 2. `&mut str` has no mutable JavaScript form, so a write through one is a zombie;
/// 3. an aggregate pointee is overwritten in place by `__rt.overwrite` *at the slot it names*, so
///    that every alias of the aggregate sees the new contents; assigning the slot would rebind
///    only the one container the pointer came from;
/// 4. anything else is an assignment to [`slot_element`].
pub(crate) fn deref_write<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointee: Ty<'tcx>,
    pointer: Expr,
    value: Expr,
) -> Vec<Stmt> {
    if is_zst(fx.tcx, pointee) {
        // Nothing to store, but the value may still be a call worth making.
        return vec![jsast::expr_stmt(value)];
    }
    if !is_slot_pointee(fx.tcx, pointee) {
        // `str`, and the unsized pointees, whose pointer is the value itself.
        return write_indirect(fx, pointee, pointer, value);
    }
    // The write half of the array question above.
    if matches!(peel_pattern(peel_transparent(fx.tcx, pointee)).kind(), ty::Array(..)) {
        return vec![jsast::expr_stmt(jsast::rt_call("write_array", vec![pointer, value]))];
    }
    let element = slot_element(pointer);
    if is_indirect(fx.tcx, pointee) {
        return write_indirect(fx, pointee, element, value);
    }
    vec![jsast::assign_stmt(element, value)]
}

/// Whether a slot of `pointee` holds one JavaScript object that [`deref_write`] stores with
/// `__rt._put`, as opposed to a scalar, an array, or a pointee whose pointer is the value itself.
pub(crate) fn stores_object<'tcx>(tcx: TyCtxt<'tcx>, pointee: Ty<'tcx>) -> bool {
    !is_zst(tcx, pointee)
        && is_slot_pointee(tcx, pointee)
        && is_indirect(tcx, pointee)
        && !matches!(peel_pattern(peel_transparent(tcx, pointee)).kind(), ty::Array(..))
}

/// The statements that store `value` into `target`, where `target` is the pointee's own JS value.
///
/// This is what a write through a *reference* to an aggregate is, and the half of [`deref_write`]
/// that a raw pointer reaches after its slot has been resolved. `place.rs` comes here for a
/// `JsPlace::Deref`.
pub(crate) fn write_indirect<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointee: Ty<'tcx>,
    target: Expr,
    value: Expr,
) -> Vec<Stmt> {
    if is_zst(fx.tcx, pointee) {
        return vec![jsast::expr_stmt(value)];
    }
    // A `&str` is a JavaScript string, which has no mutable form to write through.
    if matches!(peel_pattern(pointee).kind(), ty::Str) {
        return vec![jsast::expr_stmt(
            fx.zombie("mutating a `&mut str` is not supported by rustc_codegen_js".to_string()),
        )];
    }
    // Overwrite the aggregate in place so every alias sees the new contents. Not
    // `Object.assign`: writing a smaller enum variant over a larger one has to drop the keys
    // the old variant had, or the payload of the old one survives beside the new discriminant.
    //
    // Where the target is an assignable *place* rather than a bare value, `__rt._put` is the one
    // that answers, because such a place may hold no object at all yet. A heap block comes back
    // from `alloc` uninitialized and `Box::new` writes the whole pointee straight into it; there
    // is nothing there to overwrite, and the value has to be stored. `_put` overwrites in place
    // wherever there *is* an object, so the aliasing rule is unchanged.
    let call = match target {
        Expr::Index(base, key) => jsast::rt_call("_put", vec![*base, *key, value]),
        Expr::Member(base, name) => {
            jsast::rt_call("_put", vec![*base, jsast::string(name), value])
        }
        target => jsast::rt_call("overwrite", vec![target, value]),
    };
    vec![jsast::expr_stmt(call)]
}

// ---------------------------------------------------------------------------------------------
// Arithmetic, comparison and addresses
// ---------------------------------------------------------------------------------------------
