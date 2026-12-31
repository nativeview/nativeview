//! Place resolution, read/write, address-of, and discriminant set for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::types::ScalarKind;
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, Expr, Stmt};

use super::LowerCx;
use super::mem::{addr_offset, is_linear_aggregate};
use super::operand::{
    elem_type, field_js_access, field_name_opt, field_offset, is_raw_ptr, is_transparent,
    peel_scalar_kind, ptr_pointee,
};

mod access;
mod dual;

pub(in crate::lower) use access::{
    addr_of_place, is_rc_inner_ir, read_place, read_through, write_place, write_through,
};
use access::{constant_index_linear_seq, index_js_seq, index_linear_seq};
pub(in crate::lower) use dual::{
    dual_enum_read, dual_slot_read, lower_set_discriminant, typed_ptr,
};
use dual::{dual_ptr_read, dual_scalar_read, dual_slot_pin_read};

/// A resolved place in either linear memory or the JS Object model.
pub(in crate::lower) enum ResolvedPlace {
    /// Byte address in linear `ArrayBuffer` memory.
    Linear { addr: Expr, ty: TypeId },
    /// Scalar pointer that may hold either a linear address (`number`) or a JS `{ buf, off }` slot.
    DualScalarPtr { ptr: Expr, scalar: ScalarKind, ty: TypeId },
    /// Thin pointer-to-pointer (`&&T`, `&mut *const T`) that may be a linear address or JS slot.
    DualPtr { ptr: Expr, ty: TypeId },
    /// Pointer to a non-`ByteSet` fieldless or all-ZST-field tagged enum that may be a linear
    /// address (`number`) or a JS `{ buf, off }` slot.
    DualEnumPtr { ptr: Expr, ty: TypeId },
    /// Raw pointer to a non-ByteSet aggregate (`*mut T`) that may be a linear address or JS slot.
    DualSlotPtr { ptr: Expr, ty: TypeId },
    /// Assignable JS expression (`x`, `x[0]`, `obj.field`, `p.buf[p.off]`).
    JsVar { expr: Expr, ty: TypeId },
}

/// A dereference and a field projected from a wide pointer can both name
/// either a linear address or an object slot. Only a reference (never a
/// projected slot) can also be the bare object itself.
fn resolve_pointer(
    cx: &LowerCx<'_>,
    pre: &mut Vec<Stmt>,
    ptr: Expr,
    ty: TypeId,
    is_reference: bool,
) -> (ResolvedPlace, bool) {
    let info = cx.types.get(ty);
    if cx.byte_set.contains(ty) {
        return (ResolvedPlace::Linear { addr: ptr, ty }, false);
    }
    if info.is_some_and(|i| !i.is_sized) {
        let place = match info.map(|i| &i.kind) {
            Some(TypeKind::Str | TypeKind::Slice(_) | TypeKind::DynTrait) => {
                ResolvedPlace::JsVar { expr: ptr, ty }
            }
            _ => ResolvedPlace::Linear { addr: ptr, ty },
        };
        return (place, false);
    }
    let scalar = peel_scalar_kind(cx.types, ty);
    let pointer = ptr_pointee(cx.types, ty).is_some_and(|inner| {
        cx.type_size(ty) == 4
            || (cx.type_size(ty) == 8 && cx.types.get(inner).is_some_and(|i| !i.is_sized))
    });
    if is_reference && scalar.is_none() && !pointer && info.is_some_and(|i| i.is_indirect_js) {
        return (ResolvedPlace::JsVar { expr: ptr, ty }, true);
    }
    let (bind, ptr) = cx.temp(ptr);
    pre.push(bind);
    let place = if let Some(scalar) = scalar {
        ResolvedPlace::DualScalarPtr { ptr, scalar, ty }
    } else if pointer {
        ResolvedPlace::DualPtr { ptr, ty }
    } else if super::mem::is_zst_only_tag_enum(cx.types, ty) {
        ResolvedPlace::DualEnumPtr { ptr, ty }
    } else {
        ResolvedPlace::DualSlotPtr { ptr, ty }
    };
    (place, false)
}

