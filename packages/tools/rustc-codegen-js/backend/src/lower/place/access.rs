//! Place indexing, reading, writing, and address-of lowering for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::super::LowerCx;
use super::super::mem::addr_offset;
use super::super::operand::{elem_type, peel_scalar_kind, scalar_slot_kind};
use super::dual::{
    dual_enum_read, dual_ptr_read, dual_read, dual_scalar_read, dual_slot_read, dual_slot_write,
    dual_write, lin_ref_slot, lin_slot_kind,
};
use super::{ResolvedPlace, resolve_place};

pub(super) fn index_linear_seq(
    cx: &LowerCx<'_>,
    pre: &mut Vec<Stmt>,
    addr: Expr,
    ty: TypeId,
    idx_expr: Expr,
    const_idx: Option<u32>,
) -> ResolvedPlace {
    let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
    let stride = cx.type_size(elem_ty);
    let is_slice = matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Slice(_)));
    if is_slice
        && let Some(scalar) = peel_scalar_kind(cx.types, elem_ty)
        && let Some(kind) = scalar_slot_kind(cx.types, elem_ty)
    {
        let slot = jsast::rt_call(
            "slice_slot",
            vec![addr, idx_expr, jsast::num(stride.max(1) as f64), jsast::string(kind)],
        );
        let (bind, tmp) = cx.temp(slot);
        pre.push(bind);
        return ResolvedPlace::DualScalarPtr { ptr: tmp, scalar, ty: elem_ty };
    }
    let base = if is_slice { jsast::rt_call("ptr_off", vec![addr]) } else { addr };
    let next = if let Some(ci) = const_idx {
        addr_offset(base, ci * stride)
    } else {
        let off = if stride <= 1 {
            idx_expr
        } else {
            jsast::binary(BinOp::Mul, idx_expr, jsast::num(stride as f64))
        };
        jsast::binary(BinOp::Add, base, off)
    };
    ResolvedPlace::Linear { addr: next, ty: elem_ty }
}

pub(super) fn index_js_seq(
    cx: &LowerCx<'_>,
    pre: &mut Vec<Stmt>,
    expr: Expr,
    ty: TypeId,
    offset: Expr,
    from_end: bool,
) -> Expr {
    if matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Slice(_))) {
        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
        if let Some(kind) = lin_slot_kind(cx, elem_ty) {
            let stride = jsast::num(cx.type_size(elem_ty).max(1) as f64);
            let slot_expr = if from_end {
                let (bind, tmp) = cx.temp(expr);
                pre.push(bind);
                let idx = jsast::binary(BinOp::Sub, jsast::member(tmp.clone(), "len"), offset);
                jsast::rt_call("slice_slot", vec![tmp, idx, stride, jsast::string(kind)])
            } else {
                jsast::rt_call("slice_slot", vec![expr, offset, stride, jsast::string(kind)])
            };
            let (bind_slot, slot) = cx.temp(slot_expr);
            pre.push(bind_slot);
            return jsast::index(jsast::member(slot.clone(), "buf"), jsast::member(slot, "off"));
        }
        let (bind, tmp) = cx.temp(expr);
        pre.push(bind);
        let idx = if from_end {
            jsast::binary(BinOp::Sub, jsast::member(tmp.clone(), "len"), offset)
        } else {
            offset
        };
        jsast::index(
            jsast::member(tmp.clone(), "buf"),
            jsast::binary(BinOp::Add, jsast::member(tmp, "off"), idx),
        )
    } else if from_end {
        let (bind, tmp) = cx.temp(expr);
        pre.push(bind);
        jsast::index(tmp.clone(), jsast::binary(BinOp::Sub, jsast::member(tmp, "length"), offset))
    } else {
        jsast::index(expr, offset)
    }
}

