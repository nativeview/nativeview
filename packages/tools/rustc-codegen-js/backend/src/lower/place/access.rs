//! Place indexing, reading, writing, and address-of lowering for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::super::LowerCx;
use super::super::mem::addr_offset;
use super::super::operand::elem_type;
use super::dual::{
    dual_enum_read, dual_ptr_read, dual_scalar_read, dual_slot_read, dual_slot_write,
    dual_typed_ptr, dual_write, js_array_len, typed_ptr,
};
use super::{ResolvedPlace, resolve_place, resolve_pointer};

/// The index of the `offset`-th element of the slice `slice` counted from its end, whose length
/// only the slice itself knows. Binds the slice, because it is named twice.
fn index_from_end(
    cx: &LowerCx<'_>,
    pre: &mut Vec<Stmt>,
    slice: Expr,
    offset: Expr,
) -> (Expr, Expr) {
    let (bind, tmp) = cx.temp(slice);
    pre.push(bind);
    let index = jsast::binary(BinOp::Sub, jsast::member(tmp.clone(), "len"), offset);
    (tmp, index)
}

/// The element a `ConstantIndex` projection names in linear memory.
pub(super) fn constant_index_linear_seq(
    cx: &LowerCx<'_>,
    pre: &mut Vec<Stmt>,
    addr: Expr,
    ty: TypeId,
    offset: u64,
    from_end: bool,
) -> ResolvedPlace {
    let index = jsast::num(offset as f64);
    if from_end {
        let (slice, index) = index_from_end(cx, pre, addr, index);
        return index_linear_seq(cx, pre, slice, ty, index, None);
    }
    index_linear_seq(cx, pre, addr, ty, index, Some(offset as u32))
}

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
    if is_slice && let Some(kind) = cx.elem_kind(elem_ty) {
        let slot = slice_slot(cx, addr, idx_expr, elem_ty, kind);
        return resolve_pointer(cx, pre, slot, elem_ty, false).0;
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

/// The pointer to the `index`-th `elem` of a slice in either model.
fn slice_slot(cx: &LowerCx<'_>, slice: Expr, index: Expr, elem: TypeId, kind: Expr) -> Expr {
    let stride = jsast::num(f64::from(cx.type_size(elem).max(1)));
    jsast::rt_call("slice_slot", vec![slice, index, stride, kind])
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
        let (slice, index) = if from_end {
            index_from_end(cx, pre, expr, offset)
        } else {
            (expr, offset)
        };
        if let Some(kind) = cx.elem_kind(elem_ty) {
            let (bind, slot) = cx.temp(slice_slot(cx, slice, index, elem_ty, kind));
            pre.push(bind);
            return crate::ptr::slot_element(slot);
        }
        let slice = if from_end {
            slice
        } else {
            let (bind, tmp) = cx.temp(slice);
            pre.push(bind);
            tmp
        };
        jsast::index(
            jsast::member(slice.clone(), "buf"),
            jsast::binary(BinOp::Add, jsast::member(slice, "off"), index),
        )
    } else {
        jsast::index(expr, offset)
    }
}

pub(in crate::lower) fn read_place(cx: &LowerCx<'_>, place: &IrPlace) -> (Vec<Stmt>, Expr) {
    let (pre, resolved, _) = resolve_place(cx, place);
    (pre, read_resolved(cx, resolved))
}

/// What is at `*ptr`, for the intrinsics that read through a raw pointer.
pub(in crate::lower) fn read_through(
    cx: &LowerCx<'_>,
    ptr: Expr,
    pointee: TypeId,
) -> (Vec<Stmt>, Expr) {
    let mut pre = Vec::new();
    let (resolved, _) = resolve_pointer(cx, &mut pre, ptr, pointee, false);
    let value = read_resolved(cx, resolved);
    (pre, value)
}

/// `*ptr = value`, for the intrinsics that write through a raw pointer.
pub(in crate::lower) fn write_through(
    cx: &LowerCx<'_>,
    ptr: Expr,
    pointee: TypeId,
    value: Expr,
) -> Vec<Stmt> {
    let mut out = Vec::new();
    let (resolved, is_direct_ref) = resolve_pointer(cx, &mut out, ptr, pointee, false);
    write_resolved(cx, resolved, is_direct_ref, value, &mut out);
    out
}

/// The value at a place: not a copy, but the object that is there.
fn read_resolved(cx: &LowerCx<'_>, resolved: ResolvedPlace) -> Expr {
    match resolved {
        ResolvedPlace::Linear { addr, ty } => cx.load_linear(ty, addr),
        ResolvedPlace::DualScalarPtr { ptr, scalar, .. } => dual_scalar_read(ptr, scalar),
        ResolvedPlace::DualPtr { ptr, ty } => dual_ptr_read(cx, ptr, ty),
        ResolvedPlace::DualEnumPtr { ptr, ty } => dual_enum_read(cx, ptr, ty),
        ResolvedPlace::DualSlotPtr { ptr, ty } => {
            if cx.is_zst(ty) { jsast::undefined() } else { dual_slot_read(cx, ptr, ty) }
        }
        ResolvedPlace::JsVar { expr, ty } => {
            if cx.is_zst(ty) { jsast::undefined() } else { expr }
        }
    }
}

pub(in crate::lower) fn write_place(cx: &LowerCx<'_>, place: &IrPlace, value: Expr) -> Vec<Stmt> {
    let (mut out, resolved, is_direct_ref) = resolve_place(cx, place);
    write_resolved(cx, resolved, is_direct_ref, value, &mut out);
    out
}

fn write_resolved(
    cx: &LowerCx<'_>,
    resolved: ResolvedPlace,
    is_direct_ref: bool,
    value: Expr,
    out: &mut Vec<Stmt>,
) {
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
            let is_array = js_array_len(cx, ty).is_some();
            out.push(dual_slot_write(ptr, value, lin, is_array));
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
}

pub(in crate::lower) fn addr_of_place(
    cx: &LowerCx<'_>,
    place: &IrPlace,
    is_raw: bool,
) -> (Vec<Stmt>, Expr) {
    let (pre, resolved, _) = resolve_place(cx, place);
    let ptr = match resolved {
        ResolvedPlace::Linear { addr, ty } => {
            if !is_raw && matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Str)) {
                jsast::rt_call("as_str", vec![addr])
            } else {
                typed_ptr(cx, addr, ty, is_raw)
            }
        }
        ResolvedPlace::DualScalarPtr { ptr, ty, .. }
        | ResolvedPlace::DualPtr { ptr, ty }
        | ResolvedPlace::DualEnumPtr { ptr, ty } => dual_typed_ptr(cx, ptr, ty, is_raw),
        ResolvedPlace::DualSlotPtr { ptr, ty } => {
            if !is_raw && !cx.is_zst(ty) && cx.types.get(ty).is_some_and(|i| i.is_indirect_js) {
                dual_slot_read(cx, ptr, ty)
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