/// Whether a `ty` is a pointer to write through. Behind one, nothing may have been written yet.
fn is_raw_mut(cx: &LowerCx<'_>, ty: TypeId) -> bool {
    let ty = super::cast::peel_transparent(cx.types, ty);
    matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Ptr { is_raw: true, is_mut: true, .. }))
}

/// Whether `ty` is a non-enum aggregate that `__rt.made` can lazily create.
fn made_count(cx: &LowerCx<'_>, ty: TypeId) -> Option<Option<f64>> {
    match &cx.types.get(super::cast::peel_transparent(cx.types, ty))?.kind {
        TypeKind::Struct { .. } | TypeKind::Union { .. } => Some(None),
        TypeKind::Tuple { fields } => Some(Some(fields.len() as f64)),
        TypeKind::Array { len, .. } => Some(Some(*len as f64)),
        _ => None,
    }
}

/// The aggregate of type `ty` that `pointer` leads to, made if it is not there yet (`__rt.made`).
fn made(cx: &LowerCx<'_>, pointer: Expr, ty: TypeId, pin: Option<bool>) -> Option<Expr> {
    let count = made_count(cx, ty)?;
    let mut args = vec![pointer];
    let want_fs = pin.is_some() && !cx.is_zst(ty) && !is_rc_inner_ir(cx, ty);
    if want_fs {
        args.push(count.map_or_else(jsast::undefined, jsast::num));
        args.push(jsast::num(f64::from(cx.type_size(ty))));
    } else {
        args.extend(count.map(jsast::num));
    }
    Some(jsast::rt_call("made", args))
}

/// The value of an assignable `place`, a `ty` of which a part is about to be named.
fn container(
    cx: &LowerCx<'_>,
    place: Expr,
    ty: TypeId,
    may_be_unwritten: bool,
    pin: Option<bool>,
) -> Expr {
    let pointer = crate::ptr::to_place(&place).filter(|_| may_be_unwritten);
    pointer.and_then(|pointer| made(cx, pointer, ty, pin)).unwrap_or(place)
}

pub(in crate::lower) fn resolve_place(
    cx: &LowerCx<'_>,
    place: &IrPlace,
) -> (Vec<Stmt>, ResolvedPlace, bool) {
    let (pre, resolved, is_direct, _) = walk(cx, place, false, None);
    (pre, resolved, is_direct)
}

/// [`resolve_place`] for somebody who is about to write there, or is given a pointer to do so: what is
/// around the place has to be there.
fn resolve_target(
    cx: &LowerCx<'_>,
    place: &IrPlace,
) -> (Vec<Stmt>, ResolvedPlace, bool, Option<(u32, TypeId)>) {
    walk(cx, place, true, None)
}

/// [`resolve_target`] with interior-aggregate pinning for `&` (`Some(false)`) and `&raw` (`Some(true)`).
fn resolve_addr_target(
    cx: &LowerCx<'_>,
    place: &IrPlace,
    is_raw: bool,
) -> (Vec<Stmt>, ResolvedPlace, bool, Option<(u32, TypeId)>) {
    walk(cx, place, true, Some(is_raw))
}

fn is_pinnable_ir(cx: &LowerCx<'_>, ty: TypeId, has_more: bool) -> bool {
    if !has_more && !cx.types.get(ty).is_some_and(|i| i.is_indirect_js) {
        return false;
    }
    let ty = super::cast::peel_transparent(cx.types, ty);
    cx.types.get(ty).is_some_and(|i| {
        i.is_indirect_js
            && i.is_sized
            && matches!(
                i.kind,
                TypeKind::Struct { .. }
                    | TypeKind::Union { .. }
                    | TypeKind::Enum {
                        js_repr: crate::ir::types::EnumJsRepr::Tag { fieldless: false },
                        ..
                    }
                    | TypeKind::Tuple { .. }
                    | TypeKind::Array { .. }
            )
    })
}

