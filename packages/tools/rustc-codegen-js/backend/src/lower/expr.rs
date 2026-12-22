//! Rvalue, aggregate, cast, transmute, and binary-op lowering for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::types::{EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt, UnOp};

use super::LowerCx;
use super::mem::{
    addr_offset, is_linear_aggregate, load_discriminant, load_linear, store_discriminant,
    store_linear,
};
use super::place::{
    ResolvedPlace, addr_of_place, is_transparent, lower_operand, mask_int, ptr_pointee,
    read_place, resolve_place, transparent_idx,
};

pub(super) fn lower_rvalue(cx: &LowerCx<'_>, rv: &IrRvalue) -> (Vec<Stmt>, Expr) {
    match rv {
        IrRvalue::Use(op) => lower_operand(cx, op),
        IrRvalue::CopyForDeref(place) | IrRvalue::Reborrow { place } => read_place(cx, place),
        IrRvalue::Ref { place, .. } => addr_of_place(cx, place, false),
        IrRvalue::RawPtr { place, .. } => addr_of_place(cx, place, true),
        IrRvalue::Discriminant { place, ty } => {
            let (pre, resolved) = resolve_place(cx, place);
            let Some(info) = cx.types.get(*ty) else { return (pre, jsast::num(0)) };
            let expr = match resolved {
                ResolvedPlace::Linear { addr, .. } => load_discriminant(info, addr),
                ResolvedPlace::DualScalarPtr { .. } => jsast::num(0),
                ResolvedPlace::JsVar { expr, .. } => match &info.kind {
                    TypeKind::Enum { js_repr: EnumJsRepr::Number, .. } => expr,
                    TypeKind::Enum { js_repr: EnumJsRepr::Tag { fieldless }, byte_layout, variants } => {
                        let tag_expr = if *fieldless { expr } else { jsast::member(expr, "TAG") };
                        let entries: Vec<(String, Expr)> = variants
                            .iter()
                            .enumerate()
                            .map(|(v_idx, v)| {
                                let discr = match byte_layout {
                                    crate::ir::types::EnumByteLayout::Direct {
                                        discriminants,
                                        ..
                                    } => {
                                        discriminants
                                            .iter()
                                            .find(|(i, _)| *i == v_idx as u32)
                                            .map(|(_, d)| *d)
                                            .unwrap_or(v_idx as u128)
                                    }
                                    _ => v_idx as u128,
                                };
                                let lit = if discr > u32::MAX as u128 {
                                    jsast::bigint(discr)
                                } else {
                                    jsast::num(discr as f64)
                                };
                                (v.name.clone(), lit)
                            })
                            .collect();
                        jsast::index(jsast::object(entries), tag_expr)
                    }
                    _ => jsast::num(0),
                },
            };
            (pre, expr)
        }
        IrRvalue::UnaryOp { op, operand, ty } => {
            let (pre, val) = lower_operand(cx, operand);
            let expr = match op {
                IrUnOp::Not => {
                    if matches!(
                        cx.types.get(*ty).map(|i| &i.kind),
                        Some(TypeKind::Scalar(ScalarKind::Bool))
                    ) {
                        jsast::unary(UnOp::Not, val)
                    } else {
                        mask_int(cx.types, *ty, jsast::unary(UnOp::BitNot, val))
                    }
                }
                IrUnOp::Neg => mask_int(cx.types, *ty, jsast::unary(UnOp::Neg, val)),
                IrUnOp::PtrMetadata => jsast::member(val, "len"),
            };
            (pre, expr)
        }
        IrRvalue::BinaryOp { op, lhs, rhs, lhs_ty, res_ty, .. } => {
            let (mut pre, l) = lower_operand(cx, lhs);
            let (mut p2, r) = lower_operand(cx, rhs);
            pre.append(&mut p2);
            let expr = lower_binop(cx, *op, *lhs_ty, *res_ty, l, r);
            (pre, expr)
        }
        IrRvalue::Cast { kind, operand, from_ty, to_ty } => {
            let (mut pre, val) = lower_operand(cx, operand);
            let (mut p2, expr) = lower_cast(cx, kind, *from_ty, *to_ty, val);
            pre.append(&mut p2);
            (pre, expr)
        }
        IrRvalue::Aggregate { kind, operands, ty } => lower_aggregate(cx, kind, operands, *ty),
        IrRvalue::Repeat { operand, elem_ty, count } => {
            let (mut pre, val) = lower_operand(cx, operand);
            if cx.byte_set.contains(*elem_ty) {
                let stride = cx.type_size(*elem_ty).max(1);
                let total = (stride as u64) * (*count);
                let align = cx.type_align(*elem_ty);
                let (bind_a, arr_addr) = cx.temp(jsast::rt_call(
                    "sp_alloc",
                    vec![jsast::num(total as f64), jsast::num(align as f64)],
                ));
                pre.push(bind_a);
                let (bind_v, v_id) = cx.temp(val);
                pre.push(bind_v);
                for i in 0..*count {
                    pre.extend(store_linear(
                        cx.types,
                        cx.byte_set,
                        *elem_ty,
                        addr_offset(arr_addr.clone(), (i as u32) * stride),
                        v_id.clone(),
                    ));
                }
                (pre, arr_addr)
            } else {
                let expr = jsast::method_call(
                    jsast::new(jsast::id("Array"), vec![jsast::num(*count as f64)]),
                    "fill",
                    vec![val],
                );
                (pre, expr)
            }
        }
        IrRvalue::Unsupported(msg) => (Vec::new(), cx.zombie(msg.clone())),
    }
}

