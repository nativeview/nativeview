//! Cast, unsizing, and transmute lowering for the link-time hybrid lowerer.

mod unsize;

pub(super) use unsize::smart_ptr_pointee;
pub(super) use crate::classify::peel_transparent_id as peel_transparent;

use crate::ir::body::*;
use crate::ir::types::{Int, ScalarKind};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};
use crate::numeric;

use super::LowerCx;
use super::operand::{elem_type, is_raw_ptr, peel_scalar_kind, ptr_pointee};
use super::consts::{header_value, shape, zero_factory};
use super::place::typed_ptr;
use super::transmute::lower_transmute;
use unsize::lower_unsize;

pub(super) fn lower_cast(
    cx: &LowerCx<'_>,
    kind: &IrCastKind,
    from_ty: TypeId,
    to_ty: TypeId,
    val: Expr,
) -> (Vec<Stmt>, Expr) {
    match kind {
        IrCastKind::Transmute => lower_transmute(cx, from_ty, to_ty, val),
        IrCastKind::OwnStr => (Vec::new(), jsast::rt_call("str_own", vec![val])),
        IrCastKind::PtrToPtr | IrCastKind::MutToConstPointer | IrCastKind::FnPtrToPtr => {
            let from_p = ptr_pointee(cx.types, from_ty);
            let to_p = ptr_pointee(cx.types, to_ty);
            let from_peeled = from_p.map(|p| peel_transparent(cx.types, p));
            let to_peeled = to_p.map(|p| peel_transparent(cx.types, p));
            let to_is_raw_or_mut = matches!(
                cx.types.get(to_ty).map(|i| &i.kind),
                Some(TypeKind::Ptr { is_raw: true, .. } | TypeKind::Ptr { is_mut: true, .. })
            );
            if !to_is_raw_or_mut
                && to_peeled
                    .is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Str)))
            {
                return (Vec::new(), jsast::rt_call("as_str", vec![val]));
            }
            if from_peeled
                .is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Str)))
                && to_peeled.is_some_and(|p| {
                    matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Slice(_)))
                })
            {
                return (Vec::new(), jsast::rt_call("str_bytes", vec![val]));
            }
            // Wide-to-wide pointer cast between slice/str (`{ buf, off, len }`) and
            // unsized-tail struct (`{ ptr, meta }`), e.g. `Arc::allocate_for_slice_in`
            // casting `*mut [T]` to `*mut ArcInner<[T]>`.
            if cx.type_size(from_ty) == 8
                && cx.type_size(to_ty) == 8
                && let Some(res) = convert_wide_ptr(cx, from_p, to_p, &val)
            {
                return res;
            }
            // Wide-to-thin pointer cast (`*const [T] as *const T`, `*const [u32] as *const u8`,
            // `*const dyn Tr as *const ()`): extract the thin data pointer and unwrap a slice's
            // element type so subsequent `scale` / `unscale` / `to_linear` checks see `T`, not `[T]`.
            let (val, from_p) = if cx.type_size(from_ty) == 8 && cx.type_size(to_ty) == 4 {
                let shape = from_p.map(|ty| peel_transparent(cx.types, ty));
                if let Some(layout) = shape.and_then(|ty| crate::ptr::DstLayout::get(cx.types, ty))
                    && layout.is_dyn()
                    && let Some(target) = to_p.map(|ty| peel_transparent(cx.types, ty))
                {
                    let byte = matches!(
                        cx.types.get(target).map(|i| &i.kind),
                        Some(TypeKind::Scalar(ScalarKind::Int(Int { bits: 8, signed: false })))
                    );
                    if byte || cx.is_zst(target) {
                        let (bind, tmp) = cx.temp(val);
                        let result = if byte { layout.bytes(tmp) } else { layout.erase(tmp) };
                        return (vec![bind], result);
                    }
                }
                match shape.and_then(|p| cx.types.get(p)).map(|i| &i.kind) {
                    Some(TypeKind::Slice(elem)) => {
                        let elem = *elem;
                        let thin = if cx.byte_set.contains(elem)
                            || (from_p.is_some_and(|fp| cx.byte_set.contains(fp))
                                && to_p.is_some_and(|tp| cx.byte_set.contains(tp)))
                        {
                            jsast::rt_call("ptr_off", vec![val])
                        } else {
                            let mut args = vec![val];
                            // A slice of bytes is a view of them already.
                            args.extend(cx.elem_kind(elem).filter(|k| *k != jsast::string("u8")));
                            jsast::rt_call("slice_ptr", args)
                        };
                        (thin, Some(elem))
                    }
                    Some(TypeKind::Str) => {
                        let thin = if from_p.is_some_and(|fp| cx.byte_set.contains(fp))
                            && to_p.is_some_and(|tp| cx.byte_set.contains(tp))
                        {
                            jsast::rt_call("ptr_off", vec![val])
                        } else {
                            jsast::rt_call("slice_ptr", vec![val])
                        };
                        (thin, from_p)
                    }
                    // `DynTrait` data half is the concrete reference form (bare JS object for
                    // Object-model aggregates, linear address for `ByteSet` types): `__rt.unref`
                    // boxes bare JS objects into `{ buf, off }` while passing linear addresses
                    // and existing slots through unchanged.
                    Some(TypeKind::DynTrait) if to_p.is_none_or(|tp| !cx.byte_set.contains(tp)) => {
                        (jsast::rt_call("unref", vec![jsast::member(val, "ptr")]), from_p)
                    }
                    // Unsized-tail structs (`RcInner<dyn Any>`, `ArcInner<[T]>`) and linear `DynTrait`.
                    _ => (jsast::member(val, "ptr"), from_p),
                }
            } else {
                (val, from_p)
            };
            convert_ptr_rep(cx, from_p, to_p, to_ty, val)
        }
        IrCastKind::PointerExposeProvenance => {
            let from_p = ptr_pointee(cx.types, from_ty);
            let addr = if from_p.is_some_and(|p| cx.byte_set.contains(p)) {
                jsast::binary(BinOp::UShr, val, jsast::num(0))
            } else {
                from_p.map_or(val.clone(), |pointee| addr(cx, val, pointee))
            };
            let to = peel_scalar_kind(cx.types, to_ty).and_then(ScalarKind::int);
            (Vec::new(), numeric::resize(Int::U32, to.unwrap_or(Int::U32), addr))
        }
        IrCastKind::PointerWithExposedProvenance => {
            let from = peel_scalar_kind(cx.types, from_ty).and_then(ScalarKind::int);
            let u = numeric::resize(from.unwrap_or(Int::U32), Int::U32, val);
            let to_p = ptr_pointee(cx.types, to_ty);
            if let Some(pointee) = to_p.filter(|p| !cx.byte_set.contains(*p)) {
                (Vec::new(), from_addr(cx, u, pointee))
            } else {
                (Vec::new(), u)
            }
        }
        IrCastKind::IntToInt
        | IrCastKind::IntToFloat
        | IrCastKind::FloatToFloat
        | IrCastKind::FloatToInt => {
            let expr = peel_scalar_kind(cx.types, from_ty)
                .zip(peel_scalar_kind(cx.types, to_ty))
                .and_then(|(from, to)| numeric::cast(from, to, val))
                .unwrap_or_else(|| cx.zombie(format!("`{kind:?}` of something else than scalars")));
            (Vec::new(), expr)
        }
        IrCastKind::ReifyFnPointer(name) => (Vec::new(), jsast::id(name.as_str())),
        IrCastKind::ClosureFnPointer(name) => (
            Vec::new(),
            jsast::arrow(
                vec!["...$a".to_owned()],
                jsast::call(jsast::id(name.as_str()), vec![jsast::undefined(), jsast::id("...$a")]),
            ),
        ),
        IrCastKind::ArrayToPointer => {
            let pointee = |ty| ptr_pointee(cx.types, ty);
            convert_ptr_rep(cx, pointee(from_ty), pointee(to_ty), to_ty, val)
        }
        IrCastKind::Unsize { vtable } => {
            lower_unsize(cx, val, from_ty, to_ty, vtable.as_ref())
        }
        IrCastKind::Unsupported(msg) => (Vec::new(), cx.zombie(msg.clone())),
    }
}

