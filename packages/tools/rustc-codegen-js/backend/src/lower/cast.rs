//! Cast, unsizing, and transmute lowering for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::types::{EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::mem::{addr_offset, is_linear_aggregate};
use super::operand::{mask_int, ptr_pointee, scalar_slot_kind};
use super::transmute::lower_transmute;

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
            let to_is_raw_or_mut = matches!(
                cx.types.get(to_ty).map(|i| &i.kind),
                Some(TypeKind::Ptr { is_raw: true, .. } | TypeKind::Ptr { is_mut: true, .. })
            );
            if !to_is_raw_or_mut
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
            // Slice/element pointer to byte-backed scalar array (`&[T]` / `*const T` -> `&[T; N]`):
            // when `T` is a scalar outside `ByteSet` (e.g. `Vec<u32>` sliced as `&[u32]` and
            // converted via `try_into::<&[u32; 7]>()`), use `lin_array_view` so already-linear
            // slices stay zero-copy while JS scalar arrays pack `N` elements into linear stack
            // scratch without corrupting the source heap block.
            if let (Some(fp), Some(tp)) = (from_p, to_p)
                && cx.byte_set.contains(tp)
                && let Some(TypeKind::Array { elem: arr_elem, len }) =
                    cx.types.get(tp).map(|i| &i.kind)
                && !cx.byte_set.contains(*arr_elem)
                && let Some(kind) = scalar_slot_kind(cx.types, *arr_elem)
            {
                let from_elem = match cx.types.get(fp).map(|i| &i.kind) {
                    Some(TypeKind::Slice(e)) => *e,
                    _ => fp,
                };
                if from_elem == *arr_elem {
                    let align = cx.type_align(tp);
                    return (
                        Vec::new(),
                        jsast::rt_call(
                            "lin_array_view",
                            vec![
                                val,
                                jsast::num(*len as f64),
                                jsast::string(kind),
                                jsast::num(align as f64),
                            ],
                        ),
                    );
                }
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
                        } else if let Some(kind) = super::place::lin_slot_kind(cx, elem)
                            && kind != "u8"
                        {
                            jsast::rt_call("slice_ptr", vec![val, jsast::string(kind)])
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
                let sz = from_p.map_or(1, |p| cx.type_size(p).max(1));
                jsast::rt_call("addr", vec![val, jsast::num(sz as f64)])
            };
            let to_big = is_big_int(cx.types, to_ty);
            let out = if to_big { jsast::call(jsast::id("BigInt"), vec![addr]) } else { addr };
            (Vec::new(), out)
        }
        IrCastKind::PointerWithExposedProvenance => {
            let v = if is_big_int(cx.types, from_ty) {
                let u32_val = jsast::method_call(jsast::id("BigInt"), "asUintN", vec![jsast::num(32), val]);
                jsast::call(jsast::id("Number"), vec![u32_val])
            } else {
                val
            };
            let u = jsast::binary(BinOp::UShr, v, jsast::num(0));
            let to_p = ptr_pointee(cx.types, to_ty);
            if to_p.is_some_and(|p| !cx.byte_set.contains(p)) {
                let sz = to_p.map_or(1, |p| cx.type_size(p).max(1));
                (Vec::new(), jsast::rt_call("from_addr", vec![u, jsast::num(sz as f64)]))
            } else {
                (Vec::new(), u)
            }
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
                let args = vec![val, jsast::num(f64::from(*bits)), jsast::boolean(*signed)];
                (Vec::new(), jsast::rt_call("f2i_big", args))
            } else {
                (Vec::new(), mask_int(cx.types, to_ty, jsast::binary(BinOp::BitOr, val, jsast::num(0))))
            }
        }
        IrCastKind::ReifyFnPointer(name) => (Vec::new(), jsast::id(name.as_str())),
        IrCastKind::ClosureFnPointer(name) => (
            Vec::new(),
            jsast::arrow(
                vec!["...$a".to_owned()],
                jsast::call(jsast::id(name.as_str()), vec![jsast::undefined(), jsast::id("...$a")]),
            ),
        ),
        IrCastKind::ArrayToPointer => wrap_array_to_slot(cx, val),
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

