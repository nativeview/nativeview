//! Linear-memory (`ArrayBuffer` / `DataView`) load, store, tag, and handle-table helpers.

use crate::classify::ByteSet;
use crate::ir::types::ScalarKind;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::lin_static::LinStaticPool;

mod enum_layout;

pub(in crate::lower) use crate::classify::is_scalar_tag_enum as is_zst_only_tag_enum;
pub(in crate::lower) use super::const_decode::decode_const_bytes;
pub(in crate::lower) use enum_layout::{
    load_discriminant, store_discriminant, zst_tag_enum_view_call,
};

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
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Number, .. } => {
            load_scalar(super::operand::enum_number_scalar(info), addr)
        }
        TypeKind::Ptr { pointee, is_raw, .. } => {
            if info.size == 8 {
                match types.get(*pointee).map(|i| &i.kind) {
                    Some(TypeKind::Str) if !*is_raw => {
                        return jsast::rt_call("lin_load_str", vec![addr]);
                    }
                    Some(TypeKind::Str) => {
                        return jsast::rt_call(
                            "lin_load_slice",
                            vec![addr, jsast::string("u8")],
                        );
                    }
                    Some(TypeKind::Slice(elem)) => {
                        return jsast::rt_call(
                            "lin_load_slice",
                            slice_load_args(types, byte_set, *elem, addr),
                        );
                    }
                    _ => return jsast::rt_call("lin_load_fat", vec![addr]),
                }
            }
            let raw = dv_get("getUint32", addr);
            let pointee_scalar = super::operand::scalar_slot_kind(types, *pointee);
            if info.size == 4 && byte_set.contains(*pointee) && pointee_scalar.is_none() {
                raw
            } else if info.size == 4
                && !*is_raw
                && let Some(kind) = pointee_scalar
            {
                jsast::rt_call("from_handle_slot", vec![raw, jsast::string(kind)])
            } else {
                jsast::rt_call("from_handle", vec![raw])
            }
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
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Number, .. } => {
            vec![store_scalar(super::operand::enum_number_scalar(info), addr, value)]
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
            let encoded = if info.size == 4
                && byte_set.contains(*pointee)
                && super::operand::scalar_slot_kind(types, *pointee).is_none()
            {
                jsast::binary(BinOp::UShr, value, jsast::num(0))
            } else {
                jsast::rt_call("handle_of", vec![value])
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
            let int_tags = crate::value::use_int_tags();
            let mut stmts = vec![
                Stmt::Const(a_name.clone(), addr),
                Stmt::Const(v_name.clone(), value),
            ];
            for (idx, v) in variants.iter().enumerate() {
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
                if let Some(tag_stmt) = store_discriminant(info, jsast::id(&a_name), idx as u32) {
                    branch.push(tag_stmt);
                }
                let expected = if int_tags {
                    jsast::num(idx as f64)
                } else {
                    jsast::string(v.name.clone())
                };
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

/// Loads a scalar from linear memory at `addr`.
pub(in crate::lower) fn load_scalar(scalar: ScalarKind, addr: Expr) -> Expr {
    match scalar {
        ScalarKind::Bool => jsast::binary(
            BinOp::StrictNe,
            jsast::index(rt_member("U8"), addr),
            jsast::num(0),
        ),
        ScalarKind::Char => dv_get("getUint32", addr),
        ScalarKind::FnPtr => jsast::rt_call("from_handle", vec![dv_get("getUint32", addr)]),
        ScalarKind::Float { bits: 32 } => dv_get("getFloat32", addr),
        ScalarKind::Float { .. } => dv_get("getFloat64", addr),
        ScalarKind::Int { bits: 8, signed: false } => jsast::index(rt_member("U8"), addr),
        ScalarKind::Int { bits: 8, signed: true } => dv_get("getInt8", addr),
        ScalarKind::Int { bits: 16, signed: false } => dv_get("getUint16", addr),
        ScalarKind::Int { bits: 16, signed: true } => dv_get("getInt16", addr),
        ScalarKind::Int { bits: 32, signed: false } => dv_get("getUint32", addr),
        ScalarKind::Int { bits: 32, signed: true } => dv_get("getInt32", addr),
        ScalarKind::Int { bits: 64, signed: false } => dv_get("getBigUint64", addr),
        ScalarKind::Int { bits: 64, signed: true } => dv_get("getBigInt64", addr),
        ScalarKind::Int { bits: 128, signed } => {
            let lo = dv_get("getBigUint64", addr.clone());
            let hi = dv_get(
                if signed { "getBigInt64" } else { "getBigUint64" },
                addr_offset(addr, 8),
            );
            jsast::binary(
                BinOp::BitOr,
                lo,
                jsast::binary(BinOp::Shl, hi, jsast::bigint(64u32)),
            )
        }
        ScalarKind::Int { .. } => dv_get("getUint32", addr),
    }
}

/// Stores a scalar into linear memory at `addr`.
pub(in crate::lower) fn store_scalar(scalar: ScalarKind, addr: Expr, value: Expr) -> Stmt {
    match scalar {
        ScalarKind::Bool => jsast::assign_stmt(
            jsast::index(rt_member("U8"), addr),
            jsast::cond(value, jsast::num(1), jsast::num(0)),
        ),
        ScalarKind::Char => dv_set("setUint32", addr, value),
        ScalarKind::FnPtr => dv_set("setUint32", addr, jsast::rt_call("handle_of", vec![value])),
        ScalarKind::Float { bits: 32 } => dv_set("setFloat32", addr, value),
        ScalarKind::Float { .. } => dv_set("setFloat64", addr, value),
        ScalarKind::Int { bits: 8, signed: false } => {
            jsast::assign_stmt(jsast::index(rt_member("U8"), addr), value)
        }
        ScalarKind::Int { bits: 8, signed: true } => dv_set("setInt8", addr, value),
        ScalarKind::Int { bits: 16, signed: false } => dv_set("setUint16", addr, value),
        ScalarKind::Int { bits: 16, signed: true } => dv_set("setInt16", addr, value),
        ScalarKind::Int { bits: 32, signed: false } => dv_set("setUint32", addr, value),
        ScalarKind::Int { bits: 32, signed: true } => dv_set("setInt32", addr, value),
        ScalarKind::Int { bits: 64, signed: false } => {
            dv_set("setBigUint64", addr, bigint_or_zero(value))
        }
        ScalarKind::Int { bits: 64, signed: true } => {
            dv_set("setBigInt64", addr, bigint_or_zero(value))
        }
        ScalarKind::Int { bits: 128, .. } => {
            let v = bigint_or_zero(value);
            let mask64 = jsast::bigint(u64::MAX);
            if matches!(v, Expr::Ident(_) | Expr::BigInt(_)) {
                let lo = jsast::binary(BinOp::BitAnd, v.clone(), mask64);
                let hi = jsast::binary(BinOp::Shr, v, jsast::bigint(64u32));
                jsast::expr_stmt(jsast::seq(vec![
                    dv_set_expr("setBigUint64", addr.clone(), lo),
                    dv_set_expr("setBigUint64", addr_offset(addr, 8), hi),
                ]))
            } else {
                let b = jsast::id("$b128");
                let lo = jsast::binary(BinOp::BitAnd, b.clone(), mask64);
                let hi = jsast::binary(BinOp::Shr, b, jsast::bigint(64u32));
                Stmt::Block(vec![
                    Stmt::Const("$b128".to_owned(), v),
                    dv_set("setBigUint64", addr.clone(), lo),
                    dv_set("setBigUint64", addr_offset(addr, 8), hi),
                ])
            }
        }
        ScalarKind::Int { .. } => dv_set("setUint32", addr, value),
    }
}

/// Coerces an uninitialized `MaybeUninit<u64/i64/u128/i128>` (`undefined`) to `0n` before
/// passing it to `DataView.setBig*64` or BigInt shifts, which otherwise throw a `TypeError`.
fn bigint_or_zero(value: Expr) -> Expr {
    match &value {
        Expr::BigInt(_) => value,
        Expr::Unary(jsast::UnOp::Neg, inner) if matches!(&**inner, Expr::BigInt(_)) => value,
        Expr::Undefined => jsast::bigint(0u32),
        _ => jsast::binary(BinOp::Nullish, value, jsast::bigint(0u32)),
    }
}

pub(in crate::lower) fn int_lit(bits: u16, value: u128) -> Expr {
    if bits > 32 {
        jsast::bigint(value)
    } else {
        jsast::num((value as u32) as f64)
    }
}

pub(super) fn rt_member(name: &str) -> Expr {
    jsast::member(jsast::id("__rt"), name)
}

fn dv_get(method: &str, addr: Expr) -> Expr {
    let args = if method == "getInt8" || method == "getUint8" {
        vec![addr]
    } else {
        vec![addr, jsast::boolean(true)]
    };
    jsast::method_call(rt_member("DV"), method, args)
}

fn dv_set_expr(method: &str, addr: Expr, value: Expr) -> Expr {
    let args = if method == "setInt8" || method == "setUint8" {
        vec![addr, value]
    } else {
        vec![addr, value, jsast::boolean(true)]
    };
    jsast::method_call(rt_member("DV"), method, args)
}

fn dv_set(method: &str, addr: Expr, value: Expr) -> Stmt {
    jsast::expr_stmt(dv_set_expr(method, addr, value))
}

fn slice_load_args(
    types: &TypeTable,
    byte_set: &ByteSet,
    elem: TypeId,
    addr: Expr,
) -> Vec<Expr> {
    if let Some(kind) = super::operand::scalar_slot_kind(types, elem) {
        return vec![addr, jsast::string(kind)];
    }
    if byte_set.contains(elem) {
        return vec![addr, jsast::string("u8")];
    }
    if let Some(elem_info) = types.get(elem) {
        match &elem_info.kind {
            TypeKind::Scalar(ScalarKind::FnPtr) => {
                return vec![addr, jsast::string("handle")];
            }
            TypeKind::Ptr { pointee, is_raw, .. } if elem_info.size == 8 => {
                match types.get(*pointee).map(|p| &p.kind) {
                    Some(TypeKind::Str) if !*is_raw => return vec![addr, jsast::string("str")],
                    Some(TypeKind::Str) => {
                        return vec![addr, jsast::string("slice"), jsast::string("u8")];
                    }
                    Some(TypeKind::Slice(inner)) => {
                        let inner_kind =
                            super::operand::scalar_slot_kind(types, *inner).unwrap_or("u8");
                        return vec![addr, jsast::string("slice"), jsast::string(inner_kind)];
                    }
                    _ => {}
                }
            }
            TypeKind::Ptr { pointee, .. } if elem_info.size == 4 => {
                let kind = if byte_set.contains(*pointee)
                    && super::operand::scalar_slot_kind(types, *pointee).is_none()
                {
                    "u32"
                } else {
                    "handle"
                };
                return vec![addr, jsast::string(kind)];
            }
            _ => {}
        }
    }
    vec![addr, jsast::string("u8")]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_stmt(stmt: Stmt) -> String {
        jsast::program_to_string_styled(&[stmt], jsast::Style::Compact).trim().to_owned()
    }

    #[test]
    fn bigint_store_uses_nullish_skips_neg_literals_and_binds_compound_128bit_once() {
        let neg_lit = jsast::unary(jsast::UnOp::Neg, jsast::bigint(5u32));
        let s_neg = render_stmt(store_scalar(
            ScalarKind::Int { bits: 64, signed: true },
            jsast::id("p"),
            neg_lit,
        ));
        assert_eq!(s_neg, "__rt.DV.setBigInt64(p,-5n,!0);");

        let or_expr = jsast::binary(BinOp::Or, jsast::id("a"), jsast::id("b"));
        let s_or = render_stmt(store_scalar(
            ScalarKind::Int { bits: 64, signed: false },
            jsast::id("p"),
            or_expr,
        ));
        assert_eq!(s_or, "__rt.DV.setBigUint64(p,(a||b)??0n,!0);");

        let call_expr = jsast::call(jsast::id("f"), vec![]);
        let s_128 = render_stmt(store_scalar(
            ScalarKind::Int { bits: 128, signed: false },
            jsast::id("p"),
            call_expr,
        ));
        assert_eq!(s_128.matches("f()").count(), 1, "compound 128-bit evaluated twice: {s_128}");
        assert!(s_128.contains("const $b128=f()??0n;"), "got: {s_128}");
    }
}