pub(super) fn convert_wide_ptr(
    cx: &LowerCx<'_>,
    from_p: Option<TypeId>,
    to_p: Option<TypeId>,
    val: &Expr,
) -> Option<(Vec<Stmt>, Expr)> {
    let from_p = from_p.map(|ty| peel_transparent(cx.types, ty));
    let to_p = to_p.map(|ty| peel_transparent(cx.types, ty));
    if let Some(layout) = from_p.and_then(|ty| crate::ptr::DstLayout::get(cx.types, ty))
        && let Some(target) = to_p.and_then(|ty| crate::ptr::DstLayout::get(cx.types, ty))
        && layout.same_elements(&target)
        && (layout.is_dyn() || layout.has_header() && target.has_header())
    {
        let (bind, tmp) = cx.temp(val.clone());
        return Some((vec![bind], layout.wide_cast(tmp, &target)));
    }
    let from_is_slice = from_p.is_some_and(|p| {
        matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Slice(_) | TypeKind::Str))
    });
    let to_is_slice = to_p.is_some_and(|p| {
        matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Slice(_) | TypeKind::Str))
    });
    if from_is_slice && !to_is_slice {
        let (bind, tmp) = cx.temp(val.clone());
        if let Some(target) = to_p.filter(|&ty| !cx.byte_set.contains(ty))
            && let Some(stride) = crate::ptr::DstLayout::get(cx.types, target)
                .filter(crate::ptr::DstLayout::has_header)
                .and_then(|layout| layout.stride())
        {
            let mut path = Vec::new();
            let header = header_value(cx.types, target, &mut path);
            let len = jsast::member(tmp.clone(), "len");
            let reshaped =
                crate::alloc_support::retype_rc(header, path, tmp, u64::from(stride), len);
            return Some((vec![bind], reshaped));
        }
        let ptr_expr = if let Some(tp) = to_p
            && cx.byte_set.contains(tp)
        {
            let elem = from_p.and_then(|p| elem_type(cx.types, peel_transparent(cx.types, p)));
            to_linear(cx, tmp.clone(), elem, tp)
        } else {
            jsast::rt_call("slice_ptr", vec![tmp.clone()])
        };
        return Some((
            vec![bind],
            jsast::object_of(vec![("ptr", ptr_expr), ("meta", jsast::member(tmp, "len"))]),
        ));
    }
    if from_is_slice && to_is_slice {
        let elem = |ty: Option<TypeId>| match ty.and_then(|p| cx.types.get(p)).map(|i| &i.kind) {
            Some(TypeKind::Slice(elem)) => Some(*elem),
            _ => None,
        };
        let (from_elem, to_elem) = (elem(from_p), elem(to_p));
        let from_kind = from_elem.and_then(|elem| cx.elem_kind(elem));
        let Some(to_kind) = to_elem.and_then(|elem| cx.elem_kind(elem)) else {
            let (from, to) = from_elem.zip(to_elem)?;
            let is_view = !cx.byte_set.contains(to) && crate::ptr::are_named_apart(cx.types, from, to);
            return is_view.then(|| reproject(cx, from, to, val))?;
        };
        if from_kind.as_ref() == Some(&to_kind) {
            return None;
        }
        let from_kind = from_kind.unwrap_or_else(jsast::undefined);
        return Some((Vec::new(), jsast::rt_call("recast", vec![val.clone(), from_kind, to_kind])));
    }
    if !from_is_slice && to_is_slice {
        let (bind, tmp) = cx.temp(val.clone());
        let mut args = vec![jsast::member(tmp.clone(), "ptr"), jsast::member(tmp, "meta")];
        if let Some(TypeKind::Slice(elem)) = to_p.and_then(|p| cx.types.get(p)).map(|i| &i.kind) {
            args.extend(cx.elem_kind(*elem));
        }
        return Some((vec![bind], jsast::rt_call("slice", args)));
    }
    None
}