fn lower_aggregate(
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
        if let Some(info) = cx.types.get(ty) {
            match (&info.kind, kind) {
                (TypeKind::Array { elem, .. }, _) => {
                    let stride = cx.type_size(*elem);
                    for (i, v) in vals.into_iter().enumerate() {
                        pre.extend(store_linear(
                            cx.types,
                            cx.byte_set,
                            *elem,
                            addr_offset(addr.clone(), (i as u32) * stride),
                            v,
                        ));
                    }
                }
                (TypeKind::Struct { fields, .. } | TypeKind::Tuple { fields }, _) => {
                    for (f, v) in fields.iter().zip(vals) {
                        pre.extend(store_linear(
                            cx.types,
                            cx.byte_set,
                            f.ty,
                            addr_offset(addr.clone(), f.offset),
                            v,
                        ));
                    }
                }
                (TypeKind::Union { fields, .. }, IrAggregateKind::Union { active_field }) => {
                    if let (Some(f), Some(v)) =
                        (fields.get(*active_field as usize), vals.into_iter().next())
                    {
                        pre.extend(store_linear(cx.types, cx.byte_set, f.ty, addr.clone(), v));
                    }
                }
                (TypeKind::Enum { variants, .. }, IrAggregateKind::Enum { variant }) => {
                    if let Some(tag_stmt) = store_discriminant(info, addr.clone(), *variant) {
                        pre.push(tag_stmt);
                    }
                    if let Some(vinfo) = variants.get(*variant as usize) {
                        for (f, v) in vinfo.fields.iter().zip(vals) {
                            pre.extend(store_linear(
                                cx.types,
                                cx.byte_set,
                                f.ty,
                                addr_offset(addr.clone(), f.offset),
                                v,
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        return (pre, addr);
    }

    if is_transparent(cx.types, ty) {
        let idx = transparent_idx(cx.types, ty).unwrap_or(0);
        let expr = vals.into_iter().nth(idx).unwrap_or_else(jsast::undefined);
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
            if let Some(pointee) = ptr_pointee(cx.types, ty)
                && let Some(TypeKind::Slice(elem)) = cx.types.get(pointee).map(|i| &i.kind)
            {
                if cx.byte_set.contains(*elem) {
                    return (
                        pre,
                        jsast::object_of(vec![
                            ("buf", jsast::member(jsast::id("__rt"), "U8")),
                            ("off", ptr),
                            ("len", meta),
                        ]),
                    );
                }
                let (bind, p_id) = cx.temp(ptr);
                pre.push(bind);
                return (
                    pre,
                    jsast::object_of(vec![
                        ("buf", jsast::member(p_id.clone(), "buf")),
                        ("off", jsast::member(p_id, "off")),
                        ("len", meta),
                    ]),
                );
            }
            jsast::object_of(vec![("ptr", ptr), ("meta", meta)])
        }
        IrAggregateKind::Struct => {
            let entries = match cx.types.get(ty).map(|i| &i.kind) {
                Some(TypeKind::Struct { fields, .. }) => {
                    fields.iter().zip(vals).map(|(f, v)| (f.name.clone(), v)).collect()
                }
                _ => Vec::new(),
            };
            jsast::object(entries)
        }
        IrAggregateKind::Enum { variant } => match cx.types.get(ty).map(|i| &i.kind) {
            Some(TypeKind::Enum { js_repr: EnumJsRepr::Number, .. }) => jsast::num(*variant as f64),
            Some(TypeKind::Enum { js_repr: EnumJsRepr::Tag { fieldless: true }, variants, .. }) => {
                let name = variants.get(*variant as usize).map_or("", |v| v.name.as_str());
                jsast::string(name)
            }
            Some(TypeKind::Enum { variants, .. }) => {
                let mut entries = Vec::new();
                if let Some(v) = variants.get(*variant as usize) {
                    entries.push(("TAG".to_owned(), jsast::string(v.name.clone())));
                    for (f, val) in v.fields.iter().zip(vals) {
                        entries.push((f.name.clone(), val));
                    }
                }
                jsast::object(entries)
            }
            _ => jsast::object(Vec::new()),
        },
        IrAggregateKind::Union { active_field } => {
            let name = match cx.types.get(ty).map(|i| &i.kind) {
                Some(TypeKind::Union { fields, .. }) => fields
                    .get(*active_field as usize)
                    .map_or_else(|| format!("_{active_field}"), |f| f.name.clone()),
                _ => format!("_{active_field}"),
            };
            let v = vals.into_iter().next().unwrap_or_else(jsast::undefined);
            jsast::object(vec![(name, v)])
        }
        IrAggregateKind::Coroutine => jsast::object(Vec::new()),
    };
    (pre, expr)
}

fn lower_cast(
    cx: &LowerCx<'_>,
    kind: &IrCastKind,
    from_ty: TypeId,
    to_ty: TypeId,
    val: Expr,
) -> (Vec<Stmt>, Expr) {
    match kind {
        IrCastKind::Transmute => lower_transmute(cx, from_ty, to_ty, val),
        IrCastKind::PtrToPtr | IrCastKind::MutToConstPointer | IrCastKind::FnPtrToPtr => {
            let from_p = ptr_pointee(cx.types, from_ty);
            let to_p = ptr_pointee(cx.types, to_ty);
            if to_p.is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Str))) {
                let (bind, s) = cx.temp(val);
                return (
                    vec![bind],
                    jsast::rt_call(
                        "bytes_str",
                        vec![
                            jsast::member(s.clone(), "buf"),
                            jsast::member(s.clone(), "off"),
                            jsast::member(s, "len"),
                        ],
                    ),
                );
            }
            // Wide-to-thin pointer cast (`*const [T] as *const T`, `*const dyn Tr as *const ()`):
            // extract the thin data pointer before any representation conversion.
            let val = if cx.type_size(from_ty) == 8 && cx.type_size(to_ty) == 4 {
                match from_p.and_then(|p| cx.types.get(p)).map(|i| &i.kind) {
                    Some(TypeKind::Slice(_)) => jsast::member(val, "off"),
                    Some(TypeKind::DynTrait) => jsast::member(val, "ptr"),
                    _ => val,
                }
            } else {
                val
            };
            match (from_p, to_p) {
                (Some(fp), Some(tp)) if cx.byte_set.contains(fp) && cx.byte_set.contains(tp) => {
                    (Vec::new(), val)
                }
                (Some(fp), Some(tp)) if !cx.byte_set.contains(fp) && cx.byte_set.contains(tp) => {
                    let align = cx.type_align(tp);
                    (Vec::new(), jsast::rt_call("to_linear", vec![val, jsast::num(align as f64)]))
                }
                (Some(fp), Some(tp)) if cx.byte_set.contains(fp) && !cx.byte_set.contains(tp) => {
                    if matches!(cx.types.get(tp).map(|i| &i.kind), Some(TypeKind::Scalar(_))) {
                        (Vec::new(), val)
                    } else {
                        (Vec::new(), jsast::rt_call("from_handle", vec![val]))
                    }
                }
                _ => (Vec::new(), val),
            }
        }
        IrCastKind::PointerExposeProvenance => {
            let from_p = ptr_pointee(cx.types, from_ty);
            if from_p.is_some_and(|p| cx.byte_set.contains(p)) {
                (Vec::new(), jsast::binary(BinOp::UShr, val, jsast::num(0)))
            } else {
                let sz = from_p.map_or(1, |p| cx.type_size(p).max(1));
                (Vec::new(), jsast::rt_call("addr", vec![val, jsast::num(sz as f64)]))
            }
        }
        IrCastKind::PointerWithExposedProvenance => {
            (Vec::new(), jsast::binary(BinOp::UShr, val, jsast::num(0)))
        }
        IrCastKind::IntToInt => (Vec::new(), mask_int(cx.types, to_ty, val)),
        IrCastKind::IntToFloat | IrCastKind::FloatToFloat => (Vec::new(), val),
        IrCastKind::FloatToInt => (Vec::new(), jsast::binary(BinOp::BitOr, val, jsast::num(0))),
        IrCastKind::ReifyFnPointer(name) | IrCastKind::ClosureFnPointer(name) => {
            (Vec::new(), jsast::id(name.as_str()))
        }
        IrCastKind::ArrayToPointer => (Vec::new(), val),
        IrCastKind::Unsize { vtable } => {
            if let Some(vt) = vtable {
                (Vec::new(), jsast::object_of(vec![("ptr", val), ("meta", jsast::id(vt.as_str()))]))
            } else if let Some(from_p) = ptr_pointee(cx.types, from_ty)
                && let Some(TypeKind::Array { elem, len }) = cx.types.get(from_p).map(|i| &i.kind)
            {
                if cx.byte_set.contains(from_p) && cx.type_size(*elem) == 1 {
                    (
                        Vec::new(),
                        jsast::object_of(vec![
                            ("buf", jsast::member(jsast::id("__rt"), "U8")),
                            ("off", val),
                            ("len", jsast::num(*len as f64)),
                        ]),
                    )
                } else {
                    (
                        Vec::new(),
                        jsast::object_of(vec![
                            ("buf", val),
                            ("off", jsast::num(0)),
                            ("len", jsast::num(*len as f64)),
                        ]),
                    )
                }
            } else {
                (Vec::new(), val)
            }
        }
        IrCastKind::Unsupported(msg) => (Vec::new(), cx.zombie(msg.clone())),
    }
}

/// Byte-faithful `transmute::<from_ty, to_ty>` when either side is in `ByteSet`.
pub(super) fn lower_transmute(
    cx: &LowerCx<'_>,
    from_ty: TypeId,
    to_ty: TypeId,
    val: Expr,
) -> (Vec<Stmt>, Expr) {
    if from_ty == to_ty {
        return (Vec::new(), val);
    }
    if ptr_pointee(cx.types, to_ty)
        .is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Str)))
    {
        let (bind, s) = cx.temp(val);
        return (
            vec![bind],
            jsast::rt_call(
                "bytes_str",
                vec![
                    jsast::member(s.clone(), "buf"),
                    jsast::member(s.clone(), "off"),
                    jsast::member(s, "len"),
                ],
            ),
        );
    }
    if cx.type_size(from_ty) == 4
        && cx.type_size(to_ty) == 4
        && let (Some(fp), Some(tp)) =
            (ptr_pointee(cx.types, from_ty), ptr_pointee(cx.types, to_ty))
    {
        if !cx.byte_set.contains(fp) && cx.byte_set.contains(tp) {
            let align = cx.type_align(tp);
            return (
                Vec::new(),
                jsast::rt_call("to_linear", vec![val, jsast::num(align as f64)]),
            );
        }
        if cx.byte_set.contains(fp) && cx.byte_set.contains(tp) {
            return (Vec::new(), jsast::binary(BinOp::UShr, val, jsast::num(0)));
        }
    }
    let from_agg = is_linear_aggregate(cx.types, cx.byte_set, from_ty);
    let to_agg = is_linear_aggregate(cx.types, cx.byte_set, to_ty);
    match (from_agg, to_agg) {
        (true, true) => (Vec::new(), val),
        (true, false) => (Vec::new(), load_linear(cx.types, cx.byte_set, to_ty, val)),
        (false, true) => {
            let size = cx.type_size(to_ty).max(1);
            let align = cx.type_align(to_ty);
            let (bind, addr) = cx.temp(jsast::rt_call(
                "sp_alloc",
                vec![jsast::num(size as f64), jsast::num(align as f64)],
            ));
            let mut pre = vec![bind];
            pre.extend(store_linear(cx.types, cx.byte_set, from_ty, addr.clone(), val));
            (pre, addr)
        }
        (false, false) => {
            let size = cx.type_size(from_ty).max(cx.type_size(to_ty)).max(1);
            let align = cx.type_align(from_ty).max(cx.type_align(to_ty));
            let (bind, addr) = cx.temp(jsast::rt_call(
                "sp_alloc",
                vec![jsast::num(size as f64), jsast::num(align as f64)],
            ));
            let mut pre = vec![bind];
            pre.extend(store_linear(cx.types, cx.byte_set, from_ty, addr.clone(), val));
            let loaded = load_linear(cx.types, cx.byte_set, to_ty, addr);
            (pre, loaded)
        }
    }
}

