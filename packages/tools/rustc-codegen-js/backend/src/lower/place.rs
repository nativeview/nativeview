//! Place resolution, read/write, address-of, and discriminant set for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::types::{EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::mem::{addr_offset, is_linear_aggregate, load_linear, store_discriminant, store_linear};
use super::operand::{
    elem_type, field_js_access, field_name_opt, field_offset, is_raw_ptr, is_transparent,
    peel_scalar_kind, ptr_pointee, scalar_slot_kind,
};

/// A resolved place in either linear memory or the JS Object model.
pub(super) enum ResolvedPlace {
    /// Byte address in linear `ArrayBuffer` memory.
    Linear { addr: Expr, ty: TypeId },
    /// Scalar pointer that may hold either a linear address (`number`) or a JS `{ buf, off }` slot.
    DualScalarPtr { ptr: Expr, scalar: ScalarKind, ty: TypeId },
    /// Thin pointer-to-pointer (`&&T`, `&mut *const T`) that may be a linear address or JS slot.
    DualPtr { ptr: Expr, ty: TypeId },
    /// Raw pointer to a non-ByteSet aggregate (`*mut T`) that may be a linear address or JS slot.
    DualSlotPtr { ptr: Expr, ty: TypeId },
    /// Assignable JS expression (`x`, `x[0]`, `obj.field`, `p.buf[p.off]`).
    JsVar { expr: Expr, ty: TypeId },
}