pub(super) fn wrap_array_to_slot(cx: &LowerCx<'_>, val: Expr) -> (Vec<Stmt>, Expr) {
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

/// Returns the underlying `TypeKind::Ptr` pointee of a smart pointer (`Rc<T>`, `Arc<T>`, `Box<T>`,
/// `Pin<P>`, `NonNull<T>`, `&T`, `*const T`).
pub(super) fn smart_ptr_pointee(types: &crate::ir::TypeTable, ty: TypeId) -> Option<TypeId> {
    unwrap_smart_ptr_chain(types, ty).map(|c| c.pointee)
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
        cx.load_linear(from_ptr_ty, addr_offset(val, from_off))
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
        let data_ptr = if matches!(cx.types.get(to_p).map(|i| &i.kind), Some(TypeKind::DynTrait))
            && !cx.byte_set.contains(from_p)
            && super::operand::is_raw_ptr(cx.types, from_ptr_ty)
            && cx.types.get(from_p).is_some_and(|i| i.is_indirect_js)
        {
            jsast::rt_call("tail_rec", vec![raw_ptr])
        } else {
            raw_ptr
        };
        jsast::object_of(vec![("ptr", data_ptr), ("meta", jsast::id(vt.as_str()))])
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
        pre.extend(cx.store_linear(to_ptr_ty, addr_offset(tmp.clone(), to_off), fat_ptr));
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
            if from_sz > 1 {
                let (bind_src, src_id) = cx.temp(val);
                let (bind_addr, addr_id) = cx.temp(jsast::rt_call(
                    "try_linear",
                    vec![src_id.clone(), jsast::num(align as f64)],
                ));
                let cell_val = jsast::rt_call("tail_rec", vec![src_id]);
                let size = from_sz.max(cx.type_size(tp)).max(1);
                let mut pack = vec![jsast::assign_stmt(
                    addr_id.clone(),
                    jsast::rt_call(
                        "sp_alloc",
                        vec![jsast::num(size as f64), jsast::num(align as f64)],
                    ),
                )];
                pack.extend(cx.store_linear(fp, addr_id.clone(), cell_val));
                let cond = jsast::binary(BinOp::Lt, addr_id.clone(), jsast::num(0));
                (vec![bind_src, bind_addr, Stmt::If(cond, pack, None)], addr_id)
            } else {
                (Vec::new(), jsast::rt_call("to_linear", vec![val, jsast::num(align as f64)]))
            }
        }
        (Some(fp), Some(tp)) if cx.byte_set.contains(fp) && !cx.byte_set.contains(tp) => {
            let to_is_raw = super::operand::is_raw_ptr(cx.types, to_ty);
            let tp_is_zst_enum = super::mem::is_zst_only_tag_enum(cx.types, tp);
            let base = if cx.type_size(to_ty) == 8
                || tp_is_zst_enum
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
                val
            } else {
                jsast::rt_call("from_handle", vec![val])
            };
            let from_sz = cx.type_size(fp);
            let to_sz = cx.type_size(tp);
            if cx.type_size(to_ty) == 4 && from_sz == 1 && to_sz > 1 {
                let tp_inner = peel_transparent(cx.types, tp);
                let mk = if is_big_int(cx.types, tp_inner) {
                    jsast::arrow(Vec::new(), jsast::bigint(0u32))
                } else {
                    jsast::null()
                };
                (Vec::new(), jsast::rt_call("unscale", vec![base, jsast::num(to_sz as f64), mk]))
            } else if cx.type_size(to_ty) == 4
                && !to_is_raw
                && tp_is_zst_enum
                && let Some(view) = cx.zst_tag_enum_view(tp, base.clone())
            {
                (Vec::new(), view)
            } else if cx.type_size(to_ty) == 4
                && let Some(kind) = super::place::lin_slot_kind(cx, tp)
            {
                (Vec::new(), jsast::rt_call("lin_slot", vec![base, jsast::string(kind)]))
            } else {
                (Vec::new(), base)
            }
        }
        (Some(fp), Some(tp)) if !cx.byte_set.contains(fp) && !cx.byte_set.contains(tp) => {
            let from_sz = cx.type_size(fp);
            let to_sz = cx.type_size(tp);
            if let Some(TypeKind::Array { elem, len }) = cx.types.get(tp).map(|i| &i.kind)
                && peel_transparent(cx.types, fp) == peel_transparent(cx.types, *elem)
            {
                let mut args = vec![val, jsast::num(*len as f64)];
                if let Some(kind) = super::place::lin_slot_kind(cx, *elem) {
                    args.push(jsast::string(kind));
                }
                (Vec::new(), jsast::rt_call("window", args))
            } else if matches!(cx.types.get(fp).map(|i| &i.kind), Some(TypeKind::Array { .. }))
                && !matches!(cx.types.get(tp).map(|i| &i.kind), Some(TypeKind::Array { .. }))
            {
                (Vec::new(), jsast::rt_call("unwindow", vec![val]))
            } else if let Some(reproj) = reproject_object_field0(cx, fp, tp, &val) {
                reproj
            } else if from_sz == 1 && to_sz > 1 {
                let tp_inner = peel_transparent(cx.types, tp);
                let mk = if is_big_int(cx.types, tp_inner) {
                    jsast::arrow(Vec::new(), jsast::bigint(0u32))
                } else {
                    jsast::null()
                };
                (Vec::new(), jsast::rt_call("unscale", vec![val, jsast::num(to_sz as f64), mk]))
            } else if from_sz > 1
                && to_sz == 1
                && cx.types.get(fp).is_some_and(|i| !i.is_indirect_js)
            {
                (Vec::new(), jsast::rt_call("scale", vec![val, jsast::num(from_sz as f64)]))
            } else if cx.type_size(to_ty) == 4
                && let Some(to_kind) = super::place::lin_slot_kind(cx, tp)
                && super::place::lin_slot_kind(cx, fp) != Some(to_kind)
            {
                (Vec::new(), jsast::rt_call("lin_slot", vec![val, jsast::string(to_kind)]))
            } else {
                (Vec::new(), val)
            }
        }
        _ => (Vec::new(), val),
    }
}

