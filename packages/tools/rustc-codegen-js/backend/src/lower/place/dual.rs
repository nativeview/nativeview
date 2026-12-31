//! Dual-representation pointer helpers (`DualScalarPtr`, `DualPtr`, `DualEnumPtr`, `DualSlotPtr`),
//! `typed_ptr`, and `lower_set_discriminant` for [`super`].

use crate::ir::body::IrPlace;
use crate::ir::types::{EnumJsRepr, Int, ScalarKind, Tagged};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::super::LowerCx;
use super::super::mem::store_discriminant;
use super::{ResolvedPlace, resolve_place, write_place};

/// Writes a value that is a JavaScript object if `is_object` says so, and then goes into the one that is
/// there if somebody else has it (`__rt._put`).
pub(super) fn dual_write(ptr: Expr, value: Expr, lin: Vec<Stmt>, is_object: bool) -> Stmt {
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    jsast::if_else(is_num, lin, vec![slot_write(ptr, value, is_object)])
}

fn slot_write(ptr: Expr, value: Expr, is_object: bool) -> Stmt {
    if !is_object {
        return jsast::assign_stmt(crate::ptr::slot_element(ptr), value);
    }
    let place = [jsast::member(ptr.clone(), "buf"), jsast::member(ptr, "off")];
    jsast::expr_stmt(jsast::rt_call("_put", place.into_iter().chain([value]).collect()))
}

/// Writes a whole aggregate. An array may be a window over somebody else's elements, which are then
/// written one by one.
pub(super) fn dual_slot_write(ptr: Expr, value: Expr, lin: Vec<Stmt>, is_array: bool) -> Stmt {
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    let has_slot = jsast::binary(
        BinOp::And,
        jsast::binary(BinOp::StrictNe, jsast::member(ptr.clone(), "buf"), jsast::undefined()),
        jsast::binary(BinOp::StrictNe, jsast::member(ptr.clone(), "off"), jsast::undefined()),
    );
    let slot = if is_array {
        jsast::expr_stmt(jsast::rt_call("write_array", vec![ptr.clone(), value.clone()]))
    } else {
        slot_write(ptr.clone(), value.clone(), true)
    };
    let direct = jsast::expr_stmt(jsast::rt_call("overwrite", vec![ptr, value]));
    jsast::if_else(is_num, lin, vec![jsast::if_else(has_slot, vec![slot], vec![direct])])
}

/// The length of an array that is a JavaScript array, because nothing made it bytes.
pub(super) fn js_array_len(cx: &LowerCx<'_>, ty: TypeId) -> Option<u64> {
    let ty = super::super::cast::peel_transparent(cx.types, ty);
    match cx.types.get(ty).map(|i| &i.kind) {
        Some(TypeKind::Array { len, .. }) if *len > 0 && !cx.byte_set.contains(ty) => {
            Some(*len)
        }
        _ => None,
    }
}

/// `ptr`, in whichever form it arrived, as the form a pointer to `pointee` has: a slot over the
/// pointee's kind, the object a reference to an enum object is, the elements of an array in linear
/// memory, or for any other aggregate `ptr` itself.
pub(in crate::lower) fn typed_ptr(
    cx: &LowerCx<'_>,
    ptr: Expr,
    pointee: TypeId,
    is_raw: bool,
) -> Expr {
    if let Some(len) = js_array_len(cx, pointee) {
        let elem = super::super::operand::elem_type(
            cx.types,
            super::super::cast::peel_transparent(cx.types, pointee),
        );
        let kind = elem.and_then(|elem| cx.elem_kind(elem));
        if is_raw && kind.is_none() {
            return ptr;
        }
        let mut args = vec![ptr, jsast::num(len as f64)];
        if let Some(k) = kind {
            args.push(k);
        } else if !is_raw && let Some(e) = elem {
            let es = cx.type_size(e);
            if es > 0 {
                args.push(jsast::num(f64::from(es)));
            }
        }
        return jsast::rt_call(if is_raw { "lin_window" } else { "array_ref" }, args);
    }
    let Some(kind) = cx.elem_kind(pointee) else { return ptr };
    let is_object = !is_raw && cx.types.get(pointee).is_some_and(|i| i.is_indirect_js);
    jsast::rt_call(if is_object { "lin_get" } else { "lin_slot" }, vec![ptr, kind])
}