pub(super) fn resolve_place(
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
                    ResolvedPlace::Linear { addr, ty } => {
                        (load_linear(cx.types, cx.byte_set, ty, addr), ty)
                    }
                    ResolvedPlace::DualScalarPtr { ptr, scalar, ty } => {
                        (dual_scalar_read(ptr, scalar), ty)
                    }
                    ResolvedPlace::DualPtr { ptr, ty } => (dual_ptr_read(cx, ptr, ty), ty),
                    ResolvedPlace::DualSlotPtr { ptr, ty } => (dual_slot_read(ptr), ty),
                    ResolvedPlace::JsVar { expr, ty } => (expr, ty),
                };
                let pointee = ptr_pointee(cx.types, ptr_ty).unwrap_or(ptr_ty);
                is_direct_ref = false;
                if cx.byte_set.contains(pointee) {
                    current = ResolvedPlace::Linear { addr: ptr_expr, ty: pointee };
                } else if matches!(
                    cx.types.get(pointee).map(|i| &i.kind),
                    Some(TypeKind::Str | TypeKind::Slice(_) | TypeKind::DynTrait)
                ) {
                    current = ResolvedPlace::JsVar { expr: ptr_expr, ty: pointee };
                } else if let Some(scalar) = peel_scalar_kind(cx.types, pointee) {
                    let (bind, tmp) = cx.temp(ptr_expr);
                    pre.push(bind);
                    current =
                        ResolvedPlace::DualScalarPtr { ptr: tmp, scalar, ty: pointee };
                } else if cx.type_size(pointee) == 4 && ptr_pointee(cx.types, pointee).is_some() {
                    let (bind, tmp) = cx.temp(ptr_expr);
                    pre.push(bind);
                    current = ResolvedPlace::DualPtr { ptr: tmp, ty: pointee };
                } else if cx.types.get(pointee).is_some_and(|i| i.is_indirect_js)
                    && !is_raw_ptr(cx.types, ptr_ty)
                {
                    current = ResolvedPlace::JsVar { expr: ptr_expr, ty: pointee };
                    is_direct_ref = true;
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
                | ResolvedPlace::DualSlotPtr { ty: t, .. }
                | ResolvedPlace::JsVar { ty: t, .. } => {
                    *t = *ty;
                }
            },
            IrPlaceElem::Field { index, ty: field_ty } => {
                is_direct_ref = false;
                if cx.is_zst(*field_ty) {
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
                let (idx_pre, idx_expr) = read_place(
                    cx,
                    &IrPlace { local: *local, projections: Vec::new() },
                );
                pre.extend(idx_pre);
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        let stride = cx.type_size(elem_ty);
                        if matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Slice(_)))
                            && let Some(scalar) = peel_scalar_kind(cx.types, elem_ty)
                            && let Some(kind) = scalar_slot_kind(cx.types, elem_ty)
                        {
                            let slot = jsast::rt_call(
                                "slice_slot",
                                vec![
                                    addr,
                                    idx_expr,
                                    jsast::num(stride.max(1) as f64),
                                    jsast::string(kind),
                                ],
                            );
                            let (bind, tmp) = cx.temp(slot);
                            pre.push(bind);
                            ResolvedPlace::DualScalarPtr { ptr: tmp, scalar, ty: elem_ty }
                        } else {
                            let base = if matches!(
                                cx.types.get(ty).map(|i| &i.kind),
                                Some(TypeKind::Slice(_))
                            ) {
                                jsast::rt_call("ptr_off", vec![addr])
                            } else {
                                addr
                            };
                            let off = if stride <= 1 {
                                idx_expr
                            } else {
                                jsast::binary(BinOp::Mul, idx_expr, jsast::num(stride as f64))
                            };
                            ResolvedPlace::Linear {
                                addr: jsast::binary(BinOp::Add, base, off),
                                ty: elem_ty,
                            }
                        }
                    }
                    ResolvedPlace::DualScalarPtr { ptr, scalar, ty } => {
                        ResolvedPlace::DualScalarPtr { ptr, scalar, ty }
                    }
                    ResolvedPlace::DualPtr { ptr, ty } => ResolvedPlace::DualPtr { ptr, ty },
                    ResolvedPlace::DualSlotPtr { ptr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        ResolvedPlace::JsVar {
                            expr: jsast::index(dual_slot_read(ptr), idx_expr),
                            ty: elem_ty,
                        }
                    }
                    ResolvedPlace::JsVar { expr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        let indexed = if matches!(
                            cx.types.get(ty).map(|i| &i.kind),
                            Some(TypeKind::Slice(_))
                        ) {
                            let (bind, tmp) = cx.temp(expr);
                            pre.push(bind);
                            jsast::index(
                                jsast::member(tmp.clone(), "buf"),
                                jsast::binary(BinOp::Add, jsast::member(tmp, "off"), idx_expr),
                            )
                        } else {
                            jsast::index(expr, idx_expr)
                        };
                        ResolvedPlace::JsVar { expr: indexed, ty: elem_ty }
                    }
                };
                variant = None;
            }
            IrPlaceElem::ConstantIndex { offset, min_length, from_end } => {
                is_direct_ref = false;
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        let stride = cx.type_size(elem_ty);
                        let idx =
                            if *from_end { min_length.saturating_sub(*offset) } else { *offset };
                        if matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Slice(_)))
                            && let Some(scalar) = peel_scalar_kind(cx.types, elem_ty)
                            && let Some(kind) = scalar_slot_kind(cx.types, elem_ty)
                        {
                            let slot = jsast::rt_call(
                                "slice_slot",
                                vec![
                                    addr,
                                    jsast::num(idx as f64),
                                    jsast::num(stride.max(1) as f64),
                                    jsast::string(kind),
                                ],
                            );
                            let (bind, tmp) = cx.temp(slot);
                            pre.push(bind);
                            ResolvedPlace::DualScalarPtr { ptr: tmp, scalar, ty: elem_ty }
                        } else {
                            let base = if matches!(
                                cx.types.get(ty).map(|i| &i.kind),
                                Some(TypeKind::Slice(_))
                            ) {
                                jsast::rt_call("ptr_off", vec![addr])
                            } else {
                                addr
                            };
                            ResolvedPlace::Linear {
                                addr: addr_offset(base, (idx as u32) * stride),
                                ty: elem_ty,
                            }
                        }
                    }
                    ResolvedPlace::DualScalarPtr { ptr, scalar, ty } => {
                        ResolvedPlace::DualScalarPtr { ptr, scalar, ty }
                    }
                    ResolvedPlace::DualPtr { ptr, ty } => ResolvedPlace::DualPtr { ptr, ty },
                    ResolvedPlace::DualSlotPtr { ptr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        let base = dual_slot_read(ptr);
                        let idx = if *from_end {
                            jsast::binary(
                                BinOp::Sub,
                                jsast::member(base.clone(), "length"),
                                jsast::num(*offset as f64),
                            )
                        } else {
                            jsast::num(*offset as f64)
                        };
                        ResolvedPlace::JsVar { expr: jsast::index(base, idx), ty: elem_ty }
                    }
                    ResolvedPlace::JsVar { expr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        let idx = if *from_end {
                            jsast::binary(
                                BinOp::Sub,
                                jsast::member(expr.clone(), "length"),
                                jsast::num(*offset as f64),
                            )
                        } else {
                            jsast::num(*offset as f64)
                        };
                        ResolvedPlace::JsVar { expr: jsast::index(expr, idx), ty: elem_ty }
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

pub(super) fn read_place(cx: &LowerCx<'_>, place: &IrPlace) -> (Vec<Stmt>, Expr) {
    let (pre, resolved, _) = resolve_place(cx, place);
    let has_deref = place.projections.iter().any(|p| matches!(p, IrPlaceElem::Deref));
    let val = match resolved {
        ResolvedPlace::Linear { addr, ty } => load_linear(cx.types, cx.byte_set, ty, addr),
        ResolvedPlace::DualScalarPtr { ptr, scalar, .. } => dual_scalar_read(ptr, scalar),
        ResolvedPlace::DualPtr { ptr, ty } => dual_ptr_read(cx, ptr, ty),
        ResolvedPlace::DualSlotPtr { ptr, ty } => {
            if cx.is_zst(ty) {
                jsast::undefined()
            } else {
                let v = dual_slot_read(ptr);
                if cx.types.get(ty).is_some_and(|i| i.is_indirect_js) {
                    jsast::rt_call("shallow_copy", vec![v])
                } else {
                    v
                }
            }
        }
        ResolvedPlace::JsVar { expr, ty } => {
            if cx.is_zst(ty) {
                jsast::undefined()
            } else if has_deref && cx.types.get(ty).is_some_and(|i| i.is_indirect_js) {
                jsast::rt_call("shallow_copy", vec![expr])
            } else {
                expr
            }
        }
    };
    (pre, val)
}

pub(super) fn write_place(cx: &LowerCx<'_>, place: &IrPlace, value: Expr) -> Vec<Stmt> {
    let (mut out, resolved, is_direct_ref) = resolve_place(cx, place);
    match resolved {
        ResolvedPlace::Linear { addr, ty } => {
            out.extend(store_linear(cx.types, cx.byte_set, ty, addr, value));
        }
        ResolvedPlace::DualScalarPtr { ptr, scalar, .. } => {
            let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
            let slot_write = jsast::assign_stmt(
                jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr.clone(), "off")),
                value.clone(),
            );
            let lin_write = super::mem::store_scalar(scalar, ptr, value);
            out.push(jsast::if_else(is_num, vec![lin_write], vec![slot_write]));
        }
        ResolvedPlace::DualPtr { ptr, ty } => {
            let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
            let slot_write = jsast::assign_stmt(
                jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr.clone(), "off")),
                value.clone(),
            );
            let lin_write = store_linear(cx.types, cx.byte_set, ty, ptr, value);
            out.push(jsast::if_else(is_num, lin_write, vec![slot_write]));
        }
        ResolvedPlace::DualSlotPtr { ptr, ty } => {
            if !cx.is_zst(ty) {
                let is_num =
                    jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
                let lin_write =
                    jsast::expr_stmt(jsast::rt_call("lin_obj_set", vec![ptr.clone(), value.clone()]));
                let slot_write = jsast::assign_stmt(
                    jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr, "off")),
                    value,
                );
                out.push(jsast::if_else(is_num, vec![lin_write], vec![slot_write]));
            }
        }
        ResolvedPlace::JsVar { expr, ty } => {
            if !cx.is_zst(ty) {
                if is_direct_ref {
                    out.push(jsast::expr_stmt(jsast::rt_call("overwrite", vec![expr, value])));
                } else {
                    out.push(jsast::assign_stmt(expr, value));
                }
            }
        }
    }
    out
}

