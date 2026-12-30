//! Aggregate and repeat lowering for the link-time hybrid lowerer, including direct in-place
//! initialization of linear aggregates without a temporary `sp_alloc` + `lin_copy`.

use crate::ir::body::*;
use crate::ir::types::{EnumJsRepr, Int, ScalarKind};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::mem::{addr_offset, is_linear_aggregate, store_discriminant};
use super::operand::{
    is_transparent, lower_operand, peel_scalar_kind, ptr_pointee, transparent_idx, variant_tag,
};

/// Stores a linear aggregate's discriminant and field values directly into `addr`.
pub(super) fn store_linear_aggregate(
    cx: &LowerCx<'_>,
    addr: Expr,
    kind: &IrAggregateKind,
    operands: &[IrOperand],
    ty: TypeId,
) -> Vec<Stmt> {
    let mut out = Vec::new();
    let mut vals = Vec::with_capacity(operands.len());
    for op in operands {
        let (mut p, v) = lower_operand(cx, op);
        out.append(&mut p);
        vals.push(v);
    }
    store_linear_aggregate_vals(cx, addr, kind, vals, ty, &mut out);
    out
}

fn store_linear_aggregate_vals(
    cx: &LowerCx<'_>,
    addr: Expr,
    kind: &IrAggregateKind,
    vals: Vec<Expr>,
    ty: TypeId,
    out: &mut Vec<Stmt>,
) {
    let Some(info) = cx.types.get(ty) else { return };
    match (&info.kind, kind) {
        (TypeKind::Array { elem, .. }, _) => {
            let stride = cx.type_size(*elem);
            for (i, v) in vals.into_iter().enumerate() {
                out.extend(cx.store_linear(
                    *elem,
                    addr_offset(addr.clone(), (i as u32) * stride),
                    v,
                ));
            }
        }
        (
            TypeKind::Struct { fields, .. }
            | TypeKind::Tuple { fields }
            | TypeKind::Closure { upvars: fields },
            _,
        ) => {
            for (f, v) in fields.iter().zip(vals) {
                out.extend(cx.store_linear(f.ty, addr_offset(addr.clone(), f.offset), v));
            }
        }
        (TypeKind::Union { fields, .. }, IrAggregateKind::Union { active_field }) => {
            if let (Some(f), Some(v)) = (fields.get(*active_field as usize), vals.into_iter().next())
            {
                out.extend(cx.store_linear(f.ty, addr, v));
            }
        }
        (tagged, IrAggregateKind::Enum { .. } | IrAggregateKind::Coroutine) => {
            let Some(of) = tagged.tagged() else { return };
            // A coroutine starts out in its first state, which holds what it captured.
            let variant = match kind {
                IrAggregateKind::Enum { variant } => *variant,
                _ => 0,
            };
            out.extend(store_discriminant(of, addr.clone(), variant));
            if let Some(variant) = of.variants.get(variant as usize) {
                for (f, v) in variant.fields.iter().zip(vals) {
                    out.extend(cx.store_linear(f.ty, addr_offset(addr.clone(), f.offset), v));
                }
            }
        }
        _ => {}
    }
}