/// [`typed_ptr`] of a `ptr` that already is one unless it is a bare address.
pub(super) fn dual_typed_ptr(cx: &LowerCx<'_>, ptr: Expr, pointee: TypeId, is_raw: bool) -> Expr {
    if !is_raw && cx.types.get(pointee).is_some_and(|i| i.is_indirect_js) {
        return typed_ptr(cx, ptr, pointee, is_raw);
    }
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    jsast::cond(is_num, typed_ptr(cx, ptr.clone(), pointee, is_raw), ptr)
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
    jsast::cond(is_num, lin, slot)
}

/// The object a pointer to a `ty` outside `ByteSet` names.
pub(in crate::lower) fn dual_slot_read(cx: &LowerCx<'_>, ptr: Expr, ty: TypeId) -> Expr {
    if js_array_len(cx, ty).is_some() {
        return typed_ptr(cx, ptr, ty, false);
    }
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    jsast::cond(
        is_num,
        jsast::rt_call("lin_obj_get", vec![ptr.clone()]),
        jsast::rt_call("tail_rec", vec![ptr]),
    )
}

/// [`dual_slot_read`] that pins a non-linear JS `{ buf, off }` slot's target in `__rt._homes`.
pub(super) fn dual_slot_pin_read(cx: &LowerCx<'_>, ptr: Expr, ty: TypeId) -> Expr {
    if js_array_len(cx, ty).is_some() {
        return typed_ptr(cx, ptr, ty, false);
    }
    if super::is_rc_inner_ir(cx, ty) {
        return dual_slot_read(cx, ptr, ty);
    }
    let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr.clone()]);
    jsast::cond(
        is_num,
        jsast::rt_call("lin_obj_get", vec![ptr.clone()]),
        jsast::rt_call("_pin_slot", vec![ptr, jsast::num(f64::from(cx.type_size(ty)))]),
    )
}

pub(super) fn dual_scalar_read(ptr: Expr, scalar: ScalarKind) -> Expr {
    match scalar {
        ScalarKind::Int(Int { bits: 64, signed: false }) => jsast::rt_call("read_u64", vec![ptr]),
        ScalarKind::Int(Int { bits: 64, signed: true }) => jsast::rt_call("read_i64", vec![ptr]),
        _ => dual_read(ptr.clone(), super::super::mem::load_scalar(scalar, ptr)),
    }
}

/// The tag of a variant, and whether it is a property of the value.
fn js_discriminant_tag(of: Tagged<'_>, variant: u32) -> (Expr, bool) {
    let is_property = matches!(of.js_repr, EnumJsRepr::Tag { fieldless: false } | EnumJsRepr::State);
    (super::super::operand::variant_tag(of, variant), is_property)
}