pub(super) fn addr_of_place(cx: &LowerCx<'_>, place: &IrPlace, is_raw: bool) -> (Vec<Stmt>, Expr) {
    let (pre, resolved, _) = resolve_place(cx, place);
    let ptr = match resolved {
        ResolvedPlace::Linear { addr, ty } => {
            if !is_raw
                && !cx.byte_set.contains(ty)
                && let Some(kind) = scalar_slot_kind(cx.types, ty)
            {
                jsast::rt_call("lin_slot", vec![addr, jsast::string(kind)])
            } else {
                addr
            }
        }
        ResolvedPlace::DualScalarPtr { ptr, .. } | ResolvedPlace::DualPtr { ptr, .. } => ptr,
        ResolvedPlace::DualSlotPtr { ptr, ty } => {
            if !is_raw && cx.types.get(ty).is_some_and(|i| i.is_indirect_js) {
                dual_slot_read(ptr)
            } else {
                ptr
            }
        }
        ResolvedPlace::JsVar { expr, ty } => {
            if !is_raw && matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Str)) {
                jsast::rt_call("as_str", vec![expr])
            } else if (!is_raw && cx.types.get(ty).is_some_and(|i| i.is_indirect_js))
                || matches!(
                    cx.types.get(ty).map(|i| &i.kind),
                    Some(TypeKind::Str | TypeKind::Slice(_) | TypeKind::DynTrait)
                )
            {
                expr
            } else {
                match expr {
                    Expr::Index(buf, off) => {
                        jsast::object_of(vec![("buf", *buf), ("off", *off)])
                    }
                    Expr::Member(buf, prop) => {
                        jsast::object_of(vec![("buf", *buf), ("off", jsast::string(prop))])
                    }
                    other => jsast::rt_call("box", vec![other]),
                }
            }
        }
    };
    (pre, ptr)
}

