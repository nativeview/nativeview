//! Cast, unsizing, and transmute lowering for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::types::{EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::mem::{addr_offset, is_linear_aggregate, load_linear, store_linear};
use super::operand::{mask_int, ptr_pointee};

pub(super) fn lower_cast(
    cx: &LowerCx<'_>,
    kind: &IrCastKind,
    from_ty: TypeId,
    to_ty: TypeId,
    val: Expr,
) -> (Vec<Stmt>, Expr) {
    match kind {
        IrCastKind::Transmute => lower_transmute(cx, from_ty, to_ty, val),
        IrCastKind::PtrToPtr | IrCastKind::MutToConstPointer | IrCastKind::FnPtrToPtr => {
            let from_p = ptr_pointee(cx.types, from_ty);
            let to_p = ptr_pointee(cx.types, to_ty);
            let to_is_raw = matches!(
                cx.types.get(to_ty).map(|i| &i.kind),
                Some(TypeKind::Ptr { is_raw: true, .. })
            );
            if !to_is_raw
                && to_p
                    .is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Str)))
            {
                return (Vec::new(), jsast::rt_call("as_str", vec![val]));
            }
            if from_p.is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Str)))
                && to_p.is_some_and(|p| matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Slice(_))))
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
                match from_p.and_then(|p| cx.types.get(p)).map(|i| &i.kind) {
                    Some(TypeKind::Slice(elem)) => {
                        let elem = *elem;
                        let thin = if cx.byte_set.contains(elem)
                            || (from_p.is_some_and(|fp| cx.byte_set.contains(fp))
                                && to_p.is_some_and(|tp| cx.byte_set.contains(tp)))
                        {
                            jsast::rt_call("ptr_off", vec![val])
                        } else {
                            jsast::rt_call("slice_ptr", vec![val])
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
                    // `DynTrait` and unsized-tail structs (`RcInner<dyn Any>`, `ArcInner<[T]>`)
                    // both use `{ ptr, meta }`.
                    _ => (jsast::member(val, "ptr"), from_p),
                }
            } else {
                (val, from_p)
            };
            match (from_p, to_p) {
                (Some(fp), Some(tp)) if cx.byte_set.contains(fp) && cx.byte_set.contains(tp) => {
                    (Vec::new(), val)
                }
                (Some(fp), Some(tp)) if !cx.byte_set.contains(fp) && cx.byte_set.contains(tp) => {
                    let align = cx.type_align(tp);
                    (Vec::new(), jsast::rt_call("to_linear", vec![val, jsast::num(align as f64)]))
                }
                (Some(fp), Some(tp)) if cx.byte_set.contains(fp) && !cx.byte_set.contains(tp) => {
                    if cx.type_size(to_ty) == 8
                        || matches!(
                            cx.types.get(tp).map(|i| &i.kind),
                            Some(
                                TypeKind::Scalar(_)
                                    | TypeKind::Enum { js_repr: EnumJsRepr::Number, .. }
                                    | TypeKind::Str
                                    | TypeKind::Slice(_)
                                    | TypeKind::Ptr { .. }
                            )
                        )
                    {
                        (Vec::new(), val)
                    } else {
                        (Vec::new(), jsast::rt_call("from_handle", vec![val]))
                    }
                }
                (Some(fp), Some(tp)) if !cx.byte_set.contains(fp) && !cx.byte_set.contains(tp) => {
                    let from_sz = cx.type_size(fp);
                    let to_sz = cx.type_size(tp);
                    if matches!(cx.types.get(fp).map(|i| &i.kind), Some(TypeKind::Array { .. }))
                        && !matches!(cx.types.get(tp).map(|i| &i.kind), Some(TypeKind::Array { .. }))
                    {
                        wrap_array_to_slot(cx, val)
                    } else if from_sz == 1 && to_sz > 1 {
                        let tp_inner = peel_transparent(cx.types, tp);
                        let mk = if is_big_int(cx.types, tp_inner) {
                            jsast::arrow(Vec::new(), jsast::bigint(0u32))
                        } else {
                            jsast::null()
                        };
                        (
                            Vec::new(),
                            jsast::rt_call("unscale", vec![val, jsast::num(to_sz as f64), mk]),
                        )
                    } else if from_sz > 1
                        && to_sz == 1
                        && cx.types.get(fp).is_some_and(|i| !i.is_indirect_js)
                    {
                        (
                            Vec::new(),
                            jsast::rt_call("scale", vec![val, jsast::num(from_sz as f64)]),
                        )
                    } else {
                        (Vec::new(), val)
                    }
                }
                _ => (Vec::new(), val),
            }
        }
        IrCastKind::PointerExposeProvenance => {
            let from_p = ptr_pointee(cx.types, from_ty);
            let addr = if from_p.is_some_and(|p| cx.byte_set.contains(p)) {
                jsast::binary(BinOp::UShr, val, jsast::num(0))
            } else {
                let sz = from_p.map_or(1, |p| cx.type_size(p).max(1));
                jsast::rt_call("addr", vec![val, jsast::num(sz as f64)])
            };
            let to_big = is_big_int(cx.types, to_ty);
            let out = if to_big { jsast::call(jsast::id("BigInt"), vec![addr]) } else { addr };
            (Vec::new(), out)
        }
        IrCastKind::PointerWithExposedProvenance => {
            let v = if is_big_int(cx.types, from_ty) {
                jsast::call(
                    jsast::id("Number"),
                    vec![jsast::method_call(
                        jsast::id("BigInt"),
                        "asUintN",
                        vec![jsast::num(32), val],
                    )],
                )
            } else {
                val
            };
            (Vec::new(), jsast::binary(BinOp::UShr, v, jsast::num(0)))
        }
        IrCastKind::IntToInt => {
            let from_big = is_big_int(cx.types, from_ty);
            let to_big = is_big_int(cx.types, to_ty);
            let from_bool = matches!(
                cx.types.get(from_ty).map(|i| &i.kind),
                Some(TypeKind::Scalar(ScalarKind::Bool))
            );
            let conv = if from_bool && to_big {
                jsast::cond(val, jsast::bigint(1u32), jsast::bigint(0u32))
            } else if from_bool {
                jsast::cond(val, jsast::num(1), jsast::num(0))
            } else if !from_big && to_big {
                jsast::call(jsast::id("BigInt"), vec![val])
            } else if from_big && !to_big {
                jsast::call(
                    jsast::id("Number"),
                    vec![jsast::method_call(
                        jsast::id("BigInt"),
                        "asUintN",
                        vec![jsast::num(32), val],
                    )],
                )
            } else {
                val
            };
            (Vec::new(), mask_int(cx.types, to_ty, conv))
        }
        IrCastKind::IntToFloat => {
            if is_big_int(cx.types, from_ty) {
                (Vec::new(), jsast::call(jsast::id("Number"), vec![val]))
            } else {
                (Vec::new(), val)
            }
        }
        IrCastKind::FloatToFloat => (Vec::new(), val),
        IrCastKind::FloatToInt => {
            if let Some(TypeKind::Scalar(ScalarKind::Int { bits, signed })) =
                cx.types.get(to_ty).map(|i| &i.kind)
                && *bits > 32
            {
                (
                    Vec::new(),
                    jsast::rt_call(
                        "f2i_big",
                        vec![val, jsast::num(f64::from(*bits)), jsast::boolean(*signed)],
                    ),
                )
            } else {
                (Vec::new(), mask_int(cx.types, to_ty, jsast::binary(BinOp::BitOr, val, jsast::num(0))))
            }
        }
        IrCastKind::ReifyFnPointer(name) => (Vec::new(), jsast::id(name.as_str())),
        IrCastKind::ClosureFnPointer(name) => (
            Vec::new(),
            jsast::arrow(
                vec!["...$a".to_owned()],
                jsast::call(
                    jsast::id(name.as_str()),
                    vec![jsast::undefined(), jsast::id("...$a")],
                ),
            ),
        ),
        IrCastKind::ArrayToPointer => wrap_array_to_slot(cx, val),
        IrCastKind::Unsize { vtable } => {
            lower_unsize(cx, val, from_ty, to_ty, vtable.as_ref())
        }
        IrCastKind::Unsupported(msg) => (Vec::new(), cx.zombie(msg.clone())),
    }
}

