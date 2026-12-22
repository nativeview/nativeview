//! Transmute lowering for the link-time hybrid lowerer, with no-op elision for pointers and
//! compatible scalar JS representations.

use crate::ir::types::{EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::cast::{convert_wide_ptr, is_big_int, peel_transparent, wrap_array_to_slot};
use super::mem::{is_linear_aggregate, load_linear, store_linear};
use super::operand::{is_raw_ptr, mask_scalar, peel_scalar_kind, ptr_pointee, scalar_slot_kind};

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
    let from_inner = peel_transparent(cx.types, from_ty);
    let to_inner = peel_transparent(cx.types, to_ty);
    if from_inner == to_inner {
        return (Vec::new(), val);
    }
    let to_is_raw = matches!(
        cx.types.get(to_inner).map(|i| &i.kind),
        Some(TypeKind::Ptr { is_raw: true, .. })
    );
    if !to_is_raw
        && ptr_pointee(cx.types, to_inner)
            .is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Str)))
    {
        return (Vec::new(), jsast::rt_call("as_str", vec![val]));
    }
    if ptr_pointee(cx.types, from_inner)
        .is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Str)))
        && ptr_pointee(cx.types, to_inner)
            .is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Slice(_))))
    {
        return (Vec::new(), jsast::rt_call("str_bytes", vec![val]));
    }
    // Wide-to-wide transmute between slice/str (`{ buf, off, len }`) and
    // unsized-tail struct (`{ ptr, meta }`), e.g. `Rc::<str>::from_raw_in`.
    if cx.type_size(from_ty) == 8
        && cx.type_size(to_ty) == 8
        && let Some(res) = convert_wide_ptr(
            cx,
            ptr_pointee(cx.types, from_inner),
            ptr_pointee(cx.types, to_inner),
            &val,
        )
    {
        return res;
    }
    // Wide slice pointer to wide slice pointer of identical element size (e.g.
    // `*mut [MaybeUninit<u8>]` <-> `Box<[u8]>`): both are `{ buf, off, len }`.
    if let (Some(fp), Some(tp)) =
        (ptr_pointee(cx.types, from_inner), ptr_pointee(cx.types, to_inner))
        && let (Some(TypeKind::Slice(fe)), Some(TypeKind::Slice(te))) =
            (cx.types.get(fp).map(|i| &i.kind), cx.types.get(tp).map(|i| &i.kind))
        && cx.type_size(*fe) == cx.type_size(*te)
    {
        return (Vec::new(), val);
    }
    let from_agg = is_linear_aggregate(cx.types, cx.byte_set, from_ty);
    let to_agg = is_linear_aggregate(cx.types, cx.byte_set, to_ty);
    if !from_agg
        && !to_agg
        && cx.type_size(from_ty) == 4
        && cx.type_size(to_ty) == 4
        && let (Some(fp), Some(tp)) =
            (ptr_pointee(cx.types, from_inner), ptr_pointee(cx.types, to_inner))
    {
        return lower_thin_ptr_transmute(cx, from_inner, fp, tp, to_is_raw, val);
    }
    if !from_agg
        && !to_agg
        && let Some(elided) =
            elide_scalar_or_ptr_int_transmute(cx, from_inner, to_inner, to_is_raw, &val)
    {
        return (Vec::new(), elided);
    }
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

