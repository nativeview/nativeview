//! Link-time hybrid lowering for `#[link_section = "rcgjs.*"]` markers (`IrCallee::Marker`).
//!
//! Handles `rcgjs.map.*` and `rcgjs.vec.*` (and future `rcgjs.str.*`) when the enclosing function
//! is re-lowered by Pass 2. For `rcgjs.vec.*`, `T ∈ ByteSet` lowers directly to linear-memory
//! allocation (`lin_alloc` / `lin_alloc_zeroed` / `lin_realloc` / `lin_dealloc`) while
//! `T ∉ ByteSet` stays on JS-native `Array` storage and ZST `T` allocates nothing.

use crate::ir::body::IrPlace;
use crate::ir::types::{EnumByteLayout, EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::operand::scalar_slot_kind;
use super::place::write_place;

pub(super) fn lower_marker(
    cx: &LowerCx<'_>,
    section: &str,
    type_args: &[TypeId],
    args: Vec<Expr>,
    dest: &IrPlace,
) -> Vec<Stmt> {
    if let Some(op) = section.strip_prefix("rcgjs.vec.") {
        return lower_vec_marker(cx, op, type_args, args, dest);
    }
    if let Some(op) = section.strip_prefix("rcgjs.str.") {
        return lower_str_marker(cx, op, args, dest);
    }
    if let Some(op) = section.strip_prefix("rcgjs.box.") {
        return lower_box_marker(cx, op, type_args, args, dest);
    }
    if let Some(op) = section.strip_prefix("rcgjs.rc.") {
        return lower_rc_marker(cx, op, args, dest);
    }
    if let Some(op) = section.strip_prefix("rcgjs.hmap.") {
        return lower_hmap_marker(cx, op, args, dest);
    }
    if let Some(op) = section.strip_prefix("rcgjs.map.") {
        return lower_map_marker(cx, op, type_args, args, dest);
    }
    vec![jsast::expr_stmt(cx.zombie(format!(
        "unsupported marker `{section}` in hybrid lowerer"
    )))]
}

fn lower_str_marker(
    cx: &LowerCx<'_>,
    op: &str,
    args: Vec<Expr>,
    dest: &IrPlace,
) -> Vec<Stmt> {
    let member = match op {
        "as_str" => "str_as_str",
        "from_str" => "str_from_str",
        "push_str" => "str_push_str",
        "push_char" => "str_push_char",
        "into_raw" => "str_into_raw",
        _ => {
            return vec![jsast::expr_stmt(cx.zombie(format!(
                "unknown `rcgjs.str.{op}` marker in hybrid lowerer"
            )))];
        }
    };
    let call = jsast::rt_call(member, args);
    if cx.is_zst(cx.local_info(dest.local).ty) && dest.projections.is_empty() {
        vec![jsast::expr_stmt(call)]
    } else {
        write_place(cx, dest, call)
    }
}

fn lower_box_marker(
    cx: &LowerCx<'_>,
    op: &str,
    type_args: &[TypeId],
    args: Vec<Expr>,
    dest: &IrPlace,
) -> Vec<Stmt> {
    if op != "new" {
        return vec![jsast::expr_stmt(cx.zombie(format!(
            "unknown `rcgjs.box.{op}` marker in hybrid lowerer"
        )))];
    }
    let elem_ty = type_args.first().copied();
    let is_zst = elem_ty.is_some_and(|t| cx.is_zst(t));
    let elem_align = elem_ty.map_or(1, |t| cx.type_align(t).max(1));
    let val = args.into_iter().next().unwrap_or_else(jsast::undefined);
    if is_zst {
        return write_place(cx, dest, jsast::num(elem_align as f64));
    }
    if let Some(ty) = elem_ty
        && cx.byte_set.contains(ty)
    {
        let elem_size = cx.type_size(ty).max(1);
        let (bind, addr) = cx.temp(jsast::rt_call(
            "lin_alloc",
            vec![jsast::num(elem_size as f64), jsast::num(elem_align as f64)],
        ));
        let mut out = vec![bind];
        out.extend(cx.store_linear(ty, addr.clone(), val));
        out.extend(write_place(cx, dest, addr));
        return out;
    }
    write_place(cx, dest, jsast::rt_call("box_new", vec![val]))
}

fn lower_rc_marker(
    cx: &LowerCx<'_>,
    op: &str,
    args: Vec<Expr>,
    dest: &IrPlace,
) -> Vec<Stmt> {
    let expr = match op {
        "from_raw" => jsast::rt_call("rc_from_raw", args),
        "from_raw_dangling" => args.into_iter().next().unwrap_or_else(jsast::undefined),
        _ => {
            return vec![jsast::expr_stmt(cx.zombie(format!(
                "unknown `rcgjs.rc.{op}` marker in hybrid lowerer"
            )))];
        }
    };
    write_place(cx, dest, expr)
}

fn lower_hmap_marker(
    cx: &LowerCx<'_>,
    op: &str,
    args: Vec<Expr>,
    dest: &IrPlace,
) -> Vec<Stmt> {
    let Some(expr) = crate::interop::hmap::lower_hmap_expr(op, args) else {
        return vec![jsast::expr_stmt(cx.zombie(format!(
            "unknown `rcgjs.hmap.{op}` marker in hybrid lowerer"
        )))];
    };
    if cx.is_zst(cx.local_info(dest.local).ty) && dest.projections.is_empty() {
        vec![jsast::expr_stmt(expr)]
    } else {
        write_place(cx, dest, expr)
    }
}

fn lower_map_marker(
    cx: &LowerCx<'_>,
    op: &str,
    type_args: &[TypeId],
    mut args: Vec<Expr>,
    dest: &IrPlace,
) -> Vec<Stmt> {
    let member = match op {
        "has" => "map_has",
        "set" => "map_set",
        "get" | "getmut" => "map_get",
        "del" => "map_del",
        "keys" => "map_keys",
        _ => {
            return vec![jsast::expr_stmt(cx.zombie(format!(
                "unknown `rcgjs.map.{op}` marker in hybrid lowerer"
            )))];
        }
    };
    if matches!(op, "has" | "set" | "get" | "getmut" | "del")
        && args.len() > 1
        && let Some(&key_ty) = type_args.first()
        && !matches!(cx.types.get(key_ty).map(|i| &i.kind), Some(TypeKind::Str))
    {
        let key_arg = args[1].clone();
        args[1] = jsast::index(jsast::member(key_arg.clone(), "buf"), jsast::member(key_arg, "off"));
    }
    let call = jsast::rt_call(member, args);
    if cx.is_zst(cx.local_info(dest.local).ty) && dest.projections.is_empty() {
        vec![jsast::expr_stmt(call)]
    } else {
        write_place(cx, dest, call)
    }
}

fn lower_vec_marker(
    cx: &LowerCx<'_>,
    op: &str,
    type_args: &[TypeId],
    args: Vec<Expr>,
    dest: &IrPlace,
) -> Vec<Stmt> {
    let elem_ty = type_args.first().copied();
    let is_zst = elem_ty.is_some_and(|t| cx.is_zst(t));
    let is_byte = elem_ty.is_some_and(|t| cx.byte_set.contains(t));
    let elem_size = elem_ty.map_or(1, |t| cx.type_size(t));
    let elem_align = elem_ty.map_or(1, |t| cx.type_align(t).max(1));

    let byte_len = |count: Expr| -> Expr {
        if elem_size <= 1 {
            count
        } else {
            jsast::binary(BinOp::Mul, count, jsast::num(elem_size as f64))
        }
    };

    let expr = match op {
        "alloc" => {
            if is_zst {
                jsast::num(elem_align as f64)
            } else if is_byte {
                let cap = args.into_iter().next().unwrap_or_else(|| jsast::num(0));
                jsast::rt_call("lin_alloc", vec![byte_len(cap), jsast::num(elem_align as f64)])
            } else {
                let cap = args.into_iter().next().unwrap_or_else(|| jsast::num(0));
                jsast::rt_call("vec_alloc", vec![cap])
            }
        }
        "alloc_zeroed" => {
            if is_zst {
                jsast::num(elem_align as f64)
            } else if is_byte {
                let cap = args.into_iter().next().unwrap_or_else(|| jsast::num(0));
                jsast::rt_call(
                    "lin_alloc_zeroed",
                    vec![byte_len(cap), jsast::num(elem_align as f64)],
                )
            } else {
                let cap = args.into_iter().next().unwrap_or_else(|| jsast::num(0));
                let zero = elem_ty.map_or_else(jsast::null, |t| ir_vec_zero_arg(cx.types, t));
                jsast::rt_call("vec_alloc_zeroed", vec![cap, zero])
            }
        }
        "realloc" => {
            let mut it = args.into_iter();
            let ptr = it.next().unwrap_or_else(jsast::undefined);
            let old_cap = it.next().unwrap_or_else(|| jsast::num(0));
            let new_cap = it.next().unwrap_or_else(|| jsast::num(0));
            if is_zst {
                ptr
            } else if is_byte {
                jsast::rt_call(
                    "lin_realloc",
                    vec![
                        jsast::rt_call("to_linear", vec![ptr, jsast::num(elem_align as f64)]),
                        byte_len(old_cap),
                        jsast::num(elem_align as f64),
                        byte_len(new_cap),
                    ],
                )
            } else {
                jsast::rt_call(
                    "vec_realloc",
                    vec![
                        ptr,
                        old_cap,
                        new_cap,
                        jsast::num(elem_size as f64),
                        jsast::num(elem_align as f64),
                    ],
                )
            }
        }
        "realloc_sized" => {
            let mut it = args.into_iter();
            let ptr = it.next().unwrap_or_else(jsast::undefined);
            let old_cap = it.next().unwrap_or_else(|| jsast::num(0));
            let new_cap = it.next().unwrap_or_else(|| jsast::num(0));
            let sz = it.next().unwrap_or_else(|| jsast::num(elem_size as f64));
            let al = it.next().unwrap_or_else(|| jsast::num(elem_align as f64));
            if is_zst {
                ptr
            } else if is_byte {
                jsast::rt_call(
                    "lin_realloc",
                    vec![
                        jsast::rt_call("to_linear", vec![ptr, jsast::num(elem_align as f64)]),
                        byte_len(old_cap),
                        jsast::num(elem_align as f64),
                        byte_len(new_cap),
                    ],
                )
            } else {
                jsast::rt_call("vec_realloc", vec![ptr, old_cap, new_cap, sz, al])
            }
        }
        "dealloc" => {
            if is_zst {
                return Vec::new();
            }
            let mut it = args.into_iter();
            let ptr = it.next().unwrap_or_else(jsast::undefined);
            let cap = it.next().unwrap_or_else(|| jsast::num(0));
            return vec![jsast::expr_stmt(jsast::rt_call(
                "vec_dealloc",
                vec![ptr, cap, jsast::num(elem_size as f64), jsast::num(elem_align as f64)],
            ))];
        }
        "dealloc_sized" => {
            if is_zst {
                return Vec::new();
            }
            let mut it = args.into_iter();
            let ptr = it.next().unwrap_or_else(jsast::undefined);
            let cap = it.next().unwrap_or_else(|| jsast::num(0));
            let sz = it.next().unwrap_or_else(|| jsast::num(elem_size as f64));
            let al = it.next().unwrap_or_else(|| jsast::num(elem_align as f64));
            return vec![jsast::expr_stmt(jsast::rt_call("vec_dealloc", vec![ptr, cap, sz, al]))];
        }
        "ptr" => {
            let ptr = args.into_iter().next().unwrap_or_else(jsast::undefined);
            if is_byte { ptr } else { jsast::rt_call("vec_ptr", vec![ptr]) }
        }
        "from_raw" => {
            let mut it = args.into_iter();
            let ptr = it.next().unwrap_or_else(jsast::undefined);
            if is_zst {
                if is_byte { ptr } else { jsast::rt_call("vec_ptr", vec![ptr]) }
            } else if is_byte {
                jsast::rt_call("to_linear", vec![ptr, jsast::num(elem_align as f64)])
            } else {
                let cap = it.next().unwrap_or_else(|| jsast::num(0));
                let kind = elem_ty
                    .and_then(|t| scalar_slot_kind(cx.types, t))
                    .map(jsast::string)
                    .unwrap_or_else(jsast::null);
                jsast::rt_call(
                    "vec_from_raw",
                    vec![ptr, cap, jsast::num(elem_size as f64), kind],
                )
            }
        }
        "clear_slot" => {
            if is_zst || is_byte {
                return Vec::new();
            }
            let ptr = args.into_iter().next().unwrap_or_else(jsast::undefined);
            return vec![jsast::expr_stmt(jsast::rt_call("vec_clear_slot", vec![ptr]))];
        }
        _ => {
            return vec![jsast::expr_stmt(cx.zombie(format!(
                "unknown `rcgjs.vec.{op}` marker in hybrid lowerer"
            )))];
        }
    };

    if cx.is_zst(cx.local_info(dest.local).ty) && dest.projections.is_empty() {
        vec![jsast::expr_stmt(expr)]
    } else {
        write_place(cx, dest, expr)
    }
}

fn ir_vec_zero_arg(types: &TypeTable, ty: TypeId) -> Expr {
    let Some(val) = ir_zero_value(types, ty, 0) else {
        return jsast::null();
    };
    let is_indirect = types.get(ty).is_some_and(|i| i.is_indirect_js);
    if is_indirect { jsast::arrow(Vec::new(), val) } else { val }
}

fn ir_zero_value(types: &TypeTable, ty: TypeId, depth: u8) -> Option<Expr> {
    if depth > 12 {
        return None;
    }
    let info = types.get(ty)?;
    if info.is_zst {
        return Some(jsast::undefined());
    }
    match &info.kind {
        TypeKind::Zst => Some(jsast::undefined()),
        TypeKind::Scalar(ScalarKind::Bool) => Some(jsast::boolean(false)),
        TypeKind::Scalar(ScalarKind::Char | ScalarKind::Float { .. }) => Some(jsast::num(0)),
        TypeKind::Scalar(ScalarKind::Int { bits, .. }) => {
            if *bits > 32 { Some(jsast::bigint(0u32)) } else { Some(jsast::num(0)) }
        }
        TypeKind::Scalar(ScalarKind::FnPtr) => None,
        TypeKind::Ptr { .. } => (info.size == 4).then(|| jsast::num(0)),
        TypeKind::Enum { js_repr: EnumJsRepr::Number, .. } => Some(jsast::num(0)),
        TypeKind::Enum {
            js_repr: EnumJsRepr::Tag { fieldless },
            byte_layout:
                EnumByteLayout::Niche { niche_start, niche_value_start: 0, .. },
            variants,
            ..
        } => {
            let v = variants.get(*niche_start as usize)?;
            if !v.fields.is_empty() {
                return None;
            }
            let tag = if crate::value::use_int_tags() {
                jsast::num(f64::from(*niche_start))
            } else {
                jsast::string(v.name.clone())
            };
            if *fieldless {
                Some(tag)
            } else {
                Some(jsast::object(vec![(crate::value::tag_key().to_owned(), tag)]))
            }
        }
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            let f = fields.get(*idx)?;
            ir_zero_value(types, f.ty, depth + 1)
        }
        TypeKind::Struct { fields, transparent_field: None, .. } => {
            let mut entries = Vec::with_capacity(fields.len());
            for f in fields {
                if types.get(f.ty).is_some_and(|i| i.is_zst) {
                    continue;
                }
                entries.push((f.name.clone(), ir_zero_value(types, f.ty, depth + 1)?));
            }
            Some(jsast::object(entries))
        }
        TypeKind::Tuple { fields } => {
            let mut elems = Vec::with_capacity(fields.len());
            for f in fields {
                elems.push(ir_zero_value(types, f.ty, depth + 1)?);
            }
            Some(jsast::array(elems))
        }
        TypeKind::Array { elem, len } => {
            if *len > 64 {
                return None;
            }
            let mut elems = Vec::with_capacity(*len as usize);
            for _ in 0..*len {
                elems.push(ir_zero_value(types, *elem, depth + 1)?);
            }
            Some(jsast::array(elems))
        }
        _ => None,
    }
}
