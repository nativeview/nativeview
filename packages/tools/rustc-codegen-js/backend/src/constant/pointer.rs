//! Pointer constant lowering: reading pointer bytes out of allocations and resolving provenance.

use rustc_abi::Size;
use rustc_middle::mir::interpret::{AllocId, Allocation, GlobalAlloc};
use rustc_middle::ty::{self, Ty};
use rustc_span::Span;

use crate::cgu::CguCx;
use crate::item::ZombieLog;
use crate::jsast::{self, Expr};
use crate::value::{self, is_indirect, typing_env};

use super::{
    bytes, maybe_hoist_const, raw, read_alloc, slice_expr, static_slice_expr, str_expr, zombie,
};

/// Reads the pointer of type `ty` stored at `offset` in an allocation.
///
/// The bytes at `offset` are only half the pointer: they hold the offset *within* the allocation
/// it points at, and the allocation itself comes from the provenance recorded beside them. A wide
/// pointer's length follows in the next pointer sized slot.
pub(super) fn read_pointer<'tcx>(
    cgu: &CguCx<'tcx>,
    log: &ZombieLog,
    alloc: &Allocation,
    offset: Size,
    ty: Ty<'tcx>,
    span: Span,
) -> Expr {
    let tcx = cgu.tcx;
    if ty.builtin_deref(true).is_some_and(|pointee| matches!(pointee.kind(), ty::Dynamic(..)))
        && let Some((object, principal)) = raw::trait_object(tcx, alloc, offset)
    {
        // Every vtable takes a reference, whatever the pointer is (`unsize.rs`).
        let is_mut = ty.is_mutable_ptr();
        let mutability = if is_mut { ty::Mutability::Mut } else { ty::Mutability::Not };
        let thin = Ty::new_ref(tcx, tcx.lifetimes.re_erased, object, mutability);
        let data = read_pointer(cgu, log, alloc, offset, thin, span);
        return crate::ptr::fat_dyn(data, crate::vtable::vtable_expr(cgu, object, principal));
    }
    let wide = ty.builtin_deref(true).is_some_and(raw::is_wide_pointee);
    let pointer = raw::read_pointer(tcx, alloc, offset, wide);

    let Some(alloc_id) = pointer.alloc_id() else {
        // No provenance: the bytes are an address and nothing else, which is exactly the address
        // form of the pointer model — `ptr::null()`, `without_provenance`, an integer cast to a
        // pointer. A thin one is that number. A wide one is not: `{ buf, off, len }` needs a
        // buffer, and there is none to name.
        if wide {
            let addr = pointer.offset.bytes();
            let is_raw = matches!(ty.kind(), ty::RawPtr(..));
            if pointer.readable
                && pointer.meta == Some(0)
                && ((addr > 0 && addr < 4096) || (is_raw && addr == 0))
            {
                let pointee = ty.builtin_deref(true);
                if matches!(ty.kind(), ty::Ref(_, inner, ty::Mutability::Not) if matches!(inner.kind(), ty::Str)) {
                    return jsast::string(String::new());
                }
                if matches!(pointee.map(Ty::kind), Some(ty::Slice(_) | ty::Str)) {
                    if addr > 0 && addr < 4096 {
                        return jsast::rt_call(
                            "slice",
                            vec![jsast::num(addr as f64), jsast::num(0.0)],
                        );
                    }
                    return crate::ptr::fat_slice(
                        jsast::array(Vec::new()),
                        jsast::num(0.0),
                        jsast::num(0.0),
                    );
                }
            }
            return zombie(
                cgu,
                log,
                span,
                format!(
                    "a `{ty}` in a constant is an address with no provenance, and a wide pointer \
                     to nothing cannot be named by rustc_codegen_js"
                ),
            );
        }
        return match pointer.readable {
            true => jsast::num(pointer.offset.bytes() as f64),
            false => zombie(
                cgu,
                log,
                span,
                format!("a `{ty}` in a constant is uninitialized, which rustc_codegen_js cannot read"),
            ),
        };
    };

    pointer_expr(cgu, log, alloc_id, pointer.offset, ty, pointer.meta, span)
}