pub(super) fn lower_aggregate(
    cx: &LowerCx<'_>,
    kind: &IrAggregateKind,
    operands: &[IrOperand],
    ty: TypeId,
) -> (Vec<Stmt>, Expr) {
    let mut pre = Vec::new();
    let mut vals = Vec::with_capacity(operands.len());
    for op in operands {
        let (mut p, v) = lower_operand(cx, op);
        pre.append(&mut p);
        vals.push(v);
    }

    if is_linear_aggregate(cx.types, cx.byte_set, ty) {
        let size = cx.type_size(ty).max(1);
        let align = cx.type_align(ty);
        let (bind, addr) = cx.temp(jsast::rt_call(
            "sp_alloc",
            vec![jsast::num(size as f64), jsast::num(align as f64)],
        ));
        pre.push(bind);
        store_linear_aggregate_vals(cx, addr.clone(), kind, vals, ty, &mut pre);
        return (pre, addr);
    }

    if is_transparent(cx.types, ty) {
        let expr = if matches!(kind, IrAggregateKind::Union { .. }) {
            let v = vals.into_iter().next().unwrap_or_else(jsast::undefined);
            if matches!(v, Expr::Undefined)
                && matches!(
                    peel_scalar_kind(cx.types, ty),
                    Some(ScalarKind::Int(Int { bits: 64 | 128, .. }))
                )
            {
                jsast::bigint(0u64)
            } else {
                v
            }
        } else {
            let idx = transparent_idx(cx.types, ty).unwrap_or(0);
            vals.into_iter().nth(idx).unwrap_or_else(jsast::undefined)
        };
        return (pre, expr);
    }
    let expr = match kind {
        IrAggregateKind::Array | IrAggregateKind::Tuple | IrAggregateKind::Closure => {
            if vals.is_empty() && matches!(kind, IrAggregateKind::Tuple) {
                jsast::undefined()
            } else {
                jsast::array(vals)
            }
        }
        IrAggregateKind::RawPtr => {
            let mut it = vals.into_iter();
            let ptr = it.next().unwrap_or_else(jsast::undefined);
            let meta = it.next().unwrap_or_else(jsast::undefined);
            let from_p = operands
                .first()
                .and_then(|op| operand_ty(cx, op))
                .and_then(|t| ptr_pointee(cx.types, t));
            let to_p = ptr_pointee(cx.types, ty);
            if cx.type_size(ty) == 4 {
                let (mut p2, ptr) = super::cast::convert_ptr_rep(cx, from_p, to_p, ty, ptr);
                pre.append(&mut p2);
                return (pre, ptr);
            }
            if let Some(pointee) = to_p {
                let pointee = super::cast::peel_transparent(cx.types, pointee);
                if let Some(layout) = crate::ptr::DstLayout::get(cx.types, pointee)
                    && layout.is_dyn()
                {
                    return (pre, layout.build_dyn(ptr, meta));
                }
                if let Some(TypeKind::Slice(elem)) = cx.types.get(pointee).map(|i| &i.kind)
                    && !cx.byte_set.contains(*elem)
                    && let Some(TypeKind::Array { elem: inner, len }) =
                        cx.types.get(*elem).map(|i| &i.kind)
                {
                    let mut args = vec![ptr, meta, jsast::num(*len as f64)];
                    args.extend(cx.elem_kind(*inner));
                    return (pre, jsast::rt_call("chunk_slice", args));
                }
                let elem = match cx.types.get(pointee).map(|i| &i.kind) {
                    Some(TypeKind::Slice(elem)) => Some(cx.elem_kind(*elem)),
                    Some(TypeKind::Str) => Some(None),
                    _ => None,
                };
                if let Some(kind) = elem {
                    // The data pointer may still be one to something else: the compiler drops a cast
                    // that only this aggregate looked at.
                    let ptr = match (from_p, cx.types.get(pointee).map(|i| &i.kind)) {
                        (Some(from), Some(TypeKind::Slice(elem)))
                            if super::cast::peel_transparent(cx.types, from)
                                != super::cast::peel_transparent(cx.types, *elem) =>
                        {
                            let ptr_ty = operands.first().and_then(|op| operand_ty(cx, op)).unwrap_or(ty);
                            let (mut p2, ptr) = super::cast::convert_ptr_rep(
                                cx, from_p, Some(*elem), ptr_ty, ptr,
                            );
                            pre.append(&mut p2);
                            ptr
                        }
                        (Some(from), Some(TypeKind::Str)) if cx.is_zst(from) => {
                            crate::ptr::unerase_scalar(ptr, jsast::string("u8"))
                        }
                        _ => ptr,
                    };
                    let mut args = vec![ptr, meta];
                    args.extend(kind);
                    let is_mut = cx
                        .types
                        .get(ty)
                        .is_some_and(|i| matches!(i.kind, TypeKind::Ptr { is_mut: true, .. }));
                    return (pre, jsast::rt_call(crate::ptr::slice_helper(is_mut), args));
                }
            }
            let (mut p2, ptr) = if from_p.is_some_and(|fp| !cx.byte_set.contains(fp))
                && to_p.is_some_and(|tp| cx.byte_set.contains(tp))
            {
                super::cast::convert_ptr_rep(cx, from_p, to_p, ty, ptr)
            } else {
                (Vec::new(), ptr)
            };
            pre.append(&mut p2);
            jsast::object_of(vec![("ptr", ptr), ("meta", meta)])
        }
        IrAggregateKind::Struct => {
            let entries = match cx.types.get(ty).map(|i| &i.kind) {
                Some(TypeKind::Struct { fields, .. }) => fields
                    .iter()
                    .zip(vals)
                    .filter(|(f, _)| !cx.is_zst(f.ty))
                    .map(|(f, v)| (f.name.clone(), v))
                    .collect(),
                _ => Vec::new(),
            };
            jsast::object(entries)
        }
        IrAggregateKind::Enum { variant } => {
            match cx.types.get(ty).and_then(|info| info.kind.tagged()) {
                Some(of) if matches!(of.js_repr, EnumJsRepr::Tag { fieldless: false }) => {
                    let tag = variant_tag(of, *variant);
                    let mut entries = vec![(crate::value::tag_key().to_owned(), tag)];
                    let variant = of.variants.get(*variant as usize);
                    let fields = variant.into_iter().flat_map(|variant| &variant.fields);
                    let live = fields.zip(vals).filter(|(field, _)| !cx.is_zst(field.ty));
                    entries.extend(live.map(|(field, value)| (field.name.clone(), value)));
                    jsast::object(entries)
                }
                Some(of) => variant_tag(of, *variant),
                None => jsast::object(Vec::new()),
            }
        }
        IrAggregateKind::Union { active_field } => {
            let name = match cx.types.get(ty).map(|i| &i.kind) {
                Some(TypeKind::Union { fields, .. }) => fields
                    .get(*active_field as usize)
                    .map_or_else(
                        || crate::naming::Namer::field_ident(&active_field.to_string()),
                        |f| f.name.clone(),
                    ),
                _ => crate::naming::Namer::field_ident(&active_field.to_string()),
            };
            let v = vals.into_iter().next().unwrap_or_else(jsast::undefined);
            jsast::object(vec![(name, v)])
        }
        IrAggregateKind::Coroutine => {
            let mut entries = Vec::with_capacity(vals.len() + 1);
            entries.push((crate::value::tag_key().to_owned(), jsast::num(0.0)));
            for (i, v) in vals.into_iter().enumerate() {
                entries.push((i.to_string(), v));
            }
            jsast::object(entries)
        }
    };
    (pre, expr)
}

