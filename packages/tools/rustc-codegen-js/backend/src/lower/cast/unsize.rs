//! Smart-pointer unwrapping and unsizing coercion lowering.

use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, Expr, Stmt};

use super::super::LowerCx;
use super::super::mem::{addr_offset, is_linear_aggregate};

struct SmartPtrChain {
    ptr_ty: TypeId,
    pointee: TypeId,
    offset: u32,
    layers: Vec<(TypeId, usize)>,
}

/// Returns the underlying `TypeKind::Ptr` pointee of a smart pointer (`Rc<T>`, `Arc<T>`, `Box<T>`,
/// `Pin<P>`, `NonNull<T>`, `&T`, `*const T`).
pub(in crate::lower) fn smart_ptr_pointee(
    types: &crate::ir::TypeTable,
    ty: TypeId,
) -> Option<TypeId> {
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

pub(super) fn lower_unsize(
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
    // A transparent wrapper unsizes to its field's pointer shape. In particular
    // an array inside ManuallyDrop becomes a slice, not a header with a tail.
    let from_p = super::peel_transparent(cx.types, from_p);
    let to_p = super::peel_transparent(cx.types, to_p);
    let from_unsized = cx.types.get(from_p).is_some_and(|i| !i.is_sized);
    let to_unsized = cx.types.get(to_p).is_some_and(|i| !i.is_sized);
    let fat_ptr = if from_unsized && to_unsized {
        // Trait object upcast (`&(dyn Any + Send + Sync) -> &dyn Any`, etc.): preserve the
        // existing concrete `{ ptr, meta }` carried by `raw_ptr`.
        raw_ptr
    } else if let Some(vt) = vtable {
        let data_ptr = if matches!(cx.types.get(to_p).map(|i| &i.kind), Some(TypeKind::DynTrait))
            && !cx.byte_set.contains(from_p)
            && super::super::operand::is_raw_ptr(cx.types, from_ptr_ty)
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
            if let Some(kind) = super::super::operand::scalar_slot_kind(cx.types, *elem)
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