fn lower_binop(
    cx: &LowerCx<'_>,
    op: IrBinOp,
    lhs_ty: TypeId,
    res_ty: TypeId,
    l: Expr,
    r: Expr,
) -> Expr {
    match op {
        IrBinOp::Offset => {
            let pointee = ptr_pointee(cx.types, lhs_ty);
            if let Some(p) = pointee
                && cx.byte_set.contains(p)
            {
                let stride = cx.type_size(p);
                let delta = if stride <= 1 {
                    r
                } else {
                    jsast::binary(BinOp::Mul, r, jsast::num(stride as f64))
                };
                return jsast::binary(
                    BinOp::UShr,
                    jsast::binary(BinOp::Add, l, delta),
                    jsast::num(0),
                );
            }
            jsast::rt_call("offset", vec![l, r, jsast::num(1)])
        }
        IrBinOp::Add | IrBinOp::AddUnchecked => {
            mask_int(cx.types, res_ty, jsast::binary(BinOp::Add, l, r))
        }
        IrBinOp::Sub | IrBinOp::SubUnchecked => {
            mask_int(cx.types, res_ty, jsast::binary(BinOp::Sub, l, r))
        }
        IrBinOp::Mul | IrBinOp::MulUnchecked => {
            mask_int(cx.types, res_ty, jsast::binary(BinOp::Mul, l, r))
        }
        IrBinOp::Div => mask_int(cx.types, res_ty, jsast::binary(BinOp::Div, l, r)),
        IrBinOp::Rem => mask_int(cx.types, res_ty, jsast::binary(BinOp::Rem, l, r)),
        IrBinOp::BitAnd => mask_int(cx.types, res_ty, jsast::binary(BinOp::BitAnd, l, r)),
        IrBinOp::BitOr => mask_int(cx.types, res_ty, jsast::binary(BinOp::BitOr, l, r)),
        IrBinOp::BitXor => mask_int(cx.types, res_ty, jsast::binary(BinOp::BitXor, l, r)),
        IrBinOp::Shl | IrBinOp::ShlUnchecked => {
            mask_int(cx.types, res_ty, jsast::binary(BinOp::Shl, l, r))
        }
        IrBinOp::Shr | IrBinOp::ShrUnchecked => {
            let signed = matches!(
                cx.types.get(lhs_ty).map(|i| &i.kind),
                Some(TypeKind::Scalar(ScalarKind::Int { signed: true, .. }))
            );
            let op = if signed { BinOp::Shr } else { BinOp::UShr };
            mask_int(cx.types, res_ty, jsast::binary(op, l, r))
        }
        IrBinOp::Eq => jsast::binary(BinOp::StrictEq, l, r),
        IrBinOp::Ne => jsast::binary(BinOp::StrictNe, l, r),
        IrBinOp::Lt => jsast::binary(BinOp::Lt, l, r),
        IrBinOp::Le => jsast::binary(BinOp::Le, l, r),
        IrBinOp::Gt => jsast::binary(BinOp::Gt, l, r),
        IrBinOp::Ge => jsast::binary(BinOp::Ge, l, r),
        IrBinOp::Cmp => jsast::cond(
            jsast::binary(BinOp::Lt, l.clone(), r.clone()),
            jsast::num(-1),
            jsast::cond(jsast::binary(BinOp::Gt, l, r), jsast::num(1), jsast::num(0)),
        ),
        IrBinOp::AddWithOverflow | IrBinOp::SubWithOverflow | IrBinOp::MulWithOverflow => {
            let raw_op = match op {
                IrBinOp::AddWithOverflow => BinOp::Add,
                IrBinOp::SubWithOverflow => BinOp::Sub,
                _ => BinOp::Mul,
            };
            let exact = jsast::binary(raw_op, l, r);
            let w = jsast::id("$w");
            let wrapped = mask_int(cx.types, lhs_ty, w.clone());
            let overflow = jsast::binary(BinOp::StrictNe, wrapped.clone(), w);
            jsast::call(
                jsast::arrow(vec!["$w".to_owned()], jsast::array(vec![wrapped, overflow])),
                vec![exact],
            )
        }
    }
}