pub(super) fn fill_linear_repeat(
    cx: &LowerCx<'_>,
    addr: Expr,
    operand: &IrOperand,
    elem_ty: TypeId,
    count: u64,
) -> Vec<Stmt> {
    let mut out = Vec::new();
    let stride = cx.type_size(elem_ty);
    if count == 0 || stride == 0 {
        return out;
    }
    let total = (stride as u64) * count;
    if matches!(
        operand,
        IrOperand::Const(
            IrConst::Int { value: 0, .. }
                | IrConst::Float { raw_bits: 0, .. }
                | IrConst::Bool(false)
                | IrConst::Char(0)
        )
    ) {
        out.push(jsast::expr_stmt(jsast::rt_call(
            "lin_write_bytes",
            vec![addr, jsast::num(0), jsast::num(total as f64)],
        )));
        return out;
    }
    let (mut pre, val) = lower_operand(cx, operand);
    out.append(&mut pre);
    let (bind_v, v_id) = cx.temp(val);
    out.push(bind_v);
    if count <= 8 {
        for i in 0..count {
            out.extend(cx.store_linear(
                elem_ty,
                addr_offset(addr.clone(), (i as u32) * stride),
                v_id.clone(),
            ));
        }
    } else {
        let (bind_i, idx) = cx.temp(jsast::num(0));
        out.push(bind_i);
        let elem_addr = if stride == 1 {
            jsast::binary(BinOp::Add, addr, idx.clone())
        } else {
            jsast::binary(
                BinOp::Add,
                addr,
                jsast::binary(BinOp::Mul, idx.clone(), jsast::num(stride as f64)),
            )
        };
        let mut body = cx.store_linear(elem_ty, elem_addr, v_id);
        body.push(jsast::assign_stmt(
            idx.clone(),
            jsast::binary(BinOp::Add, idx.clone(), jsast::num(1)),
        ));
        out.push(jsast::while_(jsast::binary(BinOp::Lt, idx, jsast::num(count as f64)), body));
    }
    out
}

fn operand_ty(cx: &LowerCx<'_>, op: &IrOperand) -> Option<TypeId> {
    match op {
        IrOperand::Copy(p) | IrOperand::Move(p) => Some(super::cfg::place_ty(cx, p)),
        IrOperand::Const(IrConst::StaticRef { ty, .. } | IrConst::RawAlloc { ty, .. }) => Some(*ty),
        _ => None,
    }
}
