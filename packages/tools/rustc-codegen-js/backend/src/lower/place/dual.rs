//! Dual-representation pointer helpers (`DualScalarPtr`, `DualPtr`, `DualEnumPtr`, `DualSlotPtr`),
//! `lin_slot_kind`, and `lower_set_discriminant` for [`super`].

use crate::ir::body::IrPlace;
use crate::ir::types::{EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::super::LowerCx;
use super::super::mem::store_discriminant;
use super::super::operand::scalar_slot_kind;
use super::{ResolvedPlace, resolve_place};

pub(super) fn dual_write(ptr: Expr, value: Expr, lin: Vec<Stmt>) -> Stmt {
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    let slot = jsast::assign_stmt(
        jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr, "off")),
        value,
    );
    jsast::if_else(is_num, lin, vec![slot])
}

pub(super) fn dual_slot_write(ptr: Expr, value: Expr, lin: Vec<Stmt>) -> Stmt {
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    let has_slot = jsast::binary(
        BinOp::And,
        jsast::binary(BinOp::StrictNe, jsast::member(ptr.clone(), "buf"), jsast::undefined()),
        jsast::binary(BinOp::StrictNe, jsast::member(ptr.clone(), "off"), jsast::undefined()),
    );
    let slot = jsast::assign_stmt(
        jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr.clone(), "off")),
        value.clone(),
    );
    let direct = jsast::expr_stmt(jsast::rt_call("overwrite", vec![ptr, value]));
    jsast::if_else(is_num, lin, vec![jsast::if_else(has_slot, vec![slot], vec![direct])])
}

pub(in crate::lower) fn lin_slot_kind(cx: &LowerCx<'_>, ty: TypeId) -> Option<&'static str> {
    let ty = super::super::cast::peel_transparent(cx.types, ty);
    if let Some(kind) = scalar_slot_kind(cx.types, ty) {
        return Some(kind);
    }
    let info = cx.types.get(ty)?;
    if matches!(info.kind, TypeKind::Scalar(ScalarKind::FnPtr)) {
        return Some("handle");
    }
    if let TypeKind::Ptr { pointee, is_raw, .. } = info.kind {
        if info.size == 8
            && !is_raw
            && matches!(cx.types.get(pointee).map(|p| &p.kind), Some(TypeKind::Str))
        {
            return Some("str");
        }
        if info.size == 4 {
            return Some(if cx.byte_set.contains(pointee) { "u32" } else { "handle" });
        }
    }
    None
}

pub(super) fn lin_ref_slot(cx: &LowerCx<'_>, addr: Expr, ty: TypeId) -> Expr {
    if let Some(kind) = lin_slot_kind(cx, ty) {
        return jsast::rt_call("lin_slot", vec![addr, jsast::string(kind)]);
    }
    if let Some(view) = cx.zst_tag_enum_view(ty, addr.clone()) {
        return view;
    }
    addr
}

pub(super) fn dual_read(ptr: Expr, lin: Expr) -> Expr {
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    jsast::cond(
        is_num,
        lin,
        jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr, "off")),
    )
}

pub(super) fn dual_ptr_read(cx: &LowerCx<'_>, ptr: Expr, ty: TypeId) -> Expr {
    dual_read(ptr.clone(), cx.load_linear(ty, ptr))
}

pub(in crate::lower) fn dual_enum_read(cx: &LowerCx<'_>, ptr: Expr, ty: TypeId) -> Expr {
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    let lin = cx.load_linear(ty, ptr.clone());
    let slot = jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr, "off"));
    let js_val = if cx.types.get(ty).is_some_and(|i| i.is_indirect_js) {
        jsast::rt_call("shallow_copy", vec![slot])
    } else {
        slot
    };
    jsast::cond(is_num, lin, js_val)
}

pub(in crate::lower) fn dual_slot_read(ptr: Expr) -> Expr {
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    jsast::cond(
        is_num,
        jsast::rt_call("lin_obj_get", vec![ptr.clone()]),
        jsast::rt_call("tail_rec", vec![ptr]),
    )
}

pub(super) fn dual_scalar_read(ptr: Expr, scalar: ScalarKind) -> Expr {
    match scalar {
        ScalarKind::Int { bits: 64, signed: false } => jsast::rt_call("read_u64", vec![ptr]),
        ScalarKind::Int { bits: 64, signed: true } => jsast::rt_call("read_i64", vec![ptr]),
        _ => dual_read(ptr.clone(), super::super::mem::load_scalar(scalar, ptr)),
    }
}

pub(in crate::lower) fn lower_set_discriminant(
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
        ResolvedPlace::DualEnumPtr { ptr, .. } => {
            let lin = store_discriminant(info, ptr.clone(), variant).into_iter().collect();
            let slot_expr =
                jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr.clone(), "off"));
            let js_stmt = match &info.kind {
                TypeKind::Enum { js_repr: EnumJsRepr::Tag { fieldless }, variants, .. } => {
                    let tag = if crate::value::use_int_tags() {
                        jsast::num(f64::from(variant))
                    } else {
                        let name = variants.get(variant as usize).map_or("", |v| v.name.as_str());
                        jsast::string(name)
                    };
                    if *fieldless {
                        jsast::assign_stmt(slot_expr, tag)
                    } else {
                        jsast::assign_stmt(jsast::member(slot_expr, crate::value::tag_key()), tag)
                    }
                }
                _ => jsast::expr_stmt(jsast::undefined()),
            };
            let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr]);
            out.push(jsast::if_else(is_num, lin, vec![js_stmt]));
        }
        ResolvedPlace::DualScalarPtr { .. }
        | ResolvedPlace::DualPtr { .. }
        | ResolvedPlace::DualSlotPtr { .. } => {}
        ResolvedPlace::JsVar { expr, .. } => match &info.kind {
            TypeKind::Enum { js_repr, variants, .. } => {
                let tag = match js_repr {
                    EnumJsRepr::Number => {
                        super::super::operand::enum_number_variant_expr(info, variant)
                    }
                    EnumJsRepr::State => jsast::num(variant as f64),
                    EnumJsRepr::Tag { .. } => {
                        if crate::value::use_int_tags() {
                            jsast::num(f64::from(variant))
                        } else {
                            let name =
                                variants.get(variant as usize).map_or("", |v| v.name.as_str());
                            jsast::string(name)
                        }
                    }
                };
                match js_repr {
                    EnumJsRepr::Tag { fieldless: false } | EnumJsRepr::State => {
                        out.push(jsast::assign_stmt(
                            jsast::member(expr, crate::value::tag_key()),
                            tag,
                        ));
                    }
                    _ => out.push(jsast::assign_stmt(expr, tag)),
                }
            }
            TypeKind::Coroutine { .. } => {
                out.push(jsast::assign_stmt(
                    jsast::member(expr, crate::value::tag_key()),
                    jsast::num(variant as f64),
                ));
            }
            _ => {}
        },
    }
    out
}