pub(in crate::lower) fn read_place(cx: &LowerCx<'_>, place: &IrPlace) -> (Vec<Stmt>, Expr) {
    let (pre, resolved, _) = resolve_place(cx, place);
    let has_deref = place.projections.iter().any(|p| matches!(p, IrPlaceElem::Deref));
    let val = match resolved {
        ResolvedPlace::Linear { addr, ty } => cx.load_linear(ty, addr),
        ResolvedPlace::DualScalarPtr { ptr, scalar, .. } => dual_scalar_read(ptr, scalar),
        ResolvedPlace::DualPtr { ptr, ty } => dual_ptr_read(cx, ptr, ty),
        ResolvedPlace::DualEnumPtr { ptr, ty } => dual_enum_read(cx, ptr, ty),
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

pub(in crate::lower) fn write_place(cx: &LowerCx<'_>, place: &IrPlace, value: Expr) -> Vec<Stmt> {
    let (mut out, resolved, is_direct_ref) = resolve_place(cx, place);
    match resolved {
        ResolvedPlace::Linear { addr, ty } => {
            out.extend(cx.store_linear(ty, addr, value));
        }
        ResolvedPlace::DualScalarPtr { ptr, scalar, .. } => {
            let lin = vec![super::super::mem::store_scalar(scalar, ptr.clone(), value.clone())];
            out.push(dual_write(ptr, value, lin));
        }
        ResolvedPlace::DualPtr { ptr, ty } | ResolvedPlace::DualEnumPtr { ptr, ty } => {
            let lin = cx.store_linear(ty, ptr.clone(), value.clone());
            out.push(dual_write(ptr, value, lin));
        }
        ResolvedPlace::DualSlotPtr { ptr, ty } if !cx.is_zst(ty) => {
            let lin = vec![jsast::expr_stmt(jsast::rt_call(
                "lin_obj_set",
                vec![ptr.clone(), value.clone()],
            ))];
            out.push(dual_slot_write(ptr, value, lin));
        }
        ResolvedPlace::DualSlotPtr { .. } => {}
        ResolvedPlace::JsVar { expr, ty } if !cx.is_zst(ty) => {
            out.push(if is_direct_ref {
                jsast::expr_stmt(jsast::rt_call("overwrite", vec![expr, value]))
            } else {
                jsast::assign_stmt(expr, value)
            });
        }
        ResolvedPlace::JsVar { .. } => {}
    }
    out
}

pub(in crate::lower) fn addr_of_place(
    cx: &LowerCx<'_>,
    place: &IrPlace,
    is_raw: bool,
) -> (Vec<Stmt>, Expr) {
    let (pre, resolved, _) = resolve_place(cx, place);
    let ptr = match resolved {
        ResolvedPlace::Linear { addr, ty }
        | ResolvedPlace::DualScalarPtr { ptr: addr, ty, .. }
        | ResolvedPlace::DualPtr { ptr: addr, ty } => {
            if !is_raw && matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Str)) {
                jsast::rt_call("as_str", vec![addr])
            } else if !is_raw && !cx.byte_set.contains(ty) {
                lin_ref_slot(cx, addr, ty)
            } else {
                addr
            }
        }
        ResolvedPlace::DualEnumPtr { ptr, ty } => {
            if !is_raw {
                if cx.types.get(ty).is_some_and(|i| i.is_indirect_js) {
                    let lin = cx.zst_tag_enum_view(ty, ptr.clone()).unwrap_or_else(|| ptr.clone());
                    dual_read(ptr, lin)
                } else {
                    cx.zst_tag_enum_view(ty, ptr.clone()).unwrap_or(ptr)
                }
            } else {
                ptr
            }
        }
        ResolvedPlace::DualSlotPtr { ptr, ty } => {
            if !is_raw && !cx.is_zst(ty) && cx.types.get(ty).is_some_and(|i| i.is_indirect_js) {
                dual_slot_read(ptr)
            } else if !is_raw && !cx.byte_set.contains(ty) {
                lin_ref_slot(cx, ptr, ty)
            } else {
                ptr
            }
        }
        ResolvedPlace::JsVar { expr, ty } => {
            if !is_raw && matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Str)) {
                jsast::rt_call("as_str", vec![expr])
            } else if (!is_raw && cx.types.get(ty).is_some_and(|i| i.is_indirect_js))
                || cx.types.get(ty).is_some_and(|i| !i.is_sized)
            {
                expr
            } else {
                match expr {
                    Expr::Index(buf, off) => jsast::object_of(vec![("buf", *buf), ("off", *off)]),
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