pub(super) fn convert_ptr_rep(
    cx: &LowerCx<'_>,
    from_p: Option<TypeId>,
    to_p: Option<TypeId>,
    to_ty: TypeId,
    val: Expr,
) -> (Vec<Stmt>, Expr) {
    match (from_p, to_p) {
        (Some(fp), Some(tp)) if cx.byte_set.contains(fp) && cx.byte_set.contains(tp) => {
            (Vec::new(), val)
        }
        (Some(fp), Some(tp)) if !cx.byte_set.contains(fp) && cx.byte_set.contains(tp) => {
            let align = cx.type_align(tp).max(1);
            let from_sz = cx.type_size(fp);
            let kind = cx.elem_kind(fp);
            if kind.is_none() && from_sz > 1 {
                let (bind_src, src_id) = cx.temp(val);
                let (bind_addr, addr_id) = cx.temp(jsast::rt_call(
                    "try_linear",
                    vec![src_id.clone(), jsast::num(align as f64)],
                ));
                let cell_val = jsast::rt_call("tail_rec", vec![src_id]);
                let size = from_sz.max(cx.type_size(tp)).max(1);
                // On the heap: the pointer may outlive the frame.
                let mut pack = vec![jsast::assign_stmt(
                    addr_id.clone(),
                    jsast::rt_call(
                        "lin_alloc",
                        vec![jsast::num(size as f64), jsast::num(align as f64)],
                    ),
                )];
                pack.extend(cx.store_linear(fp, addr_id.clone(), cell_val));
                let cond = jsast::binary(BinOp::Lt, addr_id.clone(), jsast::num(0));
                (vec![bind_src, bind_addr, Stmt::If(cond, pack, None)], addr_id)
            } else {
                (Vec::new(), to_linear(cx, val, Some(fp), tp))
            }
        }
        // An address in linear memory, which is the pointer as soon as it knows its pointee.
        (Some(fp), Some(tp)) if cx.byte_set.contains(fp) => {
            let is_array = matches!(cx.types.get(tp).map(|i| &i.kind), Some(TypeKind::Array { .. }));
            if cx.type_size(to_ty) == 8 || is_array || cx.elem_kind(tp).is_some() {
                return (Vec::new(), typed_ptr(cx, val, tp, is_raw_ptr(cx.types, to_ty)));
            }
            let base = jsast::rt_call("from_handle", vec![val]);
            let to_sz = cx.type_size(tp);
            if cx.type_size(fp) == 1 && to_sz > 1 {
                (Vec::new(), unscale(cx, base, fp, tp))
            } else {
                (Vec::new(), base)
            }
        }
        // A pointer to nothing is what a reference to the pointee it had is, so that it can be handed
        // to code that expects one; see `ptr::cast`.
        (Some(fp), Some(tp)) if cx.is_zst(tp) && !cx.is_zst(fp) && cx.type_size(to_ty) == 4 => {
            let mut unit = peel_transparent(cx.types, fp);
            let mut is_array = false;
            while let Some(elem) = elem_type(cx.types, unit) {
                (unit, is_array) = (peel_transparent(cx.types, elem), true);
            }
            let size = cx.type_size(unit);
            let is_indirect = cx.types.get(fp).is_some_and(|i| i.is_indirect_js);
            let reference = if is_indirect {
                jsast::rt_call("tail_rec", vec![val, jsast::num(f64::from(size))])
            } else {
                val
            };
            let kind = cx.elem_kind(unit);
            let is_marked = !is_indirect || (is_array && kind.is_some());
            let size = if is_marked { u64::from(size) } else { 0 };
            (Vec::new(), crate::ptr::erase(reference, size, kind))
        }
        (Some(fp), Some(tp)) if cx.is_zst(fp) => {
            if let Some(kind) = cx.elem_kind(tp) {
                return (Vec::new(), crate::ptr::unerase_scalar(val, kind));
            }
            let is_object = cx.types.get(tp).is_some_and(|i| i.is_indirect_js && i.is_sized);
            if !is_object || !is_raw_ptr(cx.types, to_ty) {
                return (Vec::new(), val);
            }
            let kind = cx.types.get(peel_transparent(cx.types, tp)).map(|i| &i.kind);
            if let Some(TypeKind::Array { elem, len }) = kind
                && let Some(kind) = cx.elem_kind(*elem)
            {
                return (Vec::new(), crate::ptr::unerase_array(val, *len, kind));
            }
            (Vec::new(), crate::ptr::thin(val, u64::from(cx.type_size(tp)), shape(cx.types, tp), None))
        }
        (Some(fp), Some(tp)) => {
            // A transparent wrapper is what it wraps: `*mut MaybeUninit<[T; N]>` is a pointer to an
            // array.
            let (fp, tp) = (peel_transparent(cx.types, fp), peel_transparent(cx.types, tp));
            let from_sz = cx.type_size(fp);
            let to_sz = cx.type_size(tp);
            if let Some(TypeKind::Array { elem, len }) = cx.types.get(tp).map(|i| &i.kind)
                && let Some(elems) = if fp == peel_transparent(cx.types, *elem) {
                    Some(val.clone())
                } else {
                    scalar_cast(cx, val.clone(), fp, *elem)
                }
            {
                let mut args = vec![elems, jsast::num(*len as f64)];
                args.extend(cx.elem_kind(*elem));
                (Vec::new(), jsast::rt_call("window", args))
            } else if let Some(TypeKind::Array { elem, .. }) = cx.types.get(fp).map(|i| &i.kind)
                && !matches!(cx.types.get(tp).map(|i| &i.kind), Some(TypeKind::Array { .. }))
            {
                let mut args = vec![val];
                args.extend(cx.elem_kind(*elem));
                let first = jsast::rt_call("unwindow", args);
                if peel_transparent(cx.types, *elem) == tp {
                    (Vec::new(), first)
                } else {
                    convert_ptr_rep(cx, Some(*elem), Some(tp), to_ty, first)
                }
            } else if let Some(reproj) = reproject(cx, fp, tp, &val).filter(|_| fp != tp) {
                reproj
            } else if let Some(cast) = scalar_cast(cx, val.clone(), fp, tp) {
                (Vec::new(), cast)
            } else if from_sz == 1 && to_sz > 1 {
                (Vec::new(), unscale(cx, val, fp, tp))
            } else if to_sz == 1 && from_sz > 1 && cx.types.get(tp).is_some_and(|i| !i.is_indirect_js) {
                // An aggregate has no kind, but it has a first byte.
                (Vec::new(), jsast::rt_call("scale", vec![val, jsast::num(f64::from(from_sz))]))
            } else if cx.type_size(to_ty) == 4
                && fp != tp
            {
                // One place, looked at as a different type.
                (Vec::new(), typed_ptr(cx, val, tp, is_raw_ptr(cx.types, to_ty)))
            } else {
                (Vec::new(), val)
            }
        }
        _ => (Vec::new(), val),
    }
}

