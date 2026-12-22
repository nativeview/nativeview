//! Place resolution, read/write, address-of, discriminant set, operands, and constants for the
//! link-time hybrid lowerer.

use crate::classify::ByteSet;
use crate::ir::body::*;
use crate::ir::types::{EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeInfo, TypeKind, TypeTable};
use crate::item::FlatZombie;
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::mem::{addr_offset, is_linear_aggregate, load_linear, store_discriminant, store_linear};

/// A resolved place in either linear memory or the JS Object model.
pub(super) enum ResolvedPlace {
    /// Byte address in linear `ArrayBuffer` memory.
    Linear { addr: Expr, ty: TypeId },
    /// Scalar pointer that may hold either a linear address (`number`) or a JS `{ buf, off }` slot.
    DualScalarPtr { ptr: Expr, scalar: ScalarKind, ty: TypeId },
    /// Assignable JS expression (`x`, `x[0]`, `obj.field`, `p.buf[p.off]`).
    JsVar { expr: Expr, ty: TypeId },
}

pub(super) fn resolve_place(cx: &LowerCx<'_>, place: &IrPlace) -> (Vec<Stmt>, ResolvedPlace) {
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
                    ResolvedPlace::JsVar { expr, ty } => (expr, ty),
                };
                let pointee = ptr_pointee(cx.types, ptr_ty).unwrap_or(ptr_ty);
                if cx.byte_set.contains(pointee) {
                    current = ResolvedPlace::Linear { addr: ptr_expr, ty: pointee };
                } else if matches!(
                    cx.types.get(pointee).map(|i| &i.kind),
                    Some(TypeKind::Str | TypeKind::Slice(_) | TypeKind::DynTrait)
                ) {
                    current = ResolvedPlace::JsVar { expr: ptr_expr, ty: pointee };
                } else if let Some(TypeKind::Scalar(scalar)) =
                    cx.types.get(pointee).map(|i| &i.kind)
                {
                    let (bind, tmp) = cx.temp(ptr_expr);
                    pre.push(bind);
                    current =
                        ResolvedPlace::DualScalarPtr { ptr: tmp, scalar: *scalar, ty: pointee };
                } else if cx.types.get(pointee).is_some_and(|i| i.is_indirect_js)
                    && !is_raw_ptr(cx.types, ptr_ty)
                {
                    current = ResolvedPlace::JsVar { expr: ptr_expr, ty: pointee };
                } else {
                    let (bind, tmp) = cx.temp(ptr_expr);
                    pre.push(bind);
                    current = ResolvedPlace::JsVar {
                        expr: jsast::index(
                            jsast::member(tmp.clone(), "buf"),
                            jsast::member(tmp, "off"),
                        ),
                        ty: pointee,
                    };
                }
                variant = None;
            }
            IrPlaceElem::Downcast { variant: v } => {
                variant = Some(*v);
            }
            IrPlaceElem::OpaqueCast { ty } => match &mut current {
                ResolvedPlace::Linear { ty: t, .. }
                | ResolvedPlace::DualScalarPtr { ty: t, .. }
                | ResolvedPlace::JsVar { ty: t, .. } => {
                    *t = *ty;
                }
            },
            IrPlaceElem::Field { index, ty: field_ty } => {
                let idx = *index as usize;
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => {
                        let off = field_offset(cx.types, ty, variant, idx);
                        ResolvedPlace::Linear { addr: addr_offset(addr, off), ty: *field_ty }
                    }
                    ResolvedPlace::DualScalarPtr { ptr, scalar, .. } => {
                        ResolvedPlace::DualScalarPtr { ptr, scalar, ty: *field_ty }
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
                let idx_expr = jsast::id(cx.local_name(*local));
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        let stride = cx.type_size(elem_ty);
                        let off = if stride <= 1 {
                            idx_expr
                        } else {
                            jsast::binary(BinOp::Mul, idx_expr, jsast::num(stride as f64))
                        };
                        ResolvedPlace::Linear {
                            addr: jsast::binary(BinOp::Add, addr, off),
                            ty: elem_ty,
                        }
                    }
                    ResolvedPlace::DualScalarPtr { ptr, scalar, ty } => {
                        ResolvedPlace::DualScalarPtr { ptr, scalar, ty }
                    }
                    ResolvedPlace::JsVar { expr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        ResolvedPlace::JsVar {
                            expr: jsast::index(expr, idx_expr),
                            ty: elem_ty,
                        }
                    }
                };
                variant = None;
            }
            IrPlaceElem::ConstantIndex { offset, min_length, from_end } => {
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        let stride = cx.type_size(elem_ty);
                        let idx =
                            if *from_end { min_length.saturating_sub(*offset) } else { *offset };
                        ResolvedPlace::Linear {
                            addr: addr_offset(addr, (idx as u32) * stride),
                            ty: elem_ty,
                        }
                    }
                    ResolvedPlace::DualScalarPtr { ptr, scalar, ty } => {
                        ResolvedPlace::DualScalarPtr { ptr, scalar, ty }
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
            IrPlaceElem::Subslice { from, .. } => {
                current = match current {
                    ResolvedPlace::Linear { addr, ty } => {
                        let elem_ty = elem_type(cx.types, ty).unwrap_or(ty);
                        let stride = cx.type_size(elem_ty);
                        ResolvedPlace::Linear {
                            addr: addr_offset(addr, (*from as u32) * stride),
                            ty,
                        }
                    }
                    ResolvedPlace::DualScalarPtr { ptr, scalar, ty } => {
                        ResolvedPlace::DualScalarPtr { ptr, scalar, ty }
                    }
                    ResolvedPlace::JsVar { expr, ty } => ResolvedPlace::JsVar { expr, ty },
                };
                variant = None;
            }
        }
    }
    (pre, current)
}