fn convert_wide_ptr(
    cx: &LowerCx<'_>,
    from_p: Option<TypeId>,
    to_p: Option<TypeId>,
    val: &Expr,
) -> Option<(Vec<Stmt>, Expr)> {
    let from_is_slice = from_p.is_some_and(|p| {
        matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Slice(_) | TypeKind::Str))
    });
    let to_is_slice = to_p.is_some_and(|p| {
        matches!(cx.types.get(p).map(|i| &i.kind), Some(TypeKind::Slice(_) | TypeKind::Str))
    });
    if from_is_slice && !to_is_slice {
        let (bind, tmp) = cx.temp(val.clone());
        let ptr_expr = if let Some(tp) = to_p
            && cx.byte_set.contains(tp)
        {
            let align = cx.type_align(tp).max(1);
            jsast::rt_call("to_linear", vec![tmp.clone(), jsast::num(align as f64)])
        } else {
            jsast::rt_call("slice_ptr", vec![tmp.clone()])
        };
        return Some((
            vec![bind],
            jsast::object_of(vec![("ptr", ptr_expr), ("meta", jsast::member(tmp, "len"))]),
        ));
    }
    if !from_is_slice && to_is_slice {
        let (bind, tmp) = cx.temp(val.clone());
        return Some((
            vec![bind],
            jsast::rt_call(
                "slice",
                vec![jsast::member(tmp.clone(), "ptr"), jsast::member(tmp, "meta")],
            ),
        ));
    }
    None
}