/// The address of what the pointer `value` to a `from` names, for a pointer to a `to` that lives in
/// linear memory. Everything it can reach moves there, if it is not there already.
fn to_linear(cx: &LowerCx<'_>, value: Expr, from: Option<TypeId>, to: TypeId) -> Expr {
    let mut args = vec![value, jsast::num(cx.type_align(to).max(1) as f64)];
    args.extend(from.and_then(|ty| cx.elem_kind(ty)).filter(|kind| *kind != jsast::string("u8")));
    jsast::rt_call("to_linear", args)
}

/// `ptr::recast` between two types that both have an element kind.
fn scalar_cast(cx: &LowerCx<'_>, value: Expr, from: TypeId, to: TypeId) -> Option<Expr> {
    let from_kind = cx.elem_kind(from)?;
    let to_kind = cx.elem_kind(to)?;
    let size = |ty| u64::from(cx.type_size(ty));
    let zero = || zero_factory(cx.types, to);
    Some(crate::ptr::recast(value, (from_kind, size(from)), (to_kind, size(to)), zero))
}

/// The address of what the pointer `value` to a `pointee` outside `ByteSet` names.
pub(super) fn addr(cx: &LowerCx<'_>, value: Expr, pointee: TypeId) -> Expr {
    jsast::rt_call("addr", vec![value, jsast::num(f64::from(cx.type_size(pointee).max(1)))])
}