pub(in crate::lower) fn lower_set_discriminant(
    cx: &LowerCx<'_>,
    place: &IrPlace,
    ty: TypeId,
    variant: u32,
) -> Vec<Stmt> {
    let of = cx.types.get(ty).and_then(|info| info.kind.tagged());
    if let Some(of) = of.filter(|of| of.js_repr == EnumJsRepr::Number) {
        // All there is of the value is the discriminant.
        return write_place(cx, place, super::super::operand::variant_tag(of, variant));
    }
    let (mut out, resolved, _) = resolve_place(cx, place);
    let Some(of) = of else { return out };
    match resolved {
        ResolvedPlace::Linear { addr, .. } => {
            if let Some(stmt) = store_discriminant(of, addr, variant) {
                out.push(stmt);
            }
        }
        ResolvedPlace::DualEnumPtr { ptr, .. } => {
            let lin = store_discriminant(of, ptr.clone(), variant).into_iter().collect();
            let slot_expr =
                jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr.clone(), "off"));
            let js_stmt = match js_discriminant_tag(of, variant) {
                (tag, true) => {
                    jsast::assign_stmt(jsast::member(slot_expr, crate::value::tag_key()), tag)
                }
                (tag, false) => jsast::assign_stmt(slot_expr, tag),
            };
            let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr]);
            out.push(jsast::if_else(is_num, lin, vec![js_stmt]));
        }
        ResolvedPlace::DualSlotPtr { ptr, .. } => {
            let (tag, is_object_tag) = js_discriminant_tag(of, variant);
            let (bind_ptr, ptr) = cx.temp(ptr);
            out.push(bind_ptr);
            if !is_object_tag {
                let lin = vec![jsast::expr_stmt(jsast::rt_call(
                    "lin_obj_set",
                    vec![ptr.clone(), tag.clone()],
                ))];
                out.push(dual_slot_write(ptr, tag, lin, false));
                return out;
            }
            let tk = crate::value::tag_key();
            let fresh_obj = || jsast::object_of(vec![(tk, tag.clone())]);
            let is_obj = |e: &Expr| {
                jsast::binary(
                    BinOp::And,
                    e.clone(),
                    jsast::binary(
                        BinOp::StrictEq,
                        jsast::call(jsast::id("Object"), vec![e.clone()]),
                        e.clone(),
                    ),
                )
            };
            let (bind_cur, cur) = cx.temp(jsast::undefined());
            out.push(bind_cur);
            let lin_branch = vec![
                jsast::assign_stmt(cur.clone(), jsast::rt_call("lin_obj_get", vec![ptr.clone()])),
                jsast::if_else(
                    is_obj(&cur),
                    vec![jsast::assign_stmt(jsast::member(cur.clone(), tk), tag.clone())],
                    vec![jsast::expr_stmt(jsast::rt_call(
                        "lin_obj_set",
                        vec![ptr.clone(), fresh_obj()],
                    ))],
                ),
            ];
            let has_slot = jsast::binary(
                BinOp::And,
                jsast::binary(BinOp::StrictNe, jsast::member(ptr.clone(), "buf"), jsast::undefined()),
                jsast::binary(BinOp::StrictNe, jsast::member(ptr.clone(), "off"), jsast::undefined()),
            );
            let slot_expr =
                jsast::index(jsast::member(ptr.clone(), "buf"), jsast::member(ptr.clone(), "off"));
            let slot_branch = vec![
                jsast::assign_stmt(cur.clone(), slot_expr.clone()),
                jsast::if_else(
                    is_obj(&cur),
                    vec![jsast::assign_stmt(jsast::member(cur, tk), tag.clone())],
                    vec![jsast::assign_stmt(slot_expr, fresh_obj())],
                ),
            ];
            let direct_branch = vec![jsast::assign_stmt(jsast::member(ptr.clone(), tk), tag)];
            let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr]);
            out.push(jsast::if_else(
                is_num,
                lin_branch,
                vec![jsast::if_else(has_slot, slot_branch, direct_branch)],
            ));
        }
        ResolvedPlace::DualScalarPtr { .. } | ResolvedPlace::DualPtr { .. } => {}
        ResolvedPlace::JsVar { expr, .. } => {
            let (tag, is_object_tag) = js_discriminant_tag(of, variant);
            let target =
                if is_object_tag { jsast::member(expr, crate::value::tag_key()) } else { expr };
            out.push(jsast::assign_stmt(target, tag));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::classify::ByteSet;
    use crate::ir::TypeKind;
    use crate::ir::body::{IrPlaceElem, IrStmt};
    use crate::ir::testing::{ISIZE, Types, at, func, variants};
    use crate::ir::types::{EnumByteLayout, EnumJsRepr};
    use crate::lower::tests::lower;

    #[test]
    fn set_discriminant_on_dual_slot_ptr_updates_or_initializes_payload_enum_tag() {
        let mut t = Types::default();
        let (unit, int) = (t.unit(), t.int(32, true));
        let option = t.add(8, true, TypeKind::Enum {
            js_repr: EnumJsRepr::Tag { fieldless: false },
            discr: ISIZE,
            byte_layout: EnumByteLayout::Direct { tag_offset: 0, tag_size: 4, tag_signed: false },
            variants: variants(&[("None", &[]), ("Some", &[("_0", int, 4)])]),
        });
        let option_ptr = t.ptr(option, true);
        let place = at(1, &[IrPlaceElem::Deref]);
        let stmt = IrStmt::SetDiscriminant { place, ty: option, variant: 1 };
        let ir = func(unit, &[("p", option_ptr)], &[], vec![stmt]);
        let js = lower(&ir, &t, &ByteSet::default());
        assert!(js.contains("__rt.lin_obj_get("), "expected linear handle update: {js}");
        assert!(js.contains("__rt.lin_obj_set("), "expected linear handle init: {js}");
        assert!(js.contains(".buf[") && js.contains("TAG"), "expected JS slot tag update: {js}");
    }
}