fn wrap_array_to_slot(cx: &LowerCx<'_>, val: Expr) -> (Vec<Stmt>, Expr) {
    let (bind, tmp) = cx.temp(val);
    let cond = jsast::method_call(jsast::id("Array"), "isArray", vec![tmp.clone()]);
    let wrapped = jsast::object_of(vec![("buf", tmp.clone()), ("off", jsast::num(0))]);
    (vec![bind], jsast::cond(cond, wrapped, tmp))
}

pub(super) fn is_big_int(types: &crate::ir::TypeTable, ty: TypeId) -> bool {
    matches!(
        types.get(ty).map(|i| &i.kind),
        Some(TypeKind::Scalar(ScalarKind::Int { bits, .. })) if *bits > 32
    )
}

struct SmartPtrChain {
    ptr_ty: TypeId,
    pointee: TypeId,
    offset: u32,
    layers: Vec<(TypeId, usize)>,
}

/// Unwraps a smart pointer (`Rc<T>`, `Arc<T>`, `Box<T>`, `Pin<P>`, `NonNull<T>`, `&T`, `*const T`)
/// to its underlying `TypeKind::Ptr`, recording total byte offset and any non-transparent struct
/// layers along the chain.
fn unwrap_smart_ptr_chain(types: &crate::ir::TypeTable, mut ty: TypeId) -> Option<SmartPtrChain> {
    let mut offset = 0u32;
    let mut layers = Vec::new();
    for _ in 0..8 {
        let info = types.get(ty)?;
        match &info.kind {
            TypeKind::Ptr { pointee, .. } => {
                return Some(SmartPtrChain { ptr_ty: ty, pointee: *pointee, offset, layers });
            }
            TypeKind::Struct { fields, transparent_field: Some(idx), .. }
            | TypeKind::Union { fields, transparent_field: Some(idx) } => {
                let f = fields.get(*idx)?;
                offset = offset.saturating_add(f.offset);
                ty = f.ty;
            }
            TypeKind::Struct { fields, transparent_field: None, .. } => {
                let mut live = fields
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| types.get(f.ty).is_some_and(|i| !i.is_zst));
                let (idx, f) = live.next()?;
                if live.next().is_some() {
                    return None;
                }
                layers.push((ty, idx));
                offset = offset.saturating_add(f.offset);
                ty = f.ty;
            }
            _ => return None,
        }
    }
    None
}