/// The JavaScript value standing in for a pointer of type `ty` into allocation `alloc_id`.
///
/// `offset` is the offset within *that* allocation, and `meta` the length of the pointee when the
/// pointer is wide.
pub(super) fn pointer_expr<'tcx>(
    cgu: &CguCx<'tcx>,
    log: &ZombieLog,
    alloc_id: AllocId,
    offset: Size,
    ty: Ty<'tcx>,
    meta: Option<u64>,
    span: Span,
) -> Expr {
    let tcx = cgu.tcx;
    let pointee = || {
        ty.builtin_deref(true).ok_or_else(|| {
            zombie(cgu, log, span, format!("the pointer constant `{ty}` is not a reference"))
        })
    };

    match tcx.global_alloc(alloc_id) {
        // A function pointer is the emitted function itself. A const-evaluated closure-to-fn-ptr
        // coercion names a `ClosureOnceShim`, which expects the zero-sized closure environment as
        // its first parameter (`rvalue/cast.rs`), so wrap it to pass `undefined` for that slot.
        GlobalAlloc::Function { instance, .. } => {
            let target = jsast::id(cgu.namer.fn_name(instance).into_string());
            if matches!(instance.def, ty::InstanceKind::Shim(ty::ShimKind::ClosureOnce { .. }))
                && matches!(ty.kind(), ty::FnPtr(..))
            {
                let arity =
                    tcx.instantiate_bound_regions_with_erased(ty.fn_sig(tcx)).inputs().len();
                let params: Vec<String> = (0..arity).map(|i| format!("$a{i}")).collect();
                let mut arguments = vec![jsast::undefined()];
                arguments.extend(params.iter().map(|name| jsast::id(name.clone())));
                jsast::arrow(params, jsast::call(target, arguments))
            } else {
                target
            }
        }
        // A reference to a `static`: the module level binding it was emitted as. For an indirect
        // type the binding's own JS value *is* the reference, and mutation through it is mutation
        // of that object. A primitive has no identity to point at, so such a `static` is emitted
        // *boxed* — `let S = [value]`, by `base::codegen_static` — and the reference to it is the
        // slot naming its one element.
        GlobalAlloc::Static(def_id) => {
            let pointee = match pointee() {
                Ok(pointee) => pointee,
                Err(poison) => return poison,
            };
            if let ty::Slice(elem) = pointee.kind() {
                let (array, offset) = cgu.array_in_static(def_id, offset.bytes(), elem);
                return static_slice_expr(cgu, log, array, offset, pointee, meta, span);
            }
            if pointee.is_str() {
                let Some(length) = meta else {
                    return zombie(
                        cgu,
                        log,
                        span,
                        "a `&str` static reference with no length".to_string(),
                    );
                };
                let (array, offset) = cgu.array_in_static(def_id, offset.bytes(), tcx.types.u8);
                return jsast::rt_call(
                    "bytes_str",
                    vec![array, jsast::num(offset as f64), jsast::num(length as f64)],
                );
            }
            let is_raw = matches!(value::peel_pattern(ty).kind(), ty::RawPtr(..));
            if let Some(place) = cgu.place_in_static(def_id, offset.bytes(), pointee, is_raw) {
                return place;
            }
            if offset != Size::ZERO {
                return zombie(
                    cgu,
                    log,
                    span,
                    format!(
                        "a pointer into the middle of a `static` that is no element or field of it is \
                         not supported by rustc_codegen_js (type `{ty}`)"
                    ),
                );
            }
            let binding = cgu.static_binding(def_id);
            if is_indirect(cgu.tcx, pointee) {
                boxed_if_raw(cgu, ty, pointee, binding)
            } else {
                crate::ptr::slot(binding, jsast::num(0))
            }
        }
        // A reference to a promoted value: `&Point { x: 1, y: 2 }`, `&true`, `"text"`. The pointee
        // is rebuilt from the allocation's bytes, because the JS side has no memory to point into.
        GlobalAlloc::Memory(alloc) => {
            let pointee = match pointee() {
                Ok(pointee) => pointee,
                Err(poison) => return poison,
            };
            let immutable_ref = matches!(ty.kind(), ty::Ref(_, _, ty::Mutability::Not));
            if pointee.is_str() {
                return str_expr(cgu, log, alloc.inner(), offset, meta, span);
            }
            if matches!(pointee.kind(), ty::Slice(_)) {
                return slice_expr(
                    cgu,
                    log,
                    alloc.inner(),
                    offset,
                    pointee,
                    meta,
                    immutable_ref,
                    span,
                );
            }
            // A raw pointer to a number may go on to the ones around it, so it gets all of them.
            if matches!(value::peel_pattern(ty).kind(), ty::RawPtr(..))
                && let Some(run) = raw::numbers(tcx, alloc.inner(), offset, pointee)
            {
                let elements = (0..run.len)
                    .map(|index| {
                        read_alloc(cgu, log, alloc.inner(), run.stride * index, pointee, span)
                    })
                    .collect();
                return crate::ptr::slot(jsast::array(elements), jsast::num(run.index as f64));
            }
            // So may a pointer to a 1-byte scalar into a multi-byte promoted allocation
            // (e.g. `hashbrown`'s `EMPTY_GROUP: [Tag; 8]`), whatever sort it is: 8-byte group loads
            // stay in bounds.
            if matches!(value::peel_pattern(value::peel_transparent(tcx, pointee)).kind(), ty::Uint(ty::UintTy::U8))
                && alloc.inner().len() > 1
            {
                let raw = alloc.inner();
                let buf = match bytes::array(cgu, raw, Size::ZERO, pointee, raw.len()) {
                    Some(buf) => buf,
                    None => {
                        let bytes = raw.inspect_with_uninit_and_ptr_outside_interpreter(0..raw.len());
                        jsast::array(bytes.iter().map(|&b| jsast::num(f64::from(b))).collect())
                    }
                };
                return crate::ptr::slot(buf, jsast::num(offset.bytes() as f64));
            }
            let value = read_alloc(cgu, log, alloc.inner(), offset, pointee, span);
            if is_indirect(cgu.tcx, pointee) {
                let value = if immutable_ref && pointee.is_freeze(tcx, typing_env()) {
                    maybe_hoist_const(cgu, value, "promoted const")
                } else {
                    value
                };
                boxed_if_raw(cgu, ty, pointee, value)
            } else {
                // A reference to a primitive is a slot, and a promoted value has no place of its
                // own to be a slot into — so it gets one, a fresh single element array. A write
                // through it goes nowhere, which is exactly what a promoted constant's lifetime
                // allows: nothing else can observe the array.
                crate::ptr::slot(jsast::array(vec![value]), jsast::num(0))
            }
        }
        GlobalAlloc::TypeId { ty: tid_ty } => {
            let hash = tcx.type_id_hash(tid_ty).as_u128();
            jsast::num((hash & 0xffff_ffff) as f64)
        }
        // A vtable is only ever the second half of a pointer.
        GlobalAlloc::VTable(..) => zombie(
            cgu,
            log,
            span,
            format!("pointer constants are not supported by rustc_codegen_js (type `{ty}`)"),
        ),
    }
}

/// A pointer constant to an aggregate, as the pointer type it has.
///
/// A *reference* to an aggregate is the aggregate's own object; a *raw* pointer to one is a slot,
/// so that it can be offset and compared like any other raw pointer. `__rt.box` is what turns the
/// object into the one slot that stands for it — see `ptr::ref_to_raw`, whose rule this is.
fn boxed_if_raw<'tcx>(
    cgu: &CguCx<'tcx>,
    ty: Ty<'tcx>,
    pointee: Ty<'tcx>,
    value: Expr,
) -> Expr {
    let raw = matches!(value::peel_pattern(ty).kind(), ty::RawPtr(..));
    if raw && crate::ptr::is_slot_pointee(cgu.tcx, pointee) {
        return jsast::rt_call("box", vec![value]);
    }
    value
}
