//! Rvalue, aggregate, cast, transmute, and binary-op lowering for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::types::{EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt, UnOp};

use super::LowerCx;
use super::aggregate::{fill_linear_repeat, lower_aggregate};
use super::cast::lower_cast;
use super::mem::{addr_offset, is_linear_aggregate, load_discriminant};
use super::operand::{lower_operand, mask_int, ptr_pointee};
use super::place::{ResolvedPlace, addr_of_place, read_place, resolve_place};

pub(super) fn lower_rvalue(cx: &LowerCx<'_>, rv: &IrRvalue) -> (Vec<Stmt>, Expr) {
    match rv {
        IrRvalue::Use(op) => lower_operand(cx, op),
        IrRvalue::CopyForDeref(place) | IrRvalue::Reborrow { place } => read_place(cx, place),
        IrRvalue::Ref { place, .. } => addr_of_place(cx, place, false),
        IrRvalue::RawPtr { place, .. } => addr_of_place(cx, place, true),
        IrRvalue::Discriminant { place, ty } => {
            let (pre, resolved, _) = resolve_place(cx, place);
            let Some(info) = cx.types.get(*ty) else { return (pre, jsast::num(0)) };
            let expr = match resolved {
                ResolvedPlace::Linear { addr, .. } => load_discriminant(info, addr),
                ResolvedPlace::DualScalarPtr { .. } => jsast::num(0),
                ResolvedPlace::JsVar { expr, .. } | ResolvedPlace::DualSlotPtr { ptr: expr, .. }
                    if matches!(
                        info.kind,
                        TypeKind::Enum {
                            byte_layout: crate::ir::types::EnumByteLayout::Single { .. }
                                | crate::ir::types::EnumByteLayout::Empty,
                            ..
                        }
                    ) =>
                {
                    let _ = expr;
                    match &info.kind {
                        TypeKind::Enum {
                            byte_layout: crate::ir::types::EnumByteLayout::Single { variant },
                            ..
                        } => jsast::num(*variant as f64),
                        _ => jsast::num(0),
                    }
                }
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
                    TypeKind::Coroutine { .. } => jsast::member(expr, "TAG"),
                    _ => jsast::num(0),
                },
                ResolvedPlace::DualSlotPtr { ptr, .. } => {
                    let expr = super::place::dual_slot_read(ptr);
                    match &info.kind {
                        TypeKind::Enum { js_repr: EnumJsRepr::Number, .. } => expr,
                        TypeKind::Enum {
                            js_repr: EnumJsRepr::Tag { fieldless },
                            byte_layout,
                            variants,
                        } => {
                            let tag_expr =
                                if *fieldless { expr } else { jsast::member(expr, "TAG") };
                            let entries: Vec<(String, Expr)> = variants
                                .iter()
                                .enumerate()
                                .map(|(v_idx, v)| {
                                    let discr = match byte_layout {
                                        crate::ir::types::EnumByteLayout::Direct {
                                            discriminants,
                                            ..
                                        } => discriminants
                                            .iter()
                                            .find(|(i, _)| *i == v_idx as u32)
                                            .map(|(_, d)| *d)
                                            .unwrap_or(v_idx as u128),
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
                        TypeKind::Coroutine { .. } => jsast::member(expr, "TAG"),
                        _ => jsast::num(0),
                    }
                }
                ResolvedPlace::DualEnumPtr { ptr, .. } => {
                    let is_num =
                        jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
                    let lin = load_discriminant(info, ptr.clone());
                    let slot_expr = jsast::index(
                        jsast::member(ptr.clone(), "buf"),
                        jsast::member(ptr, "off"),
                    );
                    let js_discr = match &info.kind {
                        TypeKind::Enum {
                            js_repr: EnumJsRepr::Tag { fieldless },
                            byte_layout,
                            variants,
                        } => {
                            let tag_expr = if *fieldless {
                                slot_expr
                            } else {
                                jsast::member(slot_expr, "TAG")
                            };
                            let entries: Vec<(String, Expr)> = variants
                                .iter()
                                .enumerate()
                                .map(|(v_idx, v)| {
                                    let discr = match byte_layout {
                                        crate::ir::types::EnumByteLayout::Direct {
                                            discriminants,
                                            ..
                                        } => discriminants
                                            .iter()
                                            .find(|(i, _)| *i == v_idx as u32)
                                            .map(|(_, d)| *d)
                                            .unwrap_or(v_idx as u128),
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
                    };
                    jsast::cond(is_num, lin, js_discr)
                }
                ResolvedPlace::DualPtr { .. } => jsast::num(0),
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
                IrUnOp::PtrMetadata => match ptr_pointee(cx.types, *ty)
                    .and_then(|p| cx.types.get(p))
                    .map(|i| &i.kind)
                {
                    Some(TypeKind::Str) => jsast::rt_call("str_len", vec![val]),
                    Some(TypeKind::Slice(_)) => jsast::member(val, "len"),
                    Some(TypeKind::DynTrait | TypeKind::Struct { unsized_tail: Some(_), .. }) => {
                        jsast::member(val, "meta")
                    }
                    _ => jsast::undefined(),
                },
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
            if cx.byte_set.contains(*elem_ty) {
                let stride = cx.type_size(*elem_ty).max(1);
                let total = (stride as u64) * (*count);
                let align = cx.type_align(*elem_ty);
                let (bind_a, arr_addr) = cx.temp(jsast::rt_call(
                    "sp_alloc",
                    vec![jsast::num(total as f64), jsast::num(align as f64)],
                ));
                let mut pre = vec![bind_a];
                pre.extend(fill_linear_repeat(cx, arr_addr.clone(), operand, *elem_ty, *count));
                (pre, arr_addr)
            } else if cx.types.get(*elem_ty).is_some_and(|i| i.is_indirect_js) {
                let (mut pre, val) = lower_operand(cx, operand);
                let (bind_v, v_id) = cx.temp(val);
                pre.push(bind_v);
                let expr = jsast::method_call(
                    jsast::id("Array"),
                    "from",
                    vec![
                        jsast::object_of(vec![("length", jsast::num(*count as f64))]),
                        jsast::arrow(vec![], jsast::rt_call("shallow_copy", vec![v_id])),
                    ],
                );
                (pre, expr)
            } else {
                let (pre, val) = lower_operand(cx, operand);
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
            let stride = pointee.map_or(1, |p| cx.type_size(p));
            jsast::rt_call("offset", vec![l, r, jsast::num(stride as f64)])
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
        IrBinOp::BitAnd | IrBinOp::BitOr | IrBinOp::BitXor => {
            let js_op = match op {
                IrBinOp::BitAnd => BinOp::BitAnd,
                IrBinOp::BitOr => BinOp::BitOr,
                _ => BinOp::BitXor,
            };
            let raw = jsast::binary(js_op, l, r);
            if matches!(cx.types.get(res_ty).map(|i| &i.kind), Some(TypeKind::Scalar(ScalarKind::Bool)))
            {
                jsast::binary(BinOp::StrictNe, raw, jsast::num(0))
            } else {
                mask_int(cx.types, res_ty, raw)
            }
        }
        IrBinOp::Shl | IrBinOp::ShlUnchecked => {
            if let Some(TypeKind::Scalar(ScalarKind::Int { bits, .. })) =
                cx.types.get(lhs_ty).map(|i| &i.kind)
                && *bits > 32
            {
                let shift = jsast::binary(
                    BinOp::BitAnd,
                    jsast::call(jsast::id("BigInt"), vec![r]),
                    jsast::bigint(u32::from(*bits - 1)),
                );
                return mask_int(cx.types, res_ty, jsast::binary(BinOp::Shl, l, shift));
            }
            mask_int(cx.types, res_ty, jsast::binary(BinOp::Shl, l, r))
        }
        IrBinOp::Shr | IrBinOp::ShrUnchecked => {
            if let Some(TypeKind::Scalar(ScalarKind::Int { bits, .. })) =
                cx.types.get(lhs_ty).map(|i| &i.kind)
                && *bits > 32
            {
                let shift = jsast::binary(
                    BinOp::BitAnd,
                    jsast::call(jsast::id("BigInt"), vec![r]),
                    jsast::bigint(u32::from(*bits - 1)),
                );
                return mask_int(cx.types, res_ty, jsast::binary(BinOp::Shr, l, shift));
            }
            let signed = matches!(
                cx.types.get(lhs_ty).map(|i| &i.kind),
                Some(TypeKind::Scalar(ScalarKind::Int { signed: true, .. }))
            );
            let op = if signed { BinOp::Shr } else { BinOp::UShr };
            mask_int(cx.types, res_ty, jsast::binary(op, l, r))
        }
        IrBinOp::Eq | IrBinOp::Ne | IrBinOp::Lt | IrBinOp::Le | IrBinOp::Gt | IrBinOp::Ge | IrBinOp::Cmp => {
            if let Some(TypeKind::Ptr { pointee, .. }) = cx.types.get(lhs_ty).map(|i| &i.kind)
                && !(cx.type_size(lhs_ty) == 4 && cx.byte_set.contains(*pointee))
            {
                let elem_sz = cx.type_size(*pointee) as f64;
                return match op {
                    IrBinOp::Eq => jsast::rt_call("ptr_eq", vec![l, r]),
                    IrBinOp::Ne => {
                        jsast::unary(UnOp::Not, jsast::rt_call("ptr_eq", vec![l, r]))
                    }
                    IrBinOp::Cmp => jsast::rt_call("ptr_cmp", vec![l, r, jsast::num(elem_sz)]),
                    _ => {
                        let cmp = jsast::rt_call("ptr_cmp", vec![l, r, jsast::num(elem_sz)]);
                        let js_op = match op {
                            IrBinOp::Lt => BinOp::Lt,
                            IrBinOp::Le => BinOp::Le,
                            IrBinOp::Gt => BinOp::Gt,
                            _ => BinOp::Ge,
                        };
                        jsast::binary(js_op, cmp, jsast::num(0))
                    }
                };
            }
            match op {
                IrBinOp::Eq => jsast::binary(BinOp::StrictEq, l, r),
                IrBinOp::Ne => jsast::binary(BinOp::StrictNe, l, r),
                IrBinOp::Lt => jsast::binary(BinOp::Lt, l, r),
                IrBinOp::Le => jsast::binary(BinOp::Le, l, r),
                IrBinOp::Gt => jsast::binary(BinOp::Gt, l, r),
                IrBinOp::Ge => jsast::binary(BinOp::Ge, l, r),
                _ => jsast::cond(
                    jsast::binary(BinOp::Lt, l.clone(), r.clone()),
                    jsast::num(-1),
                    jsast::cond(jsast::binary(BinOp::Gt, l, r), jsast::num(1), jsast::num(0)),
                ),
            }
        }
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
            if is_linear_aggregate(cx.types, cx.byte_set, res_ty)
                && let Some(TypeKind::Tuple { fields }) = cx.types.get(res_ty).map(|i| &i.kind)
                && fields.len() == 2
            {
                let size = cx.type_size(res_ty).max(1);
                let align = cx.type_align(res_ty).max(1);
                let p = jsast::id("$p");
                let mut seq = Vec::new();
                for (f, val) in fields.iter().zip([wrapped, overflow]) {
                    for s in cx.store_linear(f.ty, addr_offset(p.clone(), f.offset), val) {
                        if let Stmt::Expr(e) = s {
                            seq.push(e);
                        }
                    }
                }
                seq.push(p);
                let alloc = jsast::rt_call(
                    "sp_alloc",
                    vec![jsast::num(size as f64), jsast::num(align as f64)],
                );
                return jsast::call(
                    jsast::arrow(vec!["$w".to_owned(), "$p".to_owned()], jsast::seq(seq)),
                    vec![exact, alloc],
                );
            }
            jsast::call(
                jsast::arrow(vec!["$w".to_owned()], jsast::array(vec![wrapped, overflow])),
                vec![exact],
            )
        }
    }
}