fn lower_unsize(
    cx: &LowerCx<'_>,
    val: Expr,
    from_ty: TypeId,
    to_ty: TypeId,
    vtable: Option<&crate::item::JsName>,
) -> (Vec<Stmt>, Expr) {
    let Some(SmartPtrChain {
        ptr_ty: from_ptr_ty,
        pointee: from_p,
        offset: from_off,
        layers: from_chain,
    }) = unwrap_smart_ptr_chain(cx.types, from_ty)
    else {
        return (Vec::new(), val);
    };
    let Some(SmartPtrChain {
        ptr_ty: to_ptr_ty,
        pointee: to_p,
        offset: to_off,
        layers: to_chain,
    }) = unwrap_smart_ptr_chain(cx.types, to_ty)
    else {
        return (Vec::new(), val);
    };
    let raw_ptr = if is_linear_aggregate(cx.types, cx.byte_set, from_ty) {
        load_linear(cx.types, cx.byte_set, from_ptr_ty, addr_offset(val, from_off))
    } else {
        let mut cur = val;
        for (s_ty, idx) in &from_chain {
            if let Some(TypeKind::Struct { fields, .. }) = cx.types.get(*s_ty).map(|i| &i.kind)
                && let Some(f) = fields.get(*idx)
            {
                cur = jsast::member(cur, f.name.as_str());
            }
        }
        cur
    };
    let from_unsized = cx.types.get(from_p).is_some_and(|i| !i.is_sized);
    let to_unsized = cx.types.get(to_p).is_some_and(|i| !i.is_sized);
    let fat_ptr = if from_unsized && to_unsized {
        // Trait object upcast (`&(dyn Any + Send + Sync) -> &dyn Any`, etc.): preserve the
        // existing concrete `{ ptr, meta }` carried by `raw_ptr`.
        raw_ptr
    } else if let Some(vt) = vtable {
        jsast::object_of(vec![("ptr", raw_ptr), ("meta", jsast::id(vt.as_str()))])
    } else if let Some(TypeKind::Array { elem, len }) = cx.types.get(from_p).map(|i| &i.kind) {
        if *len == 0 || cx.is_zst(*elem) {
            if cx.byte_set.contains(from_p) {
                let align = cx.type_align(from_p).max(1);
                jsast::object_of(vec![
                    ("buf", jsast::member(jsast::id("__rt"), "U8")),
                    ("off", jsast::num(align as f64)),
                    ("len", jsast::num(*len as f64)),
                ])
            } else {
                jsast::object_of(vec![
                    ("buf", jsast::array(Vec::new())),
                    ("off", jsast::num(0)),
                    ("len", jsast::num(*len as f64)),
                ])
            }
        } else if cx.byte_set.contains(from_p) {
            if let Some(kind) = super::operand::scalar_slot_kind(cx.types, *elem)
                && kind != "u8"
            {
                jsast::rt_call(
                    "lin_slice",
                    vec![raw_ptr, jsast::num(*len as f64), jsast::string(kind)],
                )
            } else {
                jsast::object_of(vec![
                    ("buf", jsast::member(jsast::id("__rt"), "U8")),
                    ("off", raw_ptr),
                    ("len", jsast::num(*len as f64)),
                ])
            }
        } else {
            jsast::rt_call("unwindow_slice", vec![raw_ptr, jsast::num(*len as f64)])
        }
    } else if cx.types.get(to_p).is_some_and(|i| !i.is_sized)
        && let Some(len) = unsized_struct_array_tail_len(cx.types, from_p, to_p)
    {
        jsast::object_of(vec![("ptr", raw_ptr), ("meta", jsast::num(len as f64))])
    } else {
        return (Vec::new(), raw_ptr);
    };
    if is_linear_aggregate(cx.types, cx.byte_set, to_ty) {
        let size = cx.type_size(to_ty).max(1);
        let align = cx.type_align(to_ty).max(1);
        let (bind, tmp) = cx.temp(jsast::rt_call(
            "sp_alloc",
            vec![jsast::num(size as f64), jsast::num(align as f64)],
        ));
        let mut pre = vec![bind];
        pre.extend(store_linear(
            cx.types,
            cx.byte_set,
            to_ptr_ty,
            addr_offset(tmp.clone(), to_off),
            fat_ptr,
        ));
        (pre, tmp)
    } else if !to_chain.is_empty() {
        let mut cur = fat_ptr;
        for (s_ty, active_idx) in to_chain.iter().rev() {
            if let Some(TypeKind::Struct { fields, .. }) = cx.types.get(*s_ty).map(|i| &i.kind) {
                let entries = fields
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let v = if i == *active_idx { cur.clone() } else { jsast::undefined() };
                        (f.name.clone(), v)
                    })
                    .collect();
                cur = jsast::object(entries);
            }
        }
        (Vec::new(), cur)
    } else {
        (Vec::new(), fat_ptr)
    }
}