pub(super) fn read_place(cx: &LowerCx<'_>, place: &IrPlace) -> (Vec<Stmt>, Expr) {
    let (pre, resolved) = resolve_place(cx, place);
    let val = match resolved {
        ResolvedPlace::Linear { addr, ty } => load_linear(cx.types, cx.byte_set, ty, addr),
        ResolvedPlace::DualScalarPtr { ptr, scalar, .. } => dual_scalar_read(ptr, scalar),
        ResolvedPlace::JsVar { expr, ty } => {
            if cx.is_zst(ty) {
                jsast::undefined()
            } else {
                expr
            }
        }
    };
    (pre, val)
}

pub(super) fn write_place(cx: &LowerCx<'_>, place: &IrPlace, value: Expr) -> Vec<Stmt> {
    let (mut out, resolved) = resolve_place(cx, place);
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
        ResolvedPlace::JsVar { expr, ty } => {
            if !cx.is_zst(ty) {
                out.push(jsast::assign_stmt(expr, value));
            }
        }
    }
    out
}

pub(super) fn addr_of_place(cx: &LowerCx<'_>, place: &IrPlace, is_raw: bool) -> (Vec<Stmt>, Expr) {
    let (pre, resolved) = resolve_place(cx, place);
    let ptr = match resolved {
        ResolvedPlace::Linear { addr, .. } => addr,
        ResolvedPlace::DualScalarPtr { ptr, .. } => ptr,
        ResolvedPlace::JsVar { expr, ty } => {
            if !is_raw && cx.types.get(ty).is_some_and(|i| i.is_indirect_js) {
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

fn dual_scalar_read(ptr: Expr, scalar: ScalarKind) -> Expr {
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
    let (mut out, resolved) = resolve_place(cx, place);
    let Some(info) = cx.types.get(ty) else { return out };
    match resolved {
        ResolvedPlace::Linear { addr, .. } => {
            if let Some(stmt) = store_discriminant(info, addr, variant) {
                out.push(stmt);
            }
        }
        ResolvedPlace::DualScalarPtr { .. } => {}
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

pub(super) fn lower_operand(cx: &LowerCx<'_>, op: &IrOperand) -> (Vec<Stmt>, Expr) {
    match op {
        IrOperand::Copy(place) | IrOperand::Move(place) => read_place(cx, place),
        IrOperand::Const(konst) => {
            let mut zombies = cx.zombies.borrow_mut();
            (Vec::new(), lower_const_standalone(konst, cx.types, cx.byte_set, &mut zombies))
        }
    }
}

pub(super) fn lower_const_standalone(
    konst: &IrConst,
    types: &TypeTable,
    byte_set: &ByteSet,
    zombies: &mut Vec<FlatZombie>,
) -> Expr {
    match konst {
        IrConst::Zst => jsast::undefined(),
        IrConst::Bool(b) => jsast::boolean(*b),
        IrConst::Char(c) => jsast::num(*c as f64),
        IrConst::Int { bits, signed, value } => {
            if *bits > 32 {
                if *signed {
                    let shift = 128 - u32::from(*bits);
                    let signed_val = ((*value as i128) << shift) >> shift;
                    jsast::bigint(signed_val)
                } else {
                    jsast::bigint(*value)
                }
            } else if *signed {
                let shift = 32 - u32::from(*bits);
                let signed_val = ((*value as i32) << shift) >> shift;
                jsast::num(signed_val as f64)
            } else {
                jsast::num((*value as u32) as f64)
            }
        }
        IrConst::Float { bits, raw_bits } => {
            let f = if *bits == 32 {
                f32::from_bits(*raw_bits as u32) as f64
            } else {
                f64::from_bits(*raw_bits)
            };
            jsast::num(f)
        }
        IrConst::Str(s) => jsast::string(s.clone()),
        IrConst::FnPtr(name) | IrConst::StaticRef { name, .. } => jsast::id(name.as_str()),
        IrConst::RawAlloc { bytes, ty, .. } => {
            if !is_linear_aggregate(types, byte_set, *ty)
                && !byte_set.contains(*ty)
                && let Some(expr) = super::mem::decode_const_bytes(types, *ty, bytes, 0)
            {
                return expr;
            }
            let align = types.get(*ty).map_or(4, |i| i.align.max(1));
            let byte_arr = jsast::new(
                jsast::id("Uint8Array"),
                vec![jsast::array(bytes.iter().map(|&b| jsast::num(f64::from(b))).collect())],
            );
            let addr = jsast::rt_call("lin_static", vec![byte_arr, jsast::num(align as f64)]);
            if is_linear_aggregate(types, byte_set, *ty) || byte_set.contains(*ty) {
                addr
            } else {
                load_linear(types, byte_set, *ty, addr)
            }
        }
        IrConst::Unsupported(msg) => {
            zombies.push(FlatZombie { loc: "<const>".to_owned(), message: msg.clone() });
            jsast::rt_call("js_abort", vec![jsast::string(msg.clone())])
        }
    }
}

pub(super) fn ptr_pointee(types: &TypeTable, ty: TypeId) -> Option<TypeId> {
    let info = types.get(ty)?;
    match &info.kind {
        TypeKind::Ptr { pointee, .. } => Some(*pointee),
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            ptr_pointee(types, fields.get(*idx)?.ty)
        }
        _ => None,
    }
}

pub(super) fn is_raw_ptr(types: &TypeTable, ty: TypeId) -> bool {
    let Some(info) = types.get(ty) else { return false };
    match &info.kind {
        TypeKind::Ptr { is_raw, .. } => *is_raw,
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            fields.get(*idx).is_some_and(|f| is_raw_ptr(types, f.ty))
        }
        _ => false,
    }
}

pub(super) fn is_transparent(types: &TypeTable, ty: TypeId) -> bool {
    transparent_idx(types, ty).is_some()
}

pub(super) fn transparent_idx(types: &TypeTable, ty: TypeId) -> Option<usize> {
    match &types.get(ty)?.kind {
        TypeKind::Struct { transparent_field, .. } | TypeKind::Union { transparent_field, .. } => {
            *transparent_field
        }
        _ => None,
    }
}

fn field_offset(types: &TypeTable, ty: TypeId, variant: Option<u32>, idx: usize) -> u32 {
    let Some(info) = types.get(ty) else { return 0 };
    match &info.kind {
        TypeKind::Struct { fields, .. }
        | TypeKind::Union { fields, .. }
        | TypeKind::Tuple { fields } => fields.get(idx).map_or(0, |f| f.offset),
        TypeKind::Closure { upvars } => upvars.get(idx).map_or(0, |f| f.offset),
        TypeKind::Enum { variants, .. } | TypeKind::Coroutine { variants, .. } => {
            let v = variant.unwrap_or(0) as usize;
            variants.get(v).and_then(|vi| vi.fields.get(idx)).map_or(0, |f| f.offset)
        }
        _ => 0,
    }
}

fn field_js_access(
    types: &TypeTable,
    ty: TypeId,
    variant: Option<u32>,
    idx: usize,
    base: Expr,
) -> Expr {
    let Some(info) = types.get(ty) else { return jsast::index(base, jsast::num(idx as f64)) };
    match &info.kind {
        TypeKind::Tuple { .. } | TypeKind::Closure { .. } => {
            jsast::index(base, jsast::num(idx as f64))
        }
        TypeKind::Struct { fields, .. } | TypeKind::Union { fields, .. } => {
            let name = fields.get(idx).map_or_else(|| format!("_{idx}"), |f| f.name.clone());
            jsast::member(base, name)
        }
        TypeKind::Enum { variants, .. } => {
            let v = variant.unwrap_or(0) as usize;
            let name = variants
                .get(v)
                .and_then(|vi| vi.fields.get(idx))
                .map_or_else(|| format!("_{idx}"), |f| f.name.clone());
            jsast::member(base, name)
        }
        _ => jsast::index(base, jsast::num(idx as f64)),
    }
}

fn elem_type(types: &TypeTable, ty: TypeId) -> Option<TypeId> {
    match &types.get(ty)?.kind {
        TypeKind::Array { elem, .. } | TypeKind::Slice(elem) => Some(*elem),
        _ => None,
    }
}

pub(super) fn mask_int(types: &TypeTable, ty: TypeId, expr: Expr) -> Expr {
    let Some(TypeInfo { kind: TypeKind::Scalar(ScalarKind::Int { bits, signed }), .. }) =
        types.get(ty)
    else {
        return expr;
    };
    match (*bits, *signed) {
        (8, false) => jsast::binary(BinOp::BitAnd, expr, jsast::num(0xff)),
        (16, false) => jsast::binary(BinOp::BitAnd, expr, jsast::num(0xffff)),
        (32, false) => jsast::binary(BinOp::UShr, expr, jsast::num(0)),
        (8, true) => jsast::binary(
            BinOp::Shr,
            jsast::binary(BinOp::Shl, expr, jsast::num(24)),
            jsast::num(24),
        ),
        (16, true) => jsast::binary(
            BinOp::Shr,
            jsast::binary(BinOp::Shl, expr, jsast::num(16)),
            jsast::num(16),
        ),
        (32, true) => jsast::binary(BinOp::BitOr, expr, jsast::num(0)),
        (64 | 128, signed) => {
            let fn_name = if signed { "asIntN" } else { "asUintN" };
            jsast::method_call(
                jsast::id("BigInt"),
                fn_name,
                vec![jsast::num(f64::from(*bits)), expr],
            )
        }
        _ => expr,
    }
}