fn pin_field(
    cx: &LowerCx<'_>,
    access: Expr,
    (parent_ty, field_ty, off): (TypeId, TypeId, u32),
    pin: Option<bool>,
    include_fl: bool,
    has_more: bool,
    may_be_unwritten: bool,
) -> Expr {
    let should_pin =
        pin.is_some_and(|is_raw| has_more || !is_raw) && is_pinnable_ir(cx, field_ty, has_more);
    if !should_pin {
        return access;
    }
    let (base, key) = match access {
        Expr::Member(b, name) => (*b, jsast::string(name)),
        Expr::Index(b, k) => (*b, *k),
        other => return other,
    };
    let made = (may_be_unwritten && has_more).then(|| made_count(cx, field_ty)).flatten();
    let mut args = vec![base, key];
    if let Some(count) = made {
        args.push(count.map_or_else(jsast::undefined, jsast::num));
    }
    args.push(jsast::num(f64::from(off)));
    args.push(jsast::num(f64::from(cx.type_size(parent_ty))));
    if include_fl
        && !is_rc_inner_ir(cx, parent_ty)
        && let (_, Some(fl)) = cx.address_layout(parent_ty)
    {
        args.push(fl);
    }
    let peeled_field = super::cast::peel_transparent(cx.types, field_ty);
    if let Some(TypeKind::Array { elem, len }) = cx.types.get(peeled_field).map(|i| &i.kind)
        && *len > 0
    {
        let es = cx.type_size(*elem);
        if es > 0 {
            args.push(jsast::num(f64::from(es)));
        }
    }
    jsast::rt_call(if made.is_some() { "_pin_made" } else { "_pin" }, args)
}

fn pin_indexed(
    cx: &LowerCx<'_>,
    indexed: Expr,
    elem_ty: TypeId,
    pin: Option<bool>,
    has_more: bool,
    may_be_unwritten: bool,
) -> Expr {
    let should_pin = pin.is_some_and(|is_raw| has_more || !is_raw)
        && !cx.is_zst(elem_ty)
        && is_pinnable_ir(cx, elem_ty, has_more);
    if should_pin && let Expr::Index(buf, key) = indexed {
        let made = (may_be_unwritten && has_more).then(|| made_count(cx, elem_ty)).flatten();
        let mut args = vec![*buf, *key];
        if let Some(count) = made {
            args.push(count.map_or_else(jsast::undefined, jsast::num));
        }
        args.push(jsast::undefined());
        args.push(jsast::num(f64::from(cx.type_size(elem_ty))));
        if !is_rc_inner_ir(cx, elem_ty)
            && let (_, Some(fl)) = cx.address_layout(elem_ty)
        {
            args.push(fl);
        }
        return jsast::rt_call(if made.is_some() { "_pin_made" } else { "_pin" }, args);
    }
    indexed
}

/// Whether `rest` contains any real JS projection beyond transparent wrappers, downcasts, or casts.
fn has_real_more(cx: &LowerCx<'_>, mut ty: TypeId, rest: &[IrPlaceElem]) -> bool {
    for elem in rest {
        match elem {
            IrPlaceElem::Field { ty: field_ty, .. } => {
                if !is_transparent(cx.types, ty) {
                    return true;
                }
                ty = *field_ty;
            }
            IrPlaceElem::Downcast { .. } => {}
            IrPlaceElem::OpaqueCast { ty: t } => ty = *t,
            IrPlaceElem::Deref
            | IrPlaceElem::Index { .. }
            | IrPlaceElem::ConstantIndex { .. }
            | IrPlaceElem::Subslice { .. } => return true,
        }
    }
    false
}

