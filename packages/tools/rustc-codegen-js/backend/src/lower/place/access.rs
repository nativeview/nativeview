//! Place indexing, reading, writing, and address-of lowering for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::super::LowerCx;
use super::super::mem::addr_offset;
use super::super::operand::elem_type;
use super::dual::{
    dual_enum_read, dual_ptr_read, dual_scalar_read, dual_slot_pin_read, dual_slot_read,
    dual_slot_write, dual_typed_ptr, dual_write, js_array_len, typed_ptr,
};
use super::{ResolvedPlace, resolve_addr_target, resolve_place, resolve_pointer, resolve_target};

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
    } else if stride == 0 {
        base
    } else {
        let off = if stride == 1 {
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
    let (mut out, resolved, is_direct_ref, _) = resolve_target(cx, place);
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
            out.push(dual_write(ptr, value, lin, false));
        }
        ResolvedPlace::DualPtr { ptr, ty } | ResolvedPlace::DualEnumPtr { ptr, ty } => {
            let lin = cx.store_linear(ty, ptr.clone(), value.clone());
            let is_object = cx.types.get(ty).is_some_and(|i| i.is_indirect_js);
            out.push(dual_write(ptr, value, lin, is_object));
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
    if is_raw
        && let Some((IrPlaceElem::Field { index, ty: field_ty }, prefix)) =
            place.projections.split_last()
        && cx.is_zst(*field_ty)
    {
        let parent = IrPlace { local: place.local, projections: prefix.to_vec() };
        let (parent_pre, parent_resolved, _, _) = resolve_target(cx, &parent);
        let parent_ty = match &parent_resolved {
            ResolvedPlace::JsVar { ty, .. } | ResolvedPlace::DualSlotPtr { ty, .. } => Some(*ty),
            _ => None,
        };
        if let Some(pty) = parent_ty.filter(|&ty| is_rc_inner_ir(cx, ty))
            && let Some(name) =
                super::super::operand::field_name_opt(cx.types, pty, None, *index as usize)
            && matches!(name.as_str(), "value" | "data")
        {
            let off = super::super::operand::field_offset(cx.types, pty, None, *index as usize);
            let parent_expr = read_resolved(cx, parent_resolved);
            return (parent_pre, crate::ptr::field_slot(parent_expr, name, u64::from(off)));
        }
    }
    let (pre, resolved, _, last_field) = resolve_addr_target(cx, place, is_raw);
    let owner_layout = |parent_ty: TypeId| {
        if !is_raw || is_rc_inner_ir(cx, parent_ty) {
            return None;
        }
        let (_, leaves) = cx.address_layout(parent_ty);
        leaves.map(|fl| (u64::from(cx.type_size(parent_ty)), fl))
    };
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
                dual_slot_pin_read(cx, ptr, ty)
            } else {
                ptr
            }
        }
        ResolvedPlace::JsVar { expr, ty } => {
            if cx.is_zst(ty) {
                jsast::rt_call("_dangling", vec![jsast::num(cx.type_align(ty).max(1) as f64)])
            } else if !is_raw && matches!(cx.types.get(ty).map(|i| &i.kind), Some(TypeKind::Str)) {
                jsast::rt_call("as_str", vec![expr])
            } else if (!is_raw && cx.types.get(ty).is_some_and(|i| i.is_indirect_js))
                || cx.types.get(ty).is_some_and(|i| !i.is_sized)
            {
                expr
            } else if let Some((off, parent_ty)) = last_field
                && let Expr::Member(base, name) = expr
            {
                crate::ptr::field_slot_key(
                    *base,
                    jsast::string(name),
                    u64::from(off),
                    owner_layout(parent_ty),
                )
            } else if let Some((off, parent_ty)) = last_field
                && let Expr::Index(base, key) = expr
            {
                crate::ptr::field_slot_key(*base, *key, u64::from(off), owner_layout(parent_ty))
            } else {
                crate::ptr::to_place(&expr).unwrap_or_else(|| jsast::rt_call("box", vec![expr]))
            }
        }
    };
    (pre, ptr)
}

/// Whether `ty` is `Cell<usize>` (`{ value: UnsafeCell<usize> }`) or `Atomic<usize>`
/// (`{ v: UnsafeCell<usize> }`), matching `alloc::rc::RcInner` / `alloc::sync::ArcInner` headers.
fn is_refcount_cell_ir(cx: &LowerCx<'_>, ty: TypeId, expected_outer_field: &str) -> bool {
    use crate::ir::types::{Int, ScalarKind};
    let Some(TypeKind::Struct { fields, transparent_field: Some(0), .. }) =
        cx.types.get(ty).map(|i| &i.kind)
    else {
        return false;
    };
    let [outer] = fields.as_slice() else { return false };
    if outer.name != expected_outer_field {
        return false;
    }
    let Some(TypeKind::Struct { fields: inner_fields, transparent_field: Some(0), .. }) =
        cx.types.get(outer.ty).map(|i| &i.kind)
    else {
        return false;
    };
    let [inner] = inner_fields.as_slice() else { return false };
    inner.name == "value"
        && matches!(
            cx.types.get(inner.ty).map(|i| &i.kind),
            Some(TypeKind::Scalar(ScalarKind::Int(Int { bits: 32, signed: false })))
        )
}

fn is_rc_inner_ir(cx: &LowerCx<'_>, ty: TypeId) -> bool {
    let ty = super::super::cast::peel_transparent(cx.types, ty);
    let Some(TypeKind::Struct { fields, .. }) = cx.types.get(ty).map(|i| &i.kind) else {
        return false;
    };
    if fields.len() != 3 {
        return false;
    }
    let find = |name: &str| fields.iter().find(|f| f.name == name);
    let (Some(strong), Some(weak)) = (find("strong"), find("weak")) else {
        return false;
    };
    if strong.ty != weak.ty {
        return false;
    }
    (find("value").is_some() && is_refcount_cell_ir(cx, strong.ty, "value"))
        || (find("data").is_some() && is_refcount_cell_ir(cx, strong.ty, "v"))
}