fn lower_thin_ptr_transmute(
    cx: &LowerCx<'_>,
    from_inner: TypeId,
    fp: TypeId,
    tp: TypeId,
    to_is_raw: bool,
    val: Expr,
) -> (Vec<Stmt>, Expr) {
    if !cx.byte_set.contains(fp) && cx.byte_set.contains(tp) {
        let align = cx.type_align(tp);
        return (Vec::new(), jsast::rt_call("to_linear", vec![val, jsast::num(align as f64)]));
    }
    if cx.byte_set.contains(fp) && cx.byte_set.contains(tp) {
        let from_scalar = scalar_slot_kind(cx.types, fp);
        let to_scalar = scalar_slot_kind(cx.types, tp);
        if from_scalar.is_none() && to_scalar.is_none() {
            return (Vec::new(), jsast::binary(BinOp::UShr, val, jsast::num(0)));
        }
        if to_scalar.is_none() {
            let align = cx.type_align(tp);
            return (Vec::new(), jsast::rt_call("to_linear", vec![val, jsast::num(align as f64)]));
        }
        if !to_is_raw
            && let Some(kind) = to_scalar
        {
            let from_is_raw = is_raw_ptr(cx.types, from_inner);
            if !from_is_raw && from_scalar == Some(kind) {
                return (Vec::new(), val);
            }
            return (Vec::new(), jsast::rt_call("lin_slot", vec![val, jsast::string(kind)]));
        }
        return (Vec::new(), val);
    }
    if !cx.byte_set.contains(fp) && !cx.byte_set.contains(tp) {
        if matches!(cx.types.get(fp).map(|i| &i.kind), Some(TypeKind::Array { .. }))
            && !matches!(cx.types.get(tp).map(|i| &i.kind), Some(TypeKind::Array { .. }))
        {
            return wrap_array_to_slot(cx, val);
        }
        if !to_is_raw
            && let Some(kind) = scalar_slot_kind(cx.types, tp)
        {
            let from_is_raw = is_raw_ptr(cx.types, from_inner);
            if !from_is_raw && scalar_slot_kind(cx.types, fp) == Some(kind) {
                return (Vec::new(), val);
            }
            return (Vec::new(), jsast::rt_call("lin_slot", vec![val, jsast::string(kind)]));
        }
        return (Vec::new(), val);
    }
    if !to_is_raw
        && let Some(kind) = scalar_slot_kind(cx.types, tp)
    {
        return (Vec::new(), jsast::rt_call("from_handle_slot", vec![val, jsast::string(kind)]));
    }
    let base = if to_is_raw
        && matches!(
            cx.types.get(tp).map(|i| &i.kind),
            Some(
                TypeKind::Scalar(_)
                    | TypeKind::Enum { js_repr: EnumJsRepr::Number, .. }
                    | TypeKind::Ptr { .. }
            )
        )
    {
        val
    } else {
        jsast::rt_call("from_handle", vec![val])
    };
    let from_sz = cx.type_size(fp);
    let to_sz = cx.type_size(tp);
    if from_sz == 1 && to_sz > 1 {
        let tp_inner = peel_transparent(cx.types, tp);
        let mk = if is_big_int(cx.types, tp_inner) {
            jsast::arrow(Vec::new(), jsast::bigint(0u32))
        } else {
            jsast::null()
        };
        return (Vec::new(), jsast::rt_call("unscale", vec![base, jsast::num(to_sz as f64), mk]));
    }
    (Vec::new(), base)
}

