//! Linear-memory (`ArrayBuffer` / `DataView`) load, store, tag, and handle-table helpers.

use crate::classify::ByteSet;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::lin_static::LinStaticPool;

mod enum_layout;
mod scalar;
#[cfg(test)]
mod tests;

pub(in crate::lower) use crate::classify::is_scalar_tag_enum as is_zst_only_tag_enum;
pub(in crate::lower) use enum_layout::{load_discriminant, store_discriminant};
pub(in crate::lower) use scalar::{load_scalar, rt_member, store_scalar};
use scalar::{dv_get, dv_set};

/// Hoists constants into `pool`, or leaves them inline without one.
fn intern_in(mut pool: Option<&mut LinStaticPool>) -> impl FnMut(&str, Expr) -> Expr {
    move |stem, value| match pool.as_deref_mut() {
        Some(pool) => pool.intern_const(stem, value),
        None => value,
    }
}

/// [`crate::ptr::elem_kind`] for a program whose [`ByteSet`] is known.
pub(in crate::lower) fn elem_kind_pooled(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    pool: Option<&mut LinStaticPool>,
) -> Option<Expr> {
    crate::ptr::elem_kind(types, Some(byte_set), ty, &mut intern_in(pool))
}

/// Whether a type's JS representation in linear memory is an in-memory byte address (composite)
/// rather than an immediate JS scalar (number / BigInt / boolean / fieldless tag string).
pub(in crate::lower) fn is_linear_aggregate(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
) -> bool {
    if !byte_set.contains(ty) {
        return false;
    }
    let Some(info) = types.get(ty) else { return false };
    if info.is_zst {
        return false;
    }
    match &info.kind {
        TypeKind::Scalar(_) | TypeKind::Ptr { .. } | TypeKind::Zst => false,
        TypeKind::Enum {
            js_repr: crate::ir::types::EnumJsRepr::Number
                | crate::ir::types::EnumJsRepr::Tag { fieldless: true },
            ..
        } => false,
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => fields
            .get(*idx)
            .is_some_and(|f| is_linear_aggregate(types, byte_set, f.ty)),
        _ => true,
    }
}

/// Adds a constant byte offset to a linear address expression, folding nested constant adds.
pub(in crate::lower) fn addr_offset(base: Expr, offset: u32) -> Expr {
    if offset == 0 {
        return base;
    }
    if let Expr::Binary(BinOp::Add, inner, rhs) = base {
        if let Expr::Num(prev) = *rhs {
            return jsast::binary(BinOp::Add, *inner, jsast::num(prev + f64::from(offset)));
        }
        return jsast::binary(
            BinOp::Add,
            jsast::binary(BinOp::Add, *inner, *rhs),
            jsast::num(f64::from(offset)),
        );
    }
    jsast::binary(BinOp::Add, base, jsast::num(f64::from(offset)))
}

/// Reads a value of `ty` from linear memory at `addr` (without hoisting string tables).
#[cfg(test)]
pub(in crate::lower) fn load_linear(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    addr: Expr,
) -> Expr {
    load_linear_pooled(types, byte_set, ty, addr, None)
}

