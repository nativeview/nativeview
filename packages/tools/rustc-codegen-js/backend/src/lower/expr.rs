//! Rvalues of the link-time hybrid lowerer: operators and discriminants.

use crate::ir::body::*;
use crate::ir::types::{EnumByteLayout, EnumJsRepr, Int, ScalarKind, Tagged};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};
use crate::numeric;
use crate::value::{tag_key, use_int_tags};

use super::LowerCx;
use super::aggregate::{fill_linear_repeat, lower_aggregate};
use super::cast::lower_cast;
use super::mem::{addr_offset, is_linear_aggregate, load_discriminant};
use super::operand::{lower_operand, peel_scalar_kind, ptr_pointee};
use super::place::{ResolvedPlace, addr_of_place, read_place, resolve_place};

pub(super) fn lower_rvalue(cx: &LowerCx<'_>, rv: &IrRvalue) -> (Vec<Stmt>, Expr) {
    match rv {
        IrRvalue::Use(op) => lower_operand(cx, op),
        IrRvalue::CopyForDeref(place) | IrRvalue::Reborrow { place } => read_place(cx, place),
        IrRvalue::Ref { place, .. } => addr_of_place(cx, place, false),
        IrRvalue::RawPtr { place, .. } => addr_of_place(cx, place, true),
        IrRvalue::Discriminant { place, ty } => {
            let Some(info) = cx.types.get(*ty) else { return (Vec::new(), jsast::num(0)) };
            if let TypeKind::Enum { js_repr: EnumJsRepr::Number, .. } = &info.kind {
                // It is its own discriminant.
                return read_place(cx, place);
            }
            let (pre, resolved, _) = resolve_place(cx, place);
            (pre, info.kind.tagged().map_or(jsast::num(0), |of| discriminant(cx, of, resolved)))
        }
        IrRvalue::UnaryOp { op, operand, ty } => {
            let (pre, val) = lower_operand(cx, operand);
            if *op != IrUnOp::PtrMetadata {
                let expr = peel_scalar_kind(cx.types, *ty)
                    .and_then(|kind| numeric::unary(*op, kind, val))
                    .unwrap_or_else(|| cx.zombie(format!("`{op:?}` of something else than a scalar")));
                return (pre, expr);
            }
            let expr = match ptr_pointee(cx.types, *ty)
                .and_then(|p| cx.types.get(super::cast::peel_transparent(cx.types, p)))
                .map(|i| &i.kind)
            {
                Some(TypeKind::Str) => jsast::rt_call("str_len", vec![val]),
                Some(TypeKind::Slice(_)) => jsast::member(val, "len"),
                Some(TypeKind::DynTrait | TypeKind::Struct { unsized_tail: Some(_), .. }) => {
                    jsast::member(val, "meta")
                }
                _ => jsast::undefined(),
            };
            (pre, expr)
        }
        IrRvalue::BinaryOp { op, lhs, rhs, lhs_ty, rhs_ty, res_ty } => {
            let (mut pre, l) = lower_operand(cx, lhs);
            let (mut p2, r) = lower_operand(cx, rhs);
            pre.append(&mut p2);
            let (more, expr) = lower_binop(cx, *op, (*lhs_ty, *rhs_ty, *res_ty), l, r);
            pre.extend(more);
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
            } else if let Some(copy) = cx.copy_fn(*elem_ty) {
                let (mut pre, val) = lower_operand(cx, operand);
                let (bind, val) = cx.temp(val);
                pre.push(bind);
                let array = jsast::object_of(vec![("length", jsast::num(*count as f64))]);
                let element = jsast::arrow(vec![], jsast::call(copy, vec![val]));
                (pre, jsast::method_call(jsast::id("Array"), "from", vec![array, element]))
            } else {
                let (pre, val) = lower_operand(cx, operand);
                let array = jsast::call(jsast::id("Array"), vec![jsast::num(*count as f64)]);
                (pre, jsast::method_call(array, "fill", vec![val]))
            }
        }
        IrRvalue::Unsupported(msg) => (Vec::new(), cx.zombie(msg.clone())),
    }
}

/// The discriminant of the enum or coroutine at `place`, as an integer of its own type.
fn discriminant(cx: &LowerCx<'_>, of: Tagged<'_>, place: ResolvedPlace) -> Expr {
    let known = match of.byte_layout {
        EnumByteLayout::Empty => Some(0),
        EnumByteLayout::Single { variant } => {
            Some(of.variants.get(*variant as usize).map_or(0, |variant| variant.discr))
        }
        _ => None,
    };
    if let Some(known) = known {
        return of.discr.literal(known);
    }
    match place {
        ResolvedPlace::Linear { addr, .. } => load_discriminant(of, addr),
        ResolvedPlace::JsVar { expr, .. } => js_discriminant(of, expr),
        ResolvedPlace::DualSlotPtr { ptr, ty } => {
            js_discriminant(of, super::place::dual_slot_read(cx, ptr, ty))
        }
        ResolvedPlace::DualEnumPtr { ptr, .. } => {
            let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
            let lin = load_discriminant(of, ptr.clone());
            let slot = jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr, "off"));
            jsast::cond(is_num, lin, js_discriminant(of, slot))
        }
        ResolvedPlace::DualScalarPtr { .. } | ResolvedPlace::DualPtr { .. } => {
            cx.zombie("the discriminant of a scalar".to_owned())
        }
    }
}