fn walk(
    cx: &LowerCx<'_>,
    place: &IrPlace,
    is_written: bool,
    pin: Option<bool>,
) -> (Vec<Stmt>, ResolvedPlace, bool, Option<(u32, TypeId)>) {
    let mut pre = Vec::new();
    let local_ty = cx.local_info(place.local).ty;
    let mut current = if cx.is_linear_local(place.local) {
        ResolvedPlace::Linear { addr: jsast::id(cx.local_name(place.local)), ty: local_ty }
    } else if cx.is_js_boxed(place.local) {
        ResolvedPlace::JsVar {
            expr: jsast::index(jsast::id(cx.local_name(place.local)), jsast::num(0)),
            ty: local_ty,
        }
    } else {
        ResolvedPlace::JsVar { expr: jsast::id(cx.local_name(place.local)), ty: local_ty }
    };

    let mut variant: Option<u32> = None;
    let mut is_direct_ref = cx.keeps_object(place.local);
    let mut may_be_unwritten = false;
    let mut last_field: Option<(u32, TypeId)> = None;

    for (step, elem) in place.projections.iter().enumerate() {
        let rest = &place.projections[step + 1..];
        match elem {
            IrPlaceElem::Deref => {
                let (ptr_expr, ptr_ty) = match current {
                    ResolvedPlace::Linear { addr, ty } => (cx.load_linear(ty, addr), ty),
                    ResolvedPlace::DualScalarPtr { ptr, scalar, ty } => {
                        (dual_scalar_read(ptr, scalar), ty)
                    }
                    ResolvedPlace::DualPtr { ptr, ty } => (dual_ptr_read(cx, ptr, ty), ty),
                    ResolvedPlace::DualEnumPtr { ptr, ty } => (dual_enum_read(cx, ptr, ty), ty),
                    ResolvedPlace::DualSlotPtr { ptr, ty } => (dual_slot_read(cx, ptr, ty), ty),
                    ResolvedPlace::JsVar { expr, ty } => (expr, ty),
                };
                let pointee = ptr_pointee(cx.types, ptr_ty).unwrap_or(ptr_ty);
                may_be_unwritten = is_written && is_raw_mut(cx, ptr_ty);
                (current, is_direct_ref) = resolve_pointer(
                    cx, &mut pre, ptr_expr, pointee, !is_raw_ptr(cx.types, ptr_ty),
                );
                variant = None;
                last_field = None;
            }
            IrPlaceElem::Downcast { variant: v } => {
                variant = Some(*v);
            }
            IrPlaceElem::OpaqueCast { ty } => match &mut current {
                ResolvedPlace::Linear { ty: t, .. }
                | ResolvedPlace::DualScalarPtr { ty: t, .. }
                | ResolvedPlace::DualPtr { ty: t, .. }
                | ResolvedPlace::DualEnumPtr { ty: t, .. }
                | ResolvedPlace::DualSlotPtr { ty: t, .. }
                | ResolvedPlace::JsVar { ty: t, .. } => {
                    *t = *ty;
                }
            },
            IrPlaceElem::Field { index, ty: field_ty } => {
                is_direct_ref = false;
                if cx.is_zst(*field_ty) && !matches!(current, ResolvedPlace::Linear { .. }) {
                    current = ResolvedPlace::JsVar { expr: jsast::undefined(), ty: *field_ty };
                    variant = None;
                    last_field = None;
                    continue;
                }
                let idx = *index as usize;
                let mut next_field: Option<(u32, TypeId)> = None;
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => {
                        let off = field_offset(cx.types, ty, variant, idx);
                        if cx.types.get(ty).is_none_or(|i| i.is_sized) {
                            ResolvedPlace::Linear { addr: addr_offset(addr, off), ty: *field_ty }
                        } else if is_transparent(cx.types, ty) {
                            if cx.is_zst(*field_ty) {
                                ResolvedPlace::JsVar { expr: jsast::undefined(), ty: *field_ty }
                            } else {
                                // The wrapper already carries the inner fat pointer. In
                                // particular a slice has .len, and a string has neither key.
                                resolve_pointer(cx, &mut pre, addr, *field_ty, false).0
                            }
                        } else {
                            let name = field_name_opt(cx.types, ty, variant, idx)
                                .map_or_else(jsast::undefined, jsast::string);
                            let field = if cx.types.get(*field_ty).is_some_and(|i| !i.is_sized) {
                                let (bind, tmp) = cx.temp(addr);
                                pre.push(bind);
                                let meta = jsast::member(tmp.clone(), "meta");
                                let base = jsast::member(tmp, "ptr");
                                let shape = super::cast::peel_transparent(cx.types, *field_ty);
                                match cx.types.get(shape).map(|i| &i.kind) {
                                    Some(TypeKind::Slice(elem)) => {
                                        let mut args = vec![base, name, meta, jsast::num(off)];
                                        args.extend(cx.elem_kind(*elem));
                                        jsast::rt_call("tail_slice", args)
                                    }
                                    Some(TypeKind::Str) => jsast::rt_call(
                                        "tail_slice",
                                        vec![base, name, meta, jsast::num(off)],
                                    ),
                                    _ => {
                                        let ptr = jsast::rt_call(
                                            "fat_field_ptr",
                                            vec![base, jsast::num(off), name, meta.clone()],
                                        );
                                        crate::ptr::fat_dyn(ptr, meta)
                                    }
                                }
                            } else {
                                jsast::rt_call(
                                    "fat_field_ptr",
                                    vec![jsast::member(addr, "ptr"), jsast::num(off), name],
                                )
                            };
                            resolve_pointer(cx, &mut pre, field, *field_ty, false).0
                        }
                    }
                    ResolvedPlace::DualScalarPtr { ptr, scalar, .. } => {
                        ResolvedPlace::DualScalarPtr { ptr, scalar, ty: *field_ty }
                    }
                    ResolvedPlace::DualPtr { ptr, .. } => {
                        ResolvedPlace::DualPtr { ptr, ty: *field_ty }
                    }
                    ResolvedPlace::DualEnumPtr { ptr, ty } => {
                        if is_transparent(cx.types, ty) {
                            ResolvedPlace::DualEnumPtr { ptr, ty: *field_ty }
                        } else {
                            let off = field_offset(cx.types, ty, variant, idx);
                            let fname = field_name_opt(cx.types, ty, variant, idx)
                                .unwrap_or_else(|| crate::naming::Namer::field_ident(&idx.to_string()));
                            let is_num = jsast::method_call(
                                jsast::id("Number"),
                                "isInteger",
                                vec![ptr.clone()],
                            );
                            let js_slot = crate::ptr::field_slot(
                                jsast::index(
                                    jsast::member(ptr.clone(), "buf"),
                                    jsast::member(ptr.clone(), "off"),
                                ),
                                fname,
                                u64::from(off),
                            );
                            let (bind, fptr) =
                                cx.temp(jsast::cond(is_num, addr_offset(ptr, off), js_slot));
                            pre.push(bind);
                            if let Some(scalar) = peel_scalar_kind(cx.types, *field_ty) {
                                ResolvedPlace::DualScalarPtr { ptr: fptr, scalar, ty: *field_ty }
                            } else {
                                ResolvedPlace::DualEnumPtr { ptr: fptr, ty: *field_ty }
                            }
                        }
                    }
                    ResolvedPlace::DualSlotPtr { ptr, ty } => {
                        if is_transparent(cx.types, ty) {
                            next_field = last_field;
                            ResolvedPlace::DualSlotPtr { ptr, ty: *field_ty }
                        } else {
                            let base = may_be_unwritten
                                .then(|| made(cx, ptr.clone(), ty, pin))
                                .flatten()
                                .unwrap_or_else(|| match pin {
                                    Some(_) => dual_slot_pin_read(cx, ptr, ty),
                                    None => dual_slot_read(cx, ptr, ty),
                                });
                            let off = field_offset(cx.types, ty, variant, idx);
                            let access = field_js_access(cx.types, ty, variant, idx, base);
                            if matches!(access, Expr::Member(..) | Expr::Index(..)) {
                                next_field = Some((off, ty));
                            }
                            let next = pin_field(
                                cx,
                                access,
                                (ty, *field_ty, off),
                                pin,
                                variant.is_none(),
                                has_real_more(cx, *field_ty, rest),
                                may_be_unwritten,
                            );
                            if is_linear_aggregate(cx.types, cx.byte_set, *field_ty) {
                                ResolvedPlace::Linear { addr: next, ty: *field_ty }
                            } else {
                                ResolvedPlace::JsVar { expr: next, ty: *field_ty }
                            }
                        }
                    }
                    ResolvedPlace::JsVar { expr, ty } => {
                        let next = if is_transparent(cx.types, ty) {
                            next_field = last_field;
                            expr
                        } else {
                            let expr = container(cx, expr, ty, may_be_unwritten, pin);
                            let off = field_offset(cx.types, ty, variant, idx);
                            let access = field_js_access(cx.types, ty, variant, idx, expr);
                            if matches!(access, Expr::Member(..) | Expr::Index(..)) {
                                next_field = Some((off, ty));
                            }
                            pin_field(
                                cx,
                                access,
                                (ty, *field_ty, off),
                                pin,
                                variant.is_none(),
                                has_real_more(cx, *field_ty, rest),
                                may_be_unwritten,
                            )
                        };
                        if is_linear_aggregate(cx.types, cx.byte_set, *field_ty) {
                            ResolvedPlace::Linear { addr: next, ty: *field_ty }
                        } else {
                            ResolvedPlace::JsVar { expr: next, ty: *field_ty }
                        }
                    }
                };
                variant = None;
                last_field = next_field;
            }
            IrPlaceElem::Index { local } => {
                is_direct_ref = false;
                let (idx_pre, idx_expr) =
                    read_place(cx, &IrPlace { local: *local, projections: Vec::new() });
                pre.extend(idx_pre);
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => {
                        index_linear_seq(cx, &mut pre, addr, ty, idx_expr, None)
                    }
                    ResolvedPlace::DualScalarPtr { ptr, scalar, ty } => {
                        ResolvedPlace::DualScalarPtr { ptr, scalar, ty }
                    }
                    ResolvedPlace::DualPtr { ptr, ty } => ResolvedPlace::DualPtr { ptr, ty },
                    ResolvedPlace::DualEnumPtr { ptr, ty } => {
                        ResolvedPlace::DualEnumPtr { ptr, ty }
                    }
                    ResolvedPlace::DualSlotPtr { ptr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        if cx.is_zst(elem_ty) {
                            ResolvedPlace::JsVar { expr: jsast::undefined(), ty: elem_ty }
                        } else {
                            let indexed =
                                index_js_seq(cx, &mut pre, dual_slot_read(cx, ptr, ty), ty, idx_expr, false);
                            let expr = pin_indexed(cx, indexed, elem_ty, pin, has_real_more(cx, elem_ty, rest), may_be_unwritten);
                            ResolvedPlace::JsVar { expr, ty: elem_ty }
                        }
                    }
                    ResolvedPlace::JsVar { expr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        if cx.is_zst(elem_ty) {
                            ResolvedPlace::JsVar { expr: jsast::undefined(), ty: elem_ty }
                        } else {
                            let expr = container(cx, expr, ty, may_be_unwritten, pin);
                            let indexed = index_js_seq(cx, &mut pre, expr, ty, idx_expr, false);
                            let expr = pin_indexed(cx, indexed, elem_ty, pin, has_real_more(cx, elem_ty, rest), may_be_unwritten);
                            ResolvedPlace::JsVar { expr, ty: elem_ty }
                        }
                    }
                };
                variant = None;
                last_field = None;
            }
            IrPlaceElem::ConstantIndex { offset, from_end } => {
                is_direct_ref = false;
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => constant_index_linear_seq(
                        cx,
                        &mut pre,
                        addr,
                        ty,
                        *offset,
                        *from_end,
                    ),
                    ResolvedPlace::DualScalarPtr { ptr, scalar, ty } => {
                        ResolvedPlace::DualScalarPtr { ptr, scalar, ty }
                    }
                    ResolvedPlace::DualPtr { ptr, ty } => ResolvedPlace::DualPtr { ptr, ty },
                    ResolvedPlace::DualEnumPtr { ptr, ty } => {
                        ResolvedPlace::DualEnumPtr { ptr, ty }
                    }
                    ResolvedPlace::DualSlotPtr { ptr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        if cx.is_zst(elem_ty) {
                            ResolvedPlace::JsVar { expr: jsast::undefined(), ty: elem_ty }
                        } else {
                            let indexed = index_js_seq(
                                cx,
                                &mut pre,
                                dual_slot_read(cx, ptr, ty),
                                ty,
                                jsast::num(*offset as f64),
                                *from_end,
                            );
                            let expr = pin_indexed(cx, indexed, elem_ty, pin, has_real_more(cx, elem_ty, rest), may_be_unwritten);
                            ResolvedPlace::JsVar { expr, ty: elem_ty }
                        }
                    }
                    ResolvedPlace::JsVar { expr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        if cx.is_zst(elem_ty) {
                            ResolvedPlace::JsVar { expr: jsast::undefined(), ty: elem_ty }
                        } else {
                            let expr = container(cx, expr, ty, may_be_unwritten, pin);
                            let indexed = index_js_seq(
                                cx,
                                &mut pre,
                                expr,
                                ty,
                                jsast::num(*offset as f64),
                                *from_end,
                            );
                            let expr = pin_indexed(cx, indexed, elem_ty, pin, has_real_more(cx, elem_ty, rest), may_be_unwritten);
                            ResolvedPlace::JsVar { expr, ty: elem_ty }
                        }
                    }
                };
                variant = None;
                last_field = None;
            }
            IrPlaceElem::Subslice { from, to, from_end, ty: rest } => {
                is_direct_ref = false;
                let (base, ty, is_linear) = match current {
                    ResolvedPlace::Linear { addr, ty } => (addr, ty, true),
                    ResolvedPlace::JsVar { expr, ty } => (expr, ty, false),
                    ResolvedPlace::DualSlotPtr { ptr, ty } => {
                        (dual_slot_read(cx, ptr, ty), ty, false)
                    }
                    // Nothing else is a sequence.
                    ResolvedPlace::DualScalarPtr { ptr, ty, .. }
                    | ResolvedPlace::DualPtr { ptr, ty }
                    | ResolvedPlace::DualEnumPtr { ptr, ty } => (ptr, ty, false),
                };
                let stride = cx.type_size(elem_type(cx.types, ty).unwrap_or(ty));
                current = match cx.types.get(*rest).map(|i| &i.kind) {
                    Some(TypeKind::Array { .. }) if cx.is_zst(*rest) => {
                        ResolvedPlace::JsVar { expr: jsast::undefined(), ty: *rest }
                    }
                    Some(TypeKind::Array { .. }) if is_linear => ResolvedPlace::Linear {
                        addr: addr_offset(base, (*from as u32) * stride),
                        ty: *rest,
                    },
                    Some(TypeKind::Array { len, .. }) => {
                        let window =
                            crate::ptr::window_slot(base, jsast::num(*from as f64), *len);
                        let (bind, ptr) = cx.temp(window);
                        pre.push(bind);
                        ResolvedPlace::DualSlotPtr { ptr, ty: *rest }
                    }
                    _ => {
                        let args = vec![
                            base,
                            jsast::num(*from as f64),
                            jsast::num(*to as f64),
                            jsast::boolean(*from_end),
                            jsast::num(stride as f64),
                        ];
                        let slice = jsast::rt_call("subslice", args);
                        if is_linear {
                            ResolvedPlace::Linear { addr: slice, ty: *rest }
                        } else {
                            ResolvedPlace::JsVar { expr: slice, ty: *rest }
                        }
                    }
                };
                variant = None;
                last_field = None;
            }
        }
    }
    (pre, current, is_direct_ref, last_field)
}
