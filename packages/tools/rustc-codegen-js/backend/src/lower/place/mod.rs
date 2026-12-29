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

pub(in crate::lower) use access::{addr_of_place, read_place, write_place};
use access::{index_js_seq, index_linear_seq};
pub(in crate::lower) use dual::{
    dual_enum_read, dual_slot_read, lin_slot_kind, lower_set_discriminant,
};
use dual::{dual_ptr_read, dual_scalar_read};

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

pub(in crate::lower) fn resolve_place(
    cx: &LowerCx<'_>,
    place: &IrPlace,
) -> (Vec<Stmt>, ResolvedPlace, bool) {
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
    let mut is_direct_ref = false;

    for elem in &place.projections {
        match elem {
            IrPlaceElem::Deref => {
                let (ptr_expr, ptr_ty) = match current {
                    ResolvedPlace::Linear { addr, ty } => (cx.load_linear(ty, addr), ty),
                    ResolvedPlace::DualScalarPtr { ptr, scalar, ty } => {
                        (dual_scalar_read(ptr, scalar), ty)
                    }
                    ResolvedPlace::DualPtr { ptr, ty } => (dual_ptr_read(cx, ptr, ty), ty),
                    ResolvedPlace::DualEnumPtr { ptr, ty } => (dual_enum_read(cx, ptr, ty), ty),
                    ResolvedPlace::DualSlotPtr { ptr, ty } => (dual_slot_read(ptr), ty),
                    ResolvedPlace::JsVar { expr, ty } => (expr, ty),
                };
                let pointee = ptr_pointee(cx.types, ptr_ty).unwrap_or(ptr_ty);
                is_direct_ref = false;
                if let Some(TypeKind::Scalar(scalar)) = cx.types.get(pointee).map(|i| &i.kind) {
                    let (bind, tmp) = cx.temp(ptr_expr);
                    pre.push(bind);
                    current =
                        ResolvedPlace::DualScalarPtr { ptr: tmp, scalar: *scalar, ty: pointee };
                } else if cx.byte_set.contains(pointee)
                    || (cx.types.get(pointee).is_some_and(|i| !i.is_sized)
                        && !matches!(
                            cx.types.get(pointee).map(|i| &i.kind),
                            Some(TypeKind::Str | TypeKind::Slice(_) | TypeKind::DynTrait)
                        ))
                {
                    current = ResolvedPlace::Linear { addr: ptr_expr, ty: pointee };
                } else if matches!(
                    cx.types.get(pointee).map(|i| &i.kind),
                    Some(TypeKind::Str | TypeKind::Slice(_) | TypeKind::DynTrait)
                ) {
                    current = ResolvedPlace::JsVar { expr: ptr_expr, ty: pointee };
                } else if let Some(scalar) = peel_scalar_kind(cx.types, pointee) {
                    let (bind, tmp) = cx.temp(ptr_expr);
                    pre.push(bind);
                    current = ResolvedPlace::DualScalarPtr { ptr: tmp, scalar, ty: pointee };
                } else if let Some(inner_p) = ptr_pointee(cx.types, pointee)
                    && (cx.type_size(pointee) == 4
                        || (cx.type_size(pointee) == 8
                            && cx.types.get(inner_p).is_some_and(|i| !i.is_sized)))
                {
                    let (bind, tmp) = cx.temp(ptr_expr);
                    pre.push(bind);
                    current = ResolvedPlace::DualPtr { ptr: tmp, ty: pointee };
                } else if cx.types.get(pointee).is_some_and(|i| i.is_indirect_js)
                    && !is_raw_ptr(cx.types, ptr_ty)
                {
                    current = ResolvedPlace::JsVar { expr: ptr_expr, ty: pointee };
                    is_direct_ref = true;
                } else if super::mem::is_zst_only_tag_enum(cx.types, pointee) {
                    let (bind, tmp) = cx.temp(ptr_expr);
                    pre.push(bind);
                    current = ResolvedPlace::DualEnumPtr { ptr: tmp, ty: pointee };
                } else {
                    let (bind, tmp) = cx.temp(ptr_expr);
                    pre.push(bind);
                    current = ResolvedPlace::DualSlotPtr { ptr: tmp, ty: pointee };
                }
                variant = None;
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
                    continue;
                }
                let idx = *index as usize;
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => {
                        let off = field_offset(cx.types, ty, variant, idx);
                        let is_unsized_parent = cx.types.get(ty).is_some_and(|i| !i.is_sized);
                        if is_unsized_parent {
                            let is_unsized_field =
                                cx.types.get(*field_ty).is_some_and(|i| !i.is_sized);
                            let fname = field_name_opt(cx.types, ty, variant, idx);
                            let mk_ptr = |base: Expr| {
                                if let Some(ref name) = fname {
                                    jsast::rt_call(
                                        "fat_field_ptr",
                                        vec![base, jsast::num(off as f64), jsast::string(name)],
                                    )
                                } else {
                                    addr_offset(base, off)
                                }
                            };
                            if is_unsized_field {
                                let (bind, tmp) = cx.temp(addr);
                                pre.push(bind);
                                let meta = jsast::member(tmp.clone(), "meta");
                                let new_ptr = if let Some(ref name) = fname {
                                    jsast::rt_call(
                                        "fat_field_ptr",
                                        vec![
                                            jsast::member(tmp, "ptr"),
                                            jsast::num(off as f64),
                                            jsast::string(name),
                                            meta.clone(),
                                        ],
                                    )
                                } else {
                                    addr_offset(jsast::member(tmp, "ptr"), off)
                                };
                                let fat = if matches!(
                                    cx.types.get(*field_ty).map(|i| &i.kind),
                                    Some(TypeKind::Slice(_) | TypeKind::Str)
                                ) {
                                    jsast::rt_call("slice", vec![new_ptr, meta])
                                } else {
                                    jsast::object_of(vec![("ptr", new_ptr), ("meta", meta)])
                                };
                                ResolvedPlace::Linear { addr: fat, ty: *field_ty }
                            } else {
                                let base = jsast::member(addr, "ptr");
                                ResolvedPlace::Linear { addr: mk_ptr(base), ty: *field_ty }
                            }
                        } else {
                            ResolvedPlace::Linear { addr: addr_offset(addr, off), ty: *field_ty }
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
                            let js_slot = jsast::object_of(vec![
                                (
                                    "buf",
                                    jsast::index(
                                        jsast::member(ptr.clone(), "buf"),
                                        jsast::member(ptr.clone(), "off"),
                                    ),
                                ),
                                ("off", jsast::string(fname)),
                            ]);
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
                            ResolvedPlace::DualSlotPtr { ptr, ty: *field_ty }
                        } else {
                            let base = dual_slot_read(ptr);
                            let next = field_js_access(cx.types, ty, variant, idx, base);
                            if is_linear_aggregate(cx.types, cx.byte_set, *field_ty) {
                                ResolvedPlace::Linear { addr: next, ty: *field_ty }
                            } else {
                                ResolvedPlace::JsVar { expr: next, ty: *field_ty }
                            }
                        }
                    }
                    ResolvedPlace::JsVar { expr, ty } => {
                        let next = if is_transparent(cx.types, ty) {
                            expr
                        } else {
                            field_js_access(cx.types, ty, variant, idx, expr)
                        };
                        if is_linear_aggregate(cx.types, cx.byte_set, *field_ty) {
                            ResolvedPlace::Linear { addr: next, ty: *field_ty }
                        } else {
                            ResolvedPlace::JsVar { expr: next, ty: *field_ty }
                        }
                    }
                };
                variant = None;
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
                        let indexed =
                            index_js_seq(cx, &mut pre, dual_slot_read(ptr), ty, idx_expr, false);
                        ResolvedPlace::JsVar { expr: indexed, ty: elem_ty }
                    }
                    ResolvedPlace::JsVar { expr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        let indexed = index_js_seq(cx, &mut pre, expr, ty, idx_expr, false);
                        ResolvedPlace::JsVar { expr: indexed, ty: elem_ty }
                    }
                };
                variant = None;
            }
            IrPlaceElem::ConstantIndex { offset, min_length, from_end } => {
                is_direct_ref = false;
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => {
                        let idx =
                            if *from_end { min_length.saturating_sub(*offset) } else { *offset };
                        index_linear_seq(
                            cx,
                            &mut pre,
                            addr,
                            ty,
                            jsast::num(idx as f64),
                            Some(idx as u32),
                        )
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
                        let indexed = index_js_seq(
                            cx,
                            &mut pre,
                            dual_slot_read(ptr),
                            ty,
                            jsast::num(*offset as f64),
                            *from_end,
                        );
                        ResolvedPlace::JsVar { expr: indexed, ty: elem_ty }
                    }
                    ResolvedPlace::JsVar { expr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        let indexed = index_js_seq(
                            cx,
                            &mut pre,
                            expr,
                            ty,
                            jsast::num(*offset as f64),
                            *from_end,
                        );
                        ResolvedPlace::JsVar { expr: indexed, ty: elem_ty }
                    }
                };
                variant = None;
            }
            IrPlaceElem::Subslice { from, to, from_end } => {
                is_direct_ref = false;
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        let stride = cx.type_size(elem_ty).max(1);
                        if matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Slice(_))) {
                            ResolvedPlace::Linear {
                                addr: jsast::rt_call(
                                    "subslice",
                                    vec![
                                        addr,
                                        jsast::num(*from as f64),
                                        jsast::num(*to as f64),
                                        jsast::boolean(*from_end),
                                        jsast::num(stride as f64),
                                    ],
                                ),
                                ty,
                            }
                        } else {
                            ResolvedPlace::Linear {
                                addr: addr_offset(addr, (*from as u32) * stride),
                                ty,
                            }
                        }
                    }
                    ResolvedPlace::DualScalarPtr { ptr, scalar, ty } => {
                        ResolvedPlace::DualScalarPtr { ptr, scalar, ty }
                    }
                    ResolvedPlace::DualPtr { ptr, ty } => ResolvedPlace::DualPtr { ptr, ty },
                    ResolvedPlace::DualEnumPtr { ptr, ty } => {
                        ResolvedPlace::DualEnumPtr { ptr, ty }
                    }
                    ResolvedPlace::DualSlotPtr { ptr, ty } => {
                        ResolvedPlace::DualSlotPtr { ptr, ty }
                    }
                    ResolvedPlace::JsVar { expr, ty } => {
                        if matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Slice(_))) {
                            let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                            let stride = cx.type_size(elem_ty).max(1);
                            ResolvedPlace::JsVar {
                                expr: jsast::rt_call(
                                    "subslice",
                                    vec![
                                        expr,
                                        jsast::num(*from as f64),
                                        jsast::num(*to as f64),
                                        jsast::boolean(*from_end),
                                        jsast::num(stride as f64),
                                    ],
                                ),
                                ty,
                            }
                        } else {
                            ResolvedPlace::JsVar { expr, ty }
                        }
                    }
                };
                variant = None;
            }
        }
    }
    (pre, current, is_direct_ref)
}
