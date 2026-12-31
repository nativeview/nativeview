//! Transmute lowering for the link-time hybrid lowerer, with no-op elision for pointers and
//! compatible scalar JS representations.

#[cfg(test)]
mod tests;

use crate::ir::types::{EnumJsRepr, Int, ScalarKind};
use crate::classify::inline_children;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::jsast::{self, BinOp, Expr, Stmt};
use crate::numeric;

use super::LowerCx;
use super::cast::{convert_ptr_rep, convert_wide_ptr, peel_transparent};
use super::mem::{is_linear_aggregate, load_scalar, store_scalar};
use super::operand::{is_raw_ptr, peel_scalar_kind, ptr_pointee};
use super::place::typed_ptr;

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
    let from_p = ptr_pointee(cx.types, from_inner).map(|p| peel_transparent(cx.types, p));
    let to_p = ptr_pointee(cx.types, to_inner).map(|p| peel_transparent(cx.types, p));
    if !to_is_raw
        && to_p.is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Str)))
    {
        return (Vec::new(), jsast::rt_call("as_str", vec![val]));
    }
    if from_p.is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Str)))
        && to_p.is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Slice(_))))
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
    if let (Some(fp), Some(tp)) = (from_p, to_p)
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
        return lower_thin_ptr_transmute(cx, from_inner, to_inner, fp, tp, val);
    }
    if let Some(res) = transmute_address(cx, "expose", from_ty, to_ty, val.clone()) {
        return res;
    }
    if !from_agg
        && !to_agg
        && let Some(elided) = elide_dyn_fat_pair_transmute(cx, from_inner, to_inner, &val)
    {
        return (Vec::new(), elided);
    }
    if !from_agg
        && !to_agg
        && let Some(from) = peel_scalar_kind(cx.types, from_inner)
    {
        let to = peel_scalar_kind(cx.types, to_inner);
        if let Some(value) = to.and_then(|to| numeric::transmute(from, to, val.clone())) {
            return (Vec::new(), value);
        }
        if let Some(value) =
            from.int().and_then(|from| elide_niche_enum_transmute(cx, from, to_inner, &val))
        {
            return (Vec::new(), value);
        }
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
    to_inner: TypeId,
    fp: TypeId,
    tp: TypeId,
    val: Expr,
) -> (Vec<Stmt>, Expr) {
    let from_is_raw = is_raw_ptr(cx.types, from_inner);
    let to_is_raw = is_raw_ptr(cx.types, to_inner);
    if peel_transparent(cx.types, fp) == peel_transparent(cx.types, tp) {
        // One place either way.
        return match (from_is_raw, to_is_raw) {
            (false, true) if is_object(cx, fp) => (Vec::new(), jsast::rt_call("unref", vec![val])),
            (true, false) if is_object(cx, fp) => {
                (Vec::new(), jsast::rt_call("tail_rec", vec![val]))
            }
            _ => (Vec::new(), val),
        };
    }
    // Between a struct and another one it is the place that is cast, and a reference is the object.
    if cx.is_zst(fp) || cx.is_zst(tp) || !is_object(cx, fp) || !is_object(cx, tp) {
        return convert_ptr_rep(cx, Some(fp), Some(tp), to_inner, val);
    }
    let raw = if from_is_raw { val.clone() } else { jsast::rt_call("unref", vec![val.clone()]) };
    let (pre, cast) = convert_ptr_rep(cx, Some(fp), Some(tp), to_inner, raw.clone());
    let cast = match to_is_raw {
        true => cast,
        false if !from_is_raw && cast == raw => val,
        false => jsast::rt_call("tail_rec", vec![cast]),
    };
    (pre, cast)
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
            Some(s @ ScalarKind::Int(Int { bits: 32, .. })) => Some(s),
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
        return Some(jsast::bind_once(val.clone(), || cx.fresh_temp_name(), |p| {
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
        return Some(jsast::bind_once(val.clone(), || cx.fresh_temp_name(), |p| {
            let w0 = scalars[0].wrap(
                jsast::rt_call("object_handle", vec![jsast::member(p.clone(), "ptr")]),
            );
            let w1 = scalars[1].wrap(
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

/// Elides `transmute::<uN, Option<NonZero<uN>>>(v)` (and similar single-niche scalar-to-enum
/// transmutes when the enum is in the Object model) into a direct JS ternary with zero `sp_alloc`.
fn elide_niche_enum_transmute(
    cx: &LowerCx<'_>,
    from: Int,
    to_inner: TypeId,
    val: &Expr,
) -> Option<Expr> {
    use crate::ir::types::EnumByteLayout;

    if cx.byte_set.contains(to_inner) {
        return None;
    }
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
        ..
    }) = cx.types.get(to_inner).map(|i| &i.kind)
    else {
        return None;
    };
    if u16::from(*tag_size) * 8 != from.bits || niche_start != niche_end {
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
    if peel_scalar_kind(cx.types, sole_field.ty)? != ScalarKind::Int(from) {
        return None;
    }
    let niche_lit = from.literal(*niche_value_start);
    let tk = crate::value::tag_key();
    let empty_tag = crate::value::tag_literal(&empty_v.name, *niche_start);
    let payload_tag = crate::value::tag_literal(&payload_v.name, *untagged_variant);
    let empty_expr = if *fieldless {
        empty_tag
    } else {
        jsast::object_of(vec![(tk, empty_tag)])
    };
    let field_name = sole_field.name.clone();
    Some(jsast::bind_once(val.clone(), || cx.fresh_temp_name(), |bound| {
        let filled_expr = jsast::object(vec![
            (tk.to_owned(), payload_tag),
            (field_name, bound.clone()),
        ]);
        jsast::cond(jsast::binary(BinOp::StrictEq, bound, niche_lit), empty_expr, filled_expr)
    }))
}

/// Between a thin pointer and a type of its size that holds none, like `usize` or
/// `Option<NonZero<usize>>`: to such a type, the word of a pointer is its address (`cast::address`).
pub(super) fn transmute_address(
    cx: &LowerCx<'_>,
    helper: &str,
    from_ty: TypeId,
    to_ty: TypeId,
    val: Expr,
) -> Option<(Vec<Stmt>, Expr)> {
    const WORD: ScalarKind = ScalarKind::Int(Int::U32);
    if cx.type_size(from_ty) != 4 || cx.type_size(to_ty) != 4 {
        return None;
    }
    let (from, to) = (peel_transparent(cx.types, from_ty), peel_transparent(cx.types, to_ty));
    let unsigned = |word| jsast::binary(BinOp::UShr, word, jsast::num(0));
    let slot = || cx.temp(jsast::rt_call("sp_alloc", vec![jsast::num(4), jsast::num(4)]));
    let is_in_memory = |ty| is_linear_aggregate(cx.types, cx.byte_set, ty);
    if let Some(pointee) = ptr_pointee(cx.types, from)
        && !holds_pointer(cx.types, to)
    {
        let address = if cx.byte_set.contains(pointee) {
            jsast::rt_call("addr", vec![val, jsast::num(1)])
        } else {
            super::cast::address(cx, helper, val, pointee)
        };
        if let Some(kind) = peel_scalar_kind(cx.types, to) {
            return Some((Vec::new(), numeric::transmute(WORD, kind, address)?));
        }
        if let Some(value) = elide_niche_enum_transmute(cx, Int::U32, to, &address) {
            return Some((Vec::new(), value));
        }
        let (bind, at) = slot();
        let pre = vec![bind, store_scalar(WORD, at.clone(), address)];
        return Some((pre, if is_in_memory(to_ty) { at } else { cx.load_linear(to_ty, at) }));
    }
    let pointee = ptr_pointee(cx.types, to).filter(|_| !holds_pointer(cx.types, from))?;
    let mut pre = Vec::new();
    let word = if let Some(kind) = peel_scalar_kind(cx.types, from) {
        numeric::transmute(kind, WORD, val)?
    } else if is_in_memory(from_ty) {
        load_scalar(WORD, val)
    } else {
        let (bind, at) = slot();
        pre.push(bind);
        pre.extend(cx.store_linear(from_ty, at.clone(), val));
        load_scalar(WORD, at)
    };
    let word = unsigned(word);
    let pointer = if cx.byte_set.contains(pointee) {
        let align = cx.type_align(pointee).max(1);
        jsast::rt_call("lin_from_addr", vec![word, jsast::num(f64::from(align))])
    } else {
        let named = super::cast::from_addr(cx, jsast::rt_call("from_handle", vec![word]), pointee);
        let is_raw = is_raw_ptr(cx.types, to);
        let typed = typed_ptr(cx, named, pointee, is_raw);
        if is_raw || !is_object(cx, pointee) {
            typed
        } else {
            jsast::rt_call("tail_rec", vec![typed])
        }
    };
    Some((pre, pointer))
}

/// Whether a `ty` is an object, which is what a reference to it is, too.
fn is_object(cx: &LowerCx<'_>, ty: TypeId) -> bool {
    !cx.byte_set.contains(ty) && cx.types.get(ty).is_some_and(|i| i.is_indirect_js && i.is_sized)
}

/// Whether some of the bytes of a `ty` are, or could be, those of a pointer.
fn holds_pointer(types: &TypeTable, ty: TypeId) -> bool {
    types.get(ty).is_none_or(|info| match info.kind {
        TypeKind::Ptr { .. } | TypeKind::Opaque => true,
        _ => inline_children(info).into_iter().any(|child| holds_pointer(types, child)),
    })
}