fn reproject_object_field0(
    cx: &LowerCx<'_>,
    fp: TypeId,
    tp: TypeId,
    val: &Expr,
) -> Option<(Vec<Stmt>, Expr)> {
    let (mut cur, target) = (peel_transparent(cx.types, fp), peel_transparent(cx.types, tp));
    if cur == target {
        return None;
    }
    let mut names = Vec::new();
    for _ in 0..8 {
        let Some(TypeKind::Struct { fields, transparent_field: None, .. }) =
            cx.types.get(cur).map(|i| &i.kind)
        else {
            return None;
        };
        let first = fields.iter().find(|f| cx.types.get(f.ty).is_some_and(|i| !i.is_zst))?;
        if first.offset != 0 {
            return None;
        }
        names.push(first.name.clone());
        cur = peel_transparent(cx.types, first.ty);
        if cur == target {
            let (bind, mut tmp) = cx.temp(val.clone());
            let mut pre = vec![bind];
            for name in names {
                let obj = jsast::index(jsast::member(tmp.clone(), "buf"), jsast::member(tmp, "off"));
                let (b, t) = cx.temp(jsast::object_of(vec![("buf", obj), ("off", jsast::string(name))]));
                pre.push(b);
                tmp = t;
            }
            return Some((pre, tmp));
        }
    }
    None
}

pub(super) fn peel_transparent(types: &crate::ir::TypeTable, mut ty: TypeId) -> TypeId {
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
