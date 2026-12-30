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

fn js_discriminant_tag(info: &crate::ir::TypeInfo, variant: u32) -> Option<(Expr, bool)> {
    match &info.kind {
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
                        let name = variants.get(variant as usize).map_or("", |v| v.name.as_str());
                        jsast::string(name)
                    }
                }
            };
            let is_object_tag = matches!(js_repr, EnumJsRepr::Tag { fieldless: false } | EnumJsRepr::State);
            Some((tag, is_object_tag))
        }
        TypeKind::Coroutine { .. } => Some((jsast::num(variant as f64), true)),
        _ => None,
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
            let js_stmt = match js_discriminant_tag(info, variant) {
                Some((tag, true)) => {
                    jsast::assign_stmt(jsast::member(slot_expr, crate::value::tag_key()), tag)
                }
                Some((tag, false)) => jsast::assign_stmt(slot_expr, tag),
                None => jsast::expr_stmt(jsast::undefined()),
            };
            let is_num = jsast::method_call(jsast::id("Number"), "isInteger", vec![ptr]);
            out.push(jsast::if_else(is_num, lin, vec![js_stmt]));
        }
        ResolvedPlace::DualSlotPtr { ptr, .. } => {
            let Some((tag, is_object_tag)) = js_discriminant_tag(info, variant) else {
                return out;
            };
            let (bind_ptr, ptr) = cx.temp(ptr);
            out.push(bind_ptr);
            if !is_object_tag {
                let lin = vec![jsast::expr_stmt(jsast::rt_call(
                    "lin_obj_set",
                    vec![ptr.clone(), tag.clone()],
                ))];
                out.push(dual_slot_write(ptr, tag, lin));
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
            if let Some((tag, is_object_tag)) = js_discriminant_tag(info, variant) {
                if is_object_tag {
                    out.push(jsast::assign_stmt(
                        jsast::member(expr, crate::value::tag_key()),
                        tag,
                    ));
                } else {
                    out.push(jsast::assign_stmt(expr, tag));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::classify::ByteSet;
    use crate::ir::body::*;
    use crate::ir::types::{EnumByteLayout, EnumJsRepr, FieldLayout, ScalarKind, VariantLayout};
    use crate::ir::{TypeId, TypeInfo, TypeKind, TypeTable};
    use crate::jsast::{self, Style};

    #[test]
    fn set_discriminant_on_dual_slot_ptr_updates_or_initializes_payload_enum_tag() {
        let mut types = TypeTable::default();
        let unit = TypeId(0);
        let i32_ty = TypeId(1);
        let opt_i32 = TypeId(2);
        let raw_opt = TypeId(3);
        types.insert(
            unit,
            TypeInfo {
                size: 0,
                align: 1,
                is_sized: true,
                is_zst: true,
                is_indirect_js: false,
                kind: TypeKind::Tuple { fields: vec![] },
            },
        );
        types.insert(
            i32_ty,
            TypeInfo {
                size: 4,
                align: 4,
                is_sized: true,
                is_zst: false,
                is_indirect_js: false,
                kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: true }),
            },
        );
        types.insert(
            opt_i32,
            TypeInfo {
                size: 8,
                align: 4,
                is_sized: true,
                is_zst: false,
                is_indirect_js: true,
                kind: TypeKind::Enum {
                    js_repr: EnumJsRepr::Tag { fieldless: false },
                    byte_layout: EnumByteLayout::Direct {
                        tag_offset: 0,
                        tag_size: 4,
                        tag_signed: false,
                        discriminants: vec![(0, 0), (1, 1)],
                    },
                    variants: vec![
                        VariantLayout { name: "None".into(), fields: vec![] },
                        VariantLayout {
                            name: "Some".into(),
                            fields: vec![FieldLayout { name: "_0".into(), ty: i32_ty, offset: 4 }],
                        },
                    ],
                },
            },
        );
        types.insert(
            raw_opt,
            TypeInfo {
                size: 4,
                align: 4,
                is_sized: true,
                is_zst: false,
                is_indirect_js: false,
                kind: TypeKind::Ptr { pointee: opt_i32, is_raw: true, is_mut: true },
            },
        );
        let ir_fn = IrFn {
            arg_count: 1,
            tracks_caller: false,
            locals: vec![
                IrLocal { name: "_0".into(), ty: unit, is_param: false, bare_borrowed: false, spread_arity: None },
                IrLocal { name: "p".into(), ty: raw_opt, is_param: true, bare_borrowed: false, spread_arity: None },
            ],
            blocks: vec![IrBlock {
                stmts: vec![IrStmt::SetDiscriminant {
                    place: IrPlace { local: 1, projections: vec![IrPlaceElem::Deref] },
                    ty: opt_i32,
                    variant: 1,
                }],
                term: IrTerm::Return,
            }],
        };
        let bs = ByteSet::default();
        let mut pool = crate::lower::LinStaticPool::default();
        let mut zombies = Vec::new();
        let stmt = crate::lower::lower_fn("test_dual_discr", &ir_fn, &types, &bs, &mut pool, &mut zombies);
        let js = jsast::program_to_string_styled(&[stmt], Style::Compact);
        assert!(js.contains("__rt.lin_obj_get("), "expected linear handle update: {js}");
        assert!(js.contains("__rt.lin_obj_set("), "expected linear handle init: {js}");
        assert!(js.contains(".buf[") && js.contains("TAG"), "expected JS slot tag update: {js}");
    }
}
