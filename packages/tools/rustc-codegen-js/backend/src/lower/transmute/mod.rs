//! Transmute lowering for the link-time hybrid lowerer, with no-op elision for pointers and
//! compatible scalar JS representations.

#[cfg(test)]
mod tests;

use crate::ir::types::{EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::cast::{convert_wide_ptr, is_big_int, peel_transparent, wrap_array_to_slot};
use super::mem::is_linear_aggregate;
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
        && let Some(elided) = elide_dyn_fat_pair_transmute(cx, from_inner, to_inner, &val)
    {
        return (Vec::new(), elided);
    }
    if !from_agg
        && !to_agg
        && let Some(elided) =
            elide_niche_enum_transmute(cx, from_inner, to_inner, &val)
    {
        return (Vec::new(), elided);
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
        (true, false) => (Vec::new(), cx.load_linear(to_ty, val)),
        (false, true) => {
            let size = cx.type_size(to_ty).max(1);
            let align = cx.type_align(to_ty);
            let (bind, addr) = cx.temp(jsast::rt_call(
                "sp_alloc",
                vec![jsast::num(size as f64), jsast::num(align as f64)],
            ));
            let mut pre = vec![bind];
            pre.extend(cx.store_linear(from_ty, addr.clone(), val));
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
            pre.extend(cx.store_linear(from_ty, addr.clone(), val));
            let loaded = cx.load_linear(to_ty, addr);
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
        let from_sz = cx.type_size(fp);
        let to_sz = cx.type_size(tp);
        if from_sz == 1 && to_sz > 1 {
            let tp_inner = peel_transparent(cx.types, tp);
            let mk = if is_big_int(cx.types, tp_inner) {
                jsast::arrow(Vec::new(), jsast::bigint(0u32))
            } else {
                jsast::null()
            };
            let unscaled = jsast::rt_call("unscale", vec![val, jsast::num(to_sz as f64), mk]);
            if !to_is_raw
                && let Some(kind) = scalar_slot_kind(cx.types, tp)
            {
                return (Vec::new(), jsast::rt_call("lin_slot", vec![unscaled, jsast::string(kind)]));
            }
            return (Vec::new(), unscaled);
        }
        if from_sz > 1
            && to_sz == 1
            && cx.types.get(fp).is_some_and(|i| !i.is_indirect_js)
        {
            return (Vec::new(), jsast::rt_call("scale", vec![val, jsast::num(from_sz as f64)]));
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
    let tp_is_zst_enum = super::mem::is_zst_only_tag_enum(cx.types, tp);
    if !to_is_raw
        && tp_is_zst_enum
        && let Some(view) = cx.zst_tag_enum_view(tp, jsast::rt_call("from_handle", vec![val.clone()]))
    {
        return (Vec::new(), view);
    }
    let base = if to_is_raw
        && (tp_is_zst_enum
            || matches!(
                cx.types.get(tp).map(|i| &i.kind),
                Some(
                    TypeKind::Scalar(_)
                        | TypeKind::Enum { js_repr: EnumJsRepr::Number, .. }
                        | TypeKind::Ptr { .. }
                )
            ))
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

/// Elides `transmute::<(usize, usize), &dyn Trait>` and `&dyn Trait -> (usize, usize)` (and
/// `Box<dyn Trait>` / 2-word struct equivalents) via `from_handle` / `handle_of` with zero `sp_alloc`.
fn elide_dyn_fat_pair_transmute(
    cx: &LowerCx<'_>,
    from_inner: TypeId,
    to_inner: TypeId,
    val: &Expr,
) -> Option<Expr> {
    if cx.type_size(from_inner) != 8 || cx.type_size(to_inner) != 8 {
        return None;
    }
    let is_dyn = |ty: TypeId| {
        ptr_pointee(cx.types, ty)
            .and_then(|p| cx.types.get(p))
            .is_some_and(|i| matches!(i.kind, TypeKind::DynTrait))
    };
    let word_pair = |ty: TypeId| -> Option<(Option<[String; 2]>, [ScalarKind; 2])> {
        let info = cx.types.get(ty)?;
        let is_word = |ft: TypeId| match peel_scalar_kind(cx.types, ft) {
            Some(s @ ScalarKind::Int { bits: 32, .. }) => Some(s),
            _ => None,
        };
        match &info.kind {
            TypeKind::Tuple { fields } => {
                let live: Vec<_> = fields
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| !cx.is_zst(f.ty))
                    .collect();
                if live.len() == 2 && live[0].0 == 0 && live[1].0 == 1 {
                    return Some((None, [is_word(live[0].1.ty)?, is_word(live[1].1.ty)?]));
                }
                None
            }
            TypeKind::Array { elem, len: 2 } => {
                let s = is_word(*elem)?;
                Some((None, [s, s]))
            }
            TypeKind::Struct { fields, transparent_field: None, .. } => {
                let live: Vec<_> = fields.iter().filter(|f| !cx.is_zst(f.ty)).collect();
                if live.len() == 2 {
                    return Some((
                        Some([live[0].name.clone(), live[1].name.clone()]),
                        [is_word(live[0].ty)?, is_word(live[1].ty)?],
                    ));
                }
                None
            }
            _ => None,
        }
    };
    if is_dyn(to_inner)
        && let Some((keys, _)) = word_pair(from_inner)
    {
        return Some(bind_val(cx, val.clone(), |p| {
            let r0 = match &keys {
                Some(k) => jsast::member(p.clone(), k[0].clone()),
                None => jsast::index(p.clone(), jsast::num(0)),
            };
            let r1 = match &keys {
                Some(k) => jsast::member(p, k[1].clone()),
                None => jsast::index(p, jsast::num(1)),
            };
            jsast::object_of(vec![
                ("ptr", jsast::rt_call("from_handle", vec![r0])),
                ("meta", jsast::rt_call("from_handle", vec![r1])),
            ])
        }));
    }
    if is_dyn(from_inner)
        && let Some((keys, scalars)) = word_pair(to_inner)
    {
        return Some(bind_val(cx, val.clone(), |p| {
            let w0 = mask_scalar(
                scalars[0],
                jsast::rt_call("handle_of", vec![jsast::member(p.clone(), "ptr")]),
            );
            let w1 = mask_scalar(
                scalars[1],
                jsast::rt_call("handle_of", vec![jsast::member(p, "meta")]),
            );
            match keys {
                Some([k0, k1]) => jsast::object(vec![(k0, w0), (k1, w1)]),
                None => jsast::array(vec![w0, w1]),
            }
        }));
    }
    None
}

fn bind_val(cx: &LowerCx<'_>, value: Expr, build: impl FnOnce(Expr) -> Expr) -> Expr {
    if matches!(value, Expr::Ident(_) | Expr::Num(_) | Expr::BigInt(_) | Expr::Bool(_)) {
        return build(value);
    }
    let tmp = jsast::id(cx.fresh_temp_name());
    jsast::seq(vec![jsast::assign(tmp.clone(), value), build(tmp)])
}

/// Elides `transmute::<uN, Option<NonZero<uN>>>(v)` (and similar single-niche scalar-to-enum
/// transmutes when the enum is in the Object model) into a direct JS ternary with zero `sp_alloc`.
fn elide_niche_enum_transmute(
    cx: &LowerCx<'_>,
    from_inner: TypeId,
    to_inner: TypeId,
    val: &Expr,
) -> Option<Expr> {
    use crate::ir::types::EnumByteLayout;

    if cx.byte_set.contains(to_inner) {
        return None;
    }
    let Some(ScalarKind::Int { bits, .. }) = peel_scalar_kind(cx.types, from_inner) else {
        return None;
    };
    let Some(TypeKind::Enum {
        js_repr: EnumJsRepr::Tag { fieldless },
        byte_layout:
            EnumByteLayout::Niche {
                tag_size,
                untagged_variant,
                niche_start,
                niche_end,
                niche_value_start,
                ..
            },
        variants,
    }) = cx.types.get(to_inner).map(|i| &i.kind)
    else {
        return None;
    };
    if u16::from(*tag_size) * 8 != bits || niche_start != niche_end {
        return None;
    }
    let empty_v = variants.get(*niche_start as usize)?;
    if empty_v.fields.iter().any(|f| !cx.is_zst(f.ty)) {
        return None;
    }
    let payload_v = variants.get(*untagged_variant as usize)?;
    let mut live = payload_v.fields.iter().filter(|f| !cx.is_zst(f.ty));
    let sole_field = live.next()?;
    if live.next().is_some() {
        return None;
    }
    if peel_scalar_kind(cx.types, sole_field.ty)? != peel_scalar_kind(cx.types, from_inner)? {
        return None;
    }
    let niche_lit = super::mem::int_lit(bits, *niche_value_start);
    let int_tags = crate::value::use_int_tags();
    let tk = crate::value::tag_key();
    let empty_tag = if int_tags {
        jsast::num(f64::from(*niche_start))
    } else {
        jsast::string(empty_v.name.clone())
    };
    let payload_tag = if int_tags {
        jsast::num(f64::from(*untagged_variant))
    } else {
        jsast::string(payload_v.name.clone())
    };
    let empty_expr = if *fieldless {
        empty_tag
    } else {
        jsast::object_of(vec![(tk, empty_tag)])
    };
    let field_name = sole_field.name.clone();
    Some(bind_val(cx, val.clone(), |bound| {
        let filled_expr = jsast::object(vec![
            (tk.to_owned(), payload_tag),
            (field_name, bound.clone()),
        ]);
        jsast::cond(jsast::binary(BinOp::StrictEq, bound, niche_lit), empty_expr, filled_expr)
    }))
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
        (ScalarKind::Float { bits: 32 }, ScalarKind::Int { bits: 32, signed }) => {
            Some(jsast::rt_call(if signed { "f32_i32" } else { "f32_u32" }, vec![val.clone()]))
        }
        (ScalarKind::Int { bits: 32, .. }, ScalarKind::Float { bits: 32 }) => {
            Some(jsast::rt_call("u32_f32", vec![val.clone()]))
        }
        (ScalarKind::Float { bits: 64 }, ScalarKind::Int { bits: 64, signed }) => {
            Some(jsast::rt_call(if signed { "f64_i64" } else { "f64_u64" }, vec![val.clone()]))
        }
        (ScalarKind::Int { bits: 64, .. }, ScalarKind::Float { bits: 64 }) => {
            Some(jsast::rt_call("u64_f64", vec![val.clone()]))
        }
        _ => None,
    }
}