/// The pointer to a `pointee` outside `ByteSet` that the integer `addr` is the address of.
pub(super) fn from_addr(cx: &LowerCx<'_>, addr: Expr, pointee: TypeId) -> Expr {
    let mut args = vec![addr, jsast::num(f64::from(cx.type_size(pointee).max(1)))];
    args.extend(cx.elem_kind(pointee));
    jsast::rt_call("from_addr", args)
}

/// A pointer to bytes, as a pointer to the wider `to` those bytes hold; see `ptr::cast`.
fn unscale(cx: &LowerCx<'_>, bytes: Expr, from: TypeId, to: TypeId) -> Expr {
    let is_byte = cx.elem_kind(from) == Some(jsast::string("u8"));
    let sought = match zero_factory(cx.types, to) {
        Expr::Null if !is_byte => shape(cx.types, to).unwrap_or_else(jsast::null),
        zero => zero,
    };
    let mut args = vec![bytes, jsast::num(f64::from(cx.type_size(to))), sought];
    args.extend(cx.elem_kind(to));
    jsast::rt_call("unscale", args)
}

/// What a pointer to a `from` is as one to a `to`, both of which are objects ([`crate::ptr::reproject`]).
fn reproject(
    cx: &LowerCx<'_>,
    from: TypeId,
    to: TypeId,
    value: &Expr,
) -> Option<(Vec<Stmt>, Expr)> {
    let found = crate::ptr::reproject(cx.types, from, to, &mut |ty| cx.elem_kind(ty))?;
    if let Some(view) = found.view {
        let view = cx.lin_statics.borrow_mut().intern_const("struct_view", view);
        return Some((Vec::new(), jsast::rt_call("restruct", vec![value.clone(), view])));
    }
    if let Some(size) = found.bytes {
        return Some((Vec::new(), crate::ptr::first_bytes(value.clone(), size, found.path)));
    }
    let mut pre = Vec::new();
    let mut pointer = value.clone();
    for key in found.path {
        let (bind, at) = cx.temp(pointer);
        pre.push(bind);
        let object = jsast::index(jsast::member(at.clone(), "buf"), jsast::member(at, "off"));
        pointer = crate::ptr::slot(object, key);
    }
    Some((pre, pointer))
}