/// Reads a value of `ty` from linear memory at `addr`, optionally hoisting variant-name arrays
/// into `pool`.
pub(in crate::lower) fn load_linear_pooled(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    addr: Expr,
    mut pool: Option<&mut LinStaticPool>,
) -> Expr {
    let Some(info) = types.get(ty) else { return jsast::undefined() };
    if info.is_zst {
        return jsast::undefined();
    }
    match &info.kind {
        TypeKind::Zst => jsast::undefined(),
        TypeKind::Scalar(scalar) => load_scalar(*scalar, addr),
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Number, discr, .. } => {
            load_scalar((*discr).into(), addr)
        }
        TypeKind::Ptr { pointee, is_raw, .. } => {
            load_pointer(types, byte_set, *pointee, *is_raw, info.size == 8, addr, pool)
        }
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            if let Some(f) = fields.get(*idx) {
                load_linear_pooled(types, byte_set, f.ty, addr_offset(addr, f.offset), pool)
            } else {
                jsast::undefined()
            }
        }
        TypeKind::Array { elem, len } if !byte_set.contains(ty) => {
            let stride = types.get(*elem).map_or(0, |i| i.size);
            let atomic = matches!(addr, Expr::Ident(_) | Expr::Num(_));
            let a = if atomic { addr.clone() } else { jsast::id("$a") };
            let elems = (0..*len)
                .map(|i| {
                    load_linear_pooled(
                        types,
                        byte_set,
                        *elem,
                        addr_offset(a.clone(), (i as u32) * stride),
                        pool.as_deref_mut(),
                    )
                })
                .collect();
            let built = jsast::array(elems);
            if atomic { built } else { jsast::call(jsast::arrow(vec!["$a".to_owned()], built), vec![addr]) }
        }
        TypeKind::Struct { fields, transparent_field: None, .. } if !byte_set.contains(ty) => {
            let atomic = matches!(addr, Expr::Ident(_) | Expr::Num(_));
            let a = if atomic { addr.clone() } else { jsast::id("$a") };
            let entries = fields
                .iter()
                .filter(|f| !types.get(f.ty).is_some_and(|i| i.is_zst))
                .map(|f| {
                    (
                        f.name.clone(),
                        load_linear_pooled(
                            types,
                            byte_set,
                            f.ty,
                            addr_offset(a.clone(), f.offset),
                            pool.as_deref_mut(),
                        ),
                    )
                })
                .collect();
            let built = jsast::object(entries);
            if atomic { built } else { jsast::call(jsast::arrow(vec!["$a".to_owned()], built), vec![addr]) }
        }
        TypeKind::Tuple { fields } | TypeKind::Closure { upvars: fields }
            if !byte_set.contains(ty) =>
        {
            let atomic = matches!(addr, Expr::Ident(_) | Expr::Num(_));
            let a = if atomic { addr.clone() } else { jsast::id("$a") };
            let elems = fields
                .iter()
                .map(|f| {
                    load_linear_pooled(
                        types,
                        byte_set,
                        f.ty,
                        addr_offset(a.clone(), f.offset),
                        pool.as_deref_mut(),
                    )
                })
                .collect();
            let built = jsast::array(elems);
            if atomic { built } else { jsast::call(jsast::arrow(vec!["$a".to_owned()], built), vec![addr]) }
        }
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Tag { .. }, .. }
            if !byte_set.contains(ty) =>
        {
            enum_layout::load_object_enum(types, byte_set, ty, info, addr, pool)
        }
        _ => addr,
    }
}

/// Reads a pointer in the form code that dereferences it expects. A pointer to a type with an
/// element kind is a slot over that kind, or the enum object a reference to one is; a pointer to
/// an aggregate in linear memory is its address.
fn load_pointer(
    types: &TypeTable,
    byte_set: &ByteSet,
    pointee: TypeId,
    is_raw: bool,
    is_wide: bool,
    addr: Expr,
    pool: Option<&mut LinStaticPool>,
) -> Expr {
    let target = crate::classify::peel_transparent_id(types, pointee);
    let target_info = types.get(target);
    if is_wide {
        let elem = match target_info.map(|i| &i.kind) {
            Some(TypeKind::Str) if !is_raw => return jsast::rt_call("lin_load_str", vec![addr]),
            Some(TypeKind::Str) => None,
            Some(TypeKind::Slice(elem)) => elem_kind_pooled(types, byte_set, *elem, pool),
            _ => return jsast::rt_call("lin_load_fat", vec![addr]),
        };
        let kind = elem.unwrap_or_else(|| jsast::string("u8"));
        return jsast::rt_call("lin_load_slice", vec![addr, kind]);
    }
    let raw = dv_get("getUint32", addr);
    if byte_set.contains(target) {
        return raw;
    }
    match elem_kind_pooled(types, byte_set, target, pool) {
        Some(kind) if !is_raw && target_info.is_some_and(|i| i.is_indirect_js) => {
            jsast::rt_call("lin_get", vec![jsast::rt_call("from_handle", vec![raw]), kind])
        }
        Some(kind) => jsast::rt_call("from_handle_slot", vec![raw, kind]),
        None => jsast::rt_call("from_handle", vec![raw]),
    }
}