/// The discriminant of an enum or coroutine that is a JavaScript value.
fn js_discriminant(of: Tagged<'_>, value: Expr) -> Expr {
    let tag = match of.js_repr {
        EnumJsRepr::Number => return value,
        EnumJsRepr::State => return jsast::member(value, tag_key()),
        EnumJsRepr::Tag { fieldless: true } => value,
        EnumJsRepr::Tag { fieldless: false } => jsast::member(value, tag_key()),
    };
    let literals = of.variants.iter().map(|variant| of.discr.literal(variant.discr));
    let table = if !use_int_tags() {
        let names = of.variants.iter().map(|variant| variant.name.clone());
        jsast::object(names.zip(literals).collect())
    } else if !of.discr.is_wide() && crate::ptr::is_indexed(of.variants) {
        return tag;
    } else {
        jsast::array(literals.collect())
    };
    jsast::index(table, tag)
}

fn lower_binop(
    cx: &LowerCx<'_>,
    op: IrBinOp,
    (lhs_ty, rhs_ty, res_ty): (TypeId, TypeId, TypeId),
    l: Expr,
    r: Expr,
) -> (Vec<Stmt>, Expr) {
    let expr = match (cx.types.get(lhs_ty).map(|i| &i.kind), op) {
        (Some(TypeKind::Ptr { pointee, .. }), IrBinOp::Offset) => {
            let stride = cx.type_size(*pointee);
            if !cx.byte_set.contains(*pointee) {
                jsast::rt_call("offset", vec![l, r, jsast::num(f64::from(stride))])
            } else if stride == 0 {
                jsast::u32_wrap(l)
            } else {
                let delta = if stride == 1 {
                    r
                } else {
                    jsast::binary(BinOp::Mul, r, jsast::num(f64::from(stride)))
                };
                jsast::u32_wrap(jsast::binary(BinOp::Add, l, delta))
            }
        }
        (Some(TypeKind::Ptr { pointee, .. }), _)
            if cx.type_size(lhs_ty) != 4 || !cx.byte_set.contains(*pointee) =>
        {
            compare_pointers(cx, op, *pointee, l, r)
        }
        // The address of something in linear memory.
        (Some(TypeKind::Ptr { .. }), _) => {
            let address = ScalarKind::Int(Int::U32);
            numeric::binary(op, address, l, r, address)
                .unwrap_or_else(|| cx.zombie(format!("`{op:?}` of pointers")))
        }
        (_, IrBinOp::AddWithOverflow | IrBinOp::SubWithOverflow | IrBinOp::MulWithOverflow) => {
            let exact = jsast::id(cx.fresh_temp_name());
            let parts = peel_scalar_kind(cx.types, lhs_ty)
                .and_then(ScalarKind::int)
                .and_then(|int| numeric::overflowing(op, int, l, r, exact));
            let Some(parts) = parts else {
                return (Vec::new(), cx.zombie(format!("`{op:?}` of something else than integers")));
            };
            let mut pre = vec![jsast::expr_stmt(parts.exact)];
            let (more, pair) = lower_pair(cx, res_ty, [parts.wrapped, parts.overflowed]);
            pre.extend(more);
            return (pre, pair);
        }
        _ => peel_scalar_kind(cx.types, lhs_ty)
            .zip(peel_scalar_kind(cx.types, rhs_ty))
            .and_then(|(kind, amount)| numeric::binary(op, kind, l, r, amount))
            .unwrap_or_else(|| cx.zombie(format!("`{op:?}` of something else than scalars"))),
    };
    (Vec::new(), expr)
}

/// The relation `op` between two pointers that are not bare addresses.
fn compare_pointers(cx: &LowerCx<'_>, op: IrBinOp, pointee: TypeId, l: Expr, r: Expr) -> Expr {
    let is_equal = |l, r| jsast::rt_call("ptr_eq", vec![l, r]);
    let size = jsast::num(f64::from(cx.type_size(pointee)));
    let compare = |l, r| jsast::rt_call("ptr_cmp", vec![l, r, size]);
    let js_op = match op {
        IrBinOp::Eq => return is_equal(l, r),
        IrBinOp::Ne => return jsast::not(is_equal(l, r)),
        IrBinOp::Cmp => return compare(l, r),
        IrBinOp::Lt => BinOp::Lt,
        IrBinOp::Le => BinOp::Le,
        IrBinOp::Gt => BinOp::Gt,
        IrBinOp::Ge => BinOp::Ge,
        _ => return cx.zombie(format!("`{op:?}` of pointers")),
    };
    jsast::binary(js_op, compare(l, r), jsast::num(0))
}

/// The value of the pair type `ty` with these two fields.
pub(super) fn lower_pair(cx: &LowerCx<'_>, ty: TypeId, parts: [Expr; 2]) -> (Vec<Stmt>, Expr) {
    let Some(TypeKind::Tuple { fields }) = cx.types.get(ty).map(|i| &i.kind) else {
        return (Vec::new(), jsast::array(parts.into()));
    };
    if !is_linear_aggregate(cx.types, cx.byte_set, ty) {
        return (Vec::new(), jsast::array(parts.into()));
    }
    let size = jsast::num(f64::from(cx.type_size(ty).max(1)));
    let align = jsast::num(f64::from(cx.type_align(ty).max(1)));
    let (bind, addr) = cx.temp(jsast::rt_call("sp_alloc", vec![size, align]));
    let mut pre = vec![bind];
    for (field, part) in fields.iter().zip(parts) {
        pre.extend(cx.store_linear(field.ty, addr_offset(addr.clone(), field.offset), part));
    }
    (pre, addr)
}