fn elide_scalar_or_ptr_int_transmute(
    cx: &LowerCx<'_>,
    from_inner: TypeId,
    to_inner: TypeId,
    to_is_raw: bool,
    val: &Expr,
) -> Option<Expr> {
    if cx.type_size(from_inner) == 4 && cx.type_size(to_inner) == 4 {
        if let (Some(fp), Some(ScalarKind::Int { bits: 32, signed })) =
            (ptr_pointee(cx.types, from_inner), peel_scalar_kind(cx.types, to_inner))
        {
            let encoded = if cx.byte_set.contains(fp) && scalar_slot_kind(cx.types, fp).is_none() {
                jsast::binary(BinOp::UShr, val.clone(), jsast::num(0))
            } else {
                jsast::rt_call("handle_of", vec![val.clone()])
            };
            return Some(if signed {
                jsast::binary(BinOp::BitOr, encoded, jsast::num(0))
            } else {
                encoded
            });
        }
        if let (Some(ScalarKind::Int { bits: 32, .. }), Some(tp)) =
            (peel_scalar_kind(cx.types, from_inner), ptr_pointee(cx.types, to_inner))
        {
            let raw = jsast::binary(BinOp::UShr, val.clone(), jsast::num(0));
            return Some(if cx.byte_set.contains(tp) && scalar_slot_kind(cx.types, tp).is_none() {
                raw
            } else if !to_is_raw
                && let Some(kind) = scalar_slot_kind(cx.types, tp)
            {
                jsast::rt_call("from_handle_slot", vec![raw, jsast::string(kind)])
            } else {
                jsast::rt_call("from_handle", vec![raw])
            });
        }
    }

    let (Some(from_s), Some(to_s)) =
        (peel_scalar_kind(cx.types, from_inner), peel_scalar_kind(cx.types, to_inner))
    else {
        return None;
    };
    if from_s == to_s {
        return Some(val.clone());
    }
    match (from_s, to_s) {
        (ScalarKind::Char, ScalarKind::Int { bits: 32, signed: false })
        | (ScalarKind::Int { bits: 32, signed: false }, ScalarKind::Char) => Some(val.clone()),
        (ScalarKind::Char, ScalarKind::Int { bits: 32, signed: true }) => {
            Some(jsast::binary(BinOp::BitOr, val.clone(), jsast::num(0)))
        }
        (ScalarKind::Int { bits: 32, signed: true }, ScalarKind::Char) => {
            Some(jsast::binary(BinOp::UShr, val.clone(), jsast::num(0)))
        }
        (ScalarKind::Int { bits: b1, .. }, ScalarKind::Int { bits: b2, signed }) if b1 == b2 => {
            Some(mask_scalar(ScalarKind::Int { bits: b2, signed }, val.clone()))
        }
        (ScalarKind::Bool, ScalarKind::Int { bits: 8, .. }) => {
            Some(jsast::cond(val.clone(), jsast::num(1), jsast::num(0)))
        }
        (ScalarKind::Int { bits: 8, .. }, ScalarKind::Bool) => {
            Some(jsast::binary(BinOp::StrictNe, val.clone(), jsast::num(0)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::classify::classify_program;
    use crate::ir::body::*;
    use crate::ir::types::ScalarKind;
    use crate::ir::{ByteSeed, TypeId, TypeInfo, TypeKind, TypeTable};
    use crate::jsast::{self, Style};
    use crate::lower::{LinStaticPool, lower_fn};

    fn render(ir_fn: &IrFn, types: &TypeTable, bs: &crate::classify::ByteSet) -> String {
        let mut pool = LinStaticPool::default();
        let mut zombies = Vec::new();
        let stmt = lower_fn("f$h0", ir_fn, types, bs, &mut pool, &mut zombies);
        jsast::program_to_string_styled(&[stmt], Style::Compact)
    }

    #[test]
    fn byte_ptr_to_object_u32_ptr_calls_unscale_and_slice_to_lin_array_uses_lin_array_view() {
        let mut types = TypeTable::default();
        let u8_ty = TypeId(1);
        let u32_ty = TypeId(2);
        let ptr_u8 = TypeId(3);
        let ptr_u32 = TypeId(4);
        let slice_u32 = TypeId(5);
        let arr7_u32 = TypeId(6);
        let ref_slice = TypeId(7);
        let ref_arr7 = TypeId(8);
        types.insert(u8_ty, TypeInfo { size: 1, align: 1, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 8, signed: false }) });
        types.insert(u32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: false }) });
        types.insert(ptr_u8, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: u8_ty, is_mut: true, is_raw: true } });
        types.insert(ptr_u32, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: u32_ty, is_mut: true, is_raw: true } });
        types.insert(slice_u32, TypeInfo { size: 0, align: 4, is_sized: false, is_zst: false, is_indirect_js: true, kind: TypeKind::Slice(u32_ty) });
        types.insert(arr7_u32, TypeInfo { size: 28, align: 4, is_sized: true, is_zst: false, is_indirect_js: true, kind: TypeKind::Array { elem: u32_ty, len: 7 } });
        types.insert(ref_slice, TypeInfo { size: 8, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: slice_u32, is_mut: false, is_raw: false } });
        types.insert(ref_arr7, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: arr7_u32, is_mut: false, is_raw: false } });
        let bs = classify_program(
            &types,
            &[
                ByteSeed::ByteIntrinsic { ty: u8_ty },
                ByteSeed::PtrCast { from: slice_u32, to: arr7_u32 },
            ],
        );

        let cast_u8_u32 = IrFn {
            arg_count: 1,
            tracks_caller: false,
            locals: vec![
                IrLocal { name: "_0".into(), ty: ptr_u32, is_param: false, bare_borrowed: false, spread_arity: None },
                IrLocal { name: "p".into(), ty: ptr_u8, is_param: true, bare_borrowed: false, spread_arity: None },
            ],
            blocks: vec![IrBlock {
                stmts: vec![IrStmt::Assign {
                    place: IrPlace { local: 0, projections: vec![] },
                    rvalue: IrRvalue::Cast {
                        kind: IrCastKind::PtrToPtr,
                        operand: IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                        from_ty: ptr_u8,
                        to_ty: ptr_u32,
                    },
                }],
                term: IrTerm::Return,
            }],
        };
        let js1 = render(&cast_u8_u32, &types, &bs);
        assert!(js1.contains("__rt.unscale(p,4,null)"), "expected unscale, got: {js1}");

        let slice_to_arr = IrFn {
            arg_count: 1,
            tracks_caller: false,
            locals: vec![
                IrLocal { name: "_0".into(), ty: ref_arr7, is_param: false, bare_borrowed: false, spread_arity: None },
                IrLocal { name: "s".into(), ty: ref_slice, is_param: true, bare_borrowed: false, spread_arity: None },
            ],
            blocks: vec![IrBlock {
                stmts: vec![IrStmt::Assign {
                    place: IrPlace { local: 0, projections: vec![] },
                    rvalue: IrRvalue::Cast {
                        kind: IrCastKind::PtrToPtr,
                        operand: IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                        from_ty: ref_slice,
                        to_ty: ref_arr7,
                    },
                }],
                term: IrTerm::Return,
            }],
        };
        let js2 = render(&slice_to_arr, &types, &bs);
        assert!(
            js2.contains("__rt.lin_array_view(s,7,\"u32\",4)") && js2.contains("__rt.sp_restore($sp)"),
            "expected lin_array_view with sp frame, got: {js2}"
        );
    }
}