fn dual_ptr_read(cx: &LowerCx<'_>, ptr: Expr, ty: TypeId) -> Expr {
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    jsast::cond(
        is_num,
        load_linear(cx.types, cx.byte_set, ty, ptr.clone()),
        jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr, "off")),
    )
}

pub(super) fn dual_slot_read(ptr: Expr) -> Expr {
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    jsast::cond(
        is_num,
        jsast::rt_call("lin_obj_get", vec![ptr.clone()]),
        jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr, "off")),
    )
}

fn dual_scalar_read(ptr: Expr, scalar: ScalarKind) -> Expr {
    if matches!(scalar, ScalarKind::Int { bits: 64, signed: false }) {
        return jsast::rt_call("read_u64", vec![ptr]);
    }
    if matches!(scalar, ScalarKind::Int { bits: 64, signed: true }) {
        return jsast::rt_call("read_i64", vec![ptr]);
    }
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    jsast::cond(
        is_num,
        super::mem::load_scalar(scalar, ptr.clone()),
        jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr, "off")),
    )
}

pub(super) fn lower_set_discriminant(
    cx: &LowerCx<'_>,
    place: &IrPlace,
    ty: TypeId,
    variant: u32,
) -> Vec<Stmt> {
    let (mut out, resolved, _) = resolve_place(cx, place);
    let Some(info) = cx.types.get(ty) else { return out };
    match resolved {
        ResolvedPlace::Linear { addr, .. } => {
            if let Some(stmt) = store_discriminant(info, addr, variant) {
                out.push(stmt);
            }
        }
        ResolvedPlace::DualScalarPtr { .. }
        | ResolvedPlace::DualPtr { .. }
        | ResolvedPlace::DualSlotPtr { .. } => {}
        ResolvedPlace::JsVar { expr, .. } => {
            if let TypeKind::Enum { js_repr, variants, .. } = &info.kind {
                let tag = match js_repr {
                    EnumJsRepr::Number | EnumJsRepr::State => jsast::num(variant as f64),
                    EnumJsRepr::Tag { .. } => {
                        let name = variants.get(variant as usize).map_or("", |v| v.name.as_str());
                        jsast::string(name)
                    }
                };
                match js_repr {
                    EnumJsRepr::Tag { fieldless: false } | EnumJsRepr::State => {
                        out.push(jsast::assign_stmt(jsast::member(expr, "TAG"), tag));
                    }
                    _ => out.push(jsast::assign_stmt(expr, tag)),
                }
            }
        }
    }
    out
}