fn unsized_struct_array_tail_len(
    types: &crate::ir::TypeTable,
    mut from_ty: TypeId,
    mut to_ty: TypeId,
) -> Option<u64> {
    for _ in 0..8 {
        match (types.get(from_ty).map(|i| &i.kind), types.get(to_ty).map(|i| &i.kind)) {
            (Some(TypeKind::Array { len, .. }), Some(TypeKind::Slice(_))) => return Some(*len),
            (
                Some(TypeKind::Struct { fields: ff, .. } | TypeKind::Tuple { fields: ff }),
                Some(TypeKind::Struct { fields: tf, .. } | TypeKind::Tuple { fields: tf }),
            ) => {
                from_ty = ff.last()?.ty;
                to_ty = tf.last()?.ty;
            }
            _ => return None,
        }
    }
    None
}

fn peel_transparent(types: &crate::ir::TypeTable, mut ty: TypeId) -> TypeId {
    for _ in 0..8 {
        if let Some(
            TypeKind::Struct { fields, transparent_field: Some(idx), .. }
            | TypeKind::Union { fields, transparent_field: Some(idx) },
        ) = types.get(ty).map(|i| &i.kind)
            && let Some(f) = fields.get(*idx)
        {
            ty = f.ty;
            continue;
        }
        break;
    }
    ty
}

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
    if cx.type_size(from_ty) == 4
        && cx.type_size(to_ty) == 4
        && let (Some(fp), Some(tp)) =
            (ptr_pointee(cx.types, from_inner), ptr_pointee(cx.types, to_inner))
    {
        if !cx.byte_set.contains(fp) && cx.byte_set.contains(tp) {
            let align = cx.type_align(tp);
            return (
                Vec::new(),
                jsast::rt_call("to_linear", vec![val, jsast::num(align as f64)]),
            );
        }
        if cx.byte_set.contains(fp) && cx.byte_set.contains(tp) {
            return (Vec::new(), jsast::binary(BinOp::UShr, val, jsast::num(0)));
        }
        if !cx.byte_set.contains(fp)
            && !cx.byte_set.contains(tp)
            && matches!(cx.types.get(fp).map(|i| &i.kind), Some(TypeKind::Array { .. }))
            && !matches!(cx.types.get(tp).map(|i| &i.kind), Some(TypeKind::Array { .. }))
        {
            return wrap_array_to_slot(cx, val);
        }
    }
    let from_agg = is_linear_aggregate(cx.types, cx.byte_set, from_ty);
    let to_agg = is_linear_aggregate(cx.types, cx.byte_set, to_ty);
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