/// Stores `value` of type `ty` into linear memory at `addr` (without hoisting string tables).
#[cfg(test)]
pub(in crate::lower) fn store_linear(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    addr: Expr,
    value: Expr,
) -> Vec<Stmt> {
    store_linear_inner(types, byte_set, ty, addr, value, 0, None)
}

/// Stores `value` of type `ty` into linear memory at `addr`, optionally hoisting variant-name
/// arrays into `pool`.
pub(in crate::lower) fn store_linear_pooled(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    addr: Expr,
    value: Expr,
    pool: Option<&mut LinStaticPool>,
) -> Vec<Stmt> {
    store_linear_inner(types, byte_set, ty, addr, value, 0, pool)
}

fn store_linear_inner(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    addr: Expr,
    value: Expr,
    depth: usize,
    mut pool: Option<&mut LinStaticPool>,
) -> Vec<Stmt> {
    let Some(info) = types.get(ty) else { return Vec::new() };
    if info.is_zst || info.size == 0 || matches!(value, Expr::Undefined) {
        return Vec::new();
    }
    match &info.kind {
        TypeKind::Zst => Vec::new(),
        TypeKind::Scalar(scalar) => vec![store_scalar(*scalar, addr, value)],
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Number, discr, .. } => {
            vec![store_scalar((*discr).into(), addr, value)]
        }
        TypeKind::Ptr { pointee, .. } => {
            if info.size == 8 {
                if matches!(
                    types.get(*pointee).map(|i| &i.kind),
                    Some(TypeKind::Str | TypeKind::Slice(_))
                ) {
                    return vec![jsast::expr_stmt(jsast::rt_call(
                        "lin_store_slice",
                        vec![addr, value],
                    ))];
                }
                return vec![jsast::expr_stmt(jsast::rt_call(
                    "lin_store_fat",
                    vec![addr, value],
                ))];
            }
            // An erased pointer has to come back as the value it is, because nobody will know what
            // to make of an address; any other names a place whose address says it all.
            let target = crate::classify::peel_transparent_id(types, *pointee);
            let encoded = if byte_set.contains(target) {
                jsast::binary(BinOp::UShr, value, jsast::num(0))
            } else if elem_kind_pooled(types, byte_set, target, None).is_some() {
                jsast::rt_call("handle_of", vec![value])
            } else {
                jsast::rt_call("object_handle", vec![value])
            };
            vec![dv_set("setUint32", addr, encoded)]
        }
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            if let Some(f) = fields.get(*idx) {
                store_linear_inner(
                    types,
                    byte_set,
                    f.ty,
                    addr_offset(addr, f.offset),
                    value,
                    depth,
                    pool,
                )
            } else {
                Vec::new()
            }
        }
        TypeKind::Array { elem, len } if !byte_set.contains(ty) => {
            let stride = types.get(*elem).map_or(0, |i| i.size);
            if *len == 0 || stride == 0 {
                return Vec::new();
            }
            let a_name = format!("$a{depth}");
            let v_name = format!("$v{depth}");
            let i_name = format!("$i{depth}");
            let elem_addr = jsast::binary(
                BinOp::Add,
                jsast::id(&a_name),
                jsast::binary(BinOp::Mul, jsast::id(&i_name), jsast::num(stride as f64)),
            );
            let elem_val = jsast::index(jsast::id(&v_name), jsast::id(&i_name));
            let mut body = store_linear_inner(
                types,
                byte_set,
                *elem,
                elem_addr,
                elem_val,
                depth + 1,
                pool,
            );
            body.push(jsast::assign_stmt(
                jsast::id(&i_name),
                jsast::binary(BinOp::Add, jsast::id(&i_name), jsast::num(1)),
            ));
            vec![Stmt::Block(vec![
                Stmt::Const(a_name, addr),
                Stmt::Const(v_name, value),
                Stmt::Let(i_name.clone(), Some(jsast::num(0))),
                Stmt::While(
                    jsast::binary(BinOp::Lt, jsast::id(&i_name), jsast::num(*len as f64)),
                    body,
                ),
            ])]
        }
        TypeKind::Struct { fields, transparent_field: None, .. } if !byte_set.contains(ty) => {
            let a_name = format!("$a{depth}");
            let v_name = format!("$v{depth}");
            let mut stmts = vec![
                Stmt::Const(a_name.clone(), addr),
                Stmt::Const(v_name.clone(), value),
            ];
            for f in fields {
                stmts.extend(store_linear_inner(
                    types,
                    byte_set,
                    f.ty,
                    addr_offset(jsast::id(&a_name), f.offset),
                    jsast::member(jsast::id(&v_name), f.name.clone()),
                    depth + 1,
                    pool.as_deref_mut(),
                ));
            }
            vec![Stmt::Block(stmts)]
        }
        TypeKind::Tuple { fields } | TypeKind::Closure { upvars: fields }
            if !byte_set.contains(ty) =>
        {
            let a_name = format!("$a{depth}");
            let v_name = format!("$v{depth}");
            let mut stmts = vec![
                Stmt::Const(a_name.clone(), addr),
                Stmt::Const(v_name.clone(), value),
            ];
            for (i, f) in fields.iter().enumerate() {
                stmts.extend(store_linear_inner(
                    types,
                    byte_set,
                    f.ty,
                    addr_offset(jsast::id(&a_name), f.offset),
                    jsast::index(jsast::id(&v_name), jsast::num(i as f64)),
                    depth + 1,
                    pool.as_deref_mut(),
                ));
            }
            vec![Stmt::Block(stmts)]
        }
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Tag { fieldless }, variants, .. }
            if !byte_set.contains(ty) =>
        {
            if let Some(fast) = enum_layout::try_store_simple_fieldless_enum(
                types,
                ty,
                info,
                &addr,
                &value,
                pool.as_deref_mut(),
            ) {
                return fast;
            }
            let a_name = format!("$a{depth}");
            let v_name = format!("$v{depth}");
            let tag_expr = if *fieldless {
                jsast::id(&v_name)
            } else {
                jsast::member(jsast::id(&v_name), crate::value::tag_key())
            };
            let mut stmts = vec![
                Stmt::Const(a_name.clone(), addr),
                Stmt::Const(v_name.clone(), value),
            ];
            for (index, v) in (0u32..).zip(variants) {
                let mut branch = Vec::new();
                for f in &v.fields {
                    branch.extend(store_linear_inner(
                        types,
                        byte_set,
                        f.ty,
                        addr_offset(jsast::id(&a_name), f.offset),
                        jsast::member(jsast::id(&v_name), f.name.clone()),
                        depth + 1,
                        pool.as_deref_mut(),
                    ));
                }
                let tagged = info.kind.tagged();
                branch.extend(tagged.and_then(|of| store_discriminant(of, jsast::id(&a_name), index)));
                let expected = crate::value::tag_literal(&v.name, index);
                stmts.push(jsast::if_(
                    jsast::binary(BinOp::StrictEq, tag_expr.clone(), expected),
                    branch,
                ));
            }
            vec![Stmt::Block(stmts)]
        }
        _ => vec![jsast::expr_stmt(jsast::rt_call(
            "lin_copy",
            vec![addr, value, jsast::num(info.size as f64)],
        ))],
    }
}
