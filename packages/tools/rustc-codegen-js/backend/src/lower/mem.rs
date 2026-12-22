//! Linear-memory (`ArrayBuffer` / `DataView`) load, store, tag, and handle-table helpers.

use crate::classify::ByteSet;
use crate::ir::types::{EnumByteLayout, ScalarKind};
use crate::ir::{TypeId, TypeInfo, TypeKind, TypeTable};
use crate::jsast::{self, BinOp, Expr, Stmt};

/// Whether a type's JS representation in linear memory is an in-memory byte address (composite)
/// rather than an immediate JS scalar (number / BigInt / boolean).
pub(super) fn is_linear_aggregate(types: &TypeTable, byte_set: &ByteSet, ty: TypeId) -> bool {
    if !byte_set.contains(ty) {
        return false;
    }
    let Some(info) = types.get(ty) else { return false };
    if info.is_zst {
        return false;
    }
    match &info.kind {
        TypeKind::Scalar(_) | TypeKind::Ptr { .. } | TypeKind::Zst => false,
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Number, .. } => false,
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => fields
            .get(*idx)
            .is_some_and(|f| is_linear_aggregate(types, byte_set, f.ty)),
        _ => true,
    }
}

/// Adds a constant byte offset to a linear address expression, folding nested constant adds.
pub(super) fn addr_offset(base: Expr, offset: u32) -> Expr {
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

/// Reads a value of `ty` from linear memory at `addr`.
///
/// - Scalars are loaded via `__rt.U8` / `__rt.DV.get*(addr, true)`.
/// - Pointers are loaded as `u32`: returned directly if the pointee is byte-backed, or decoded
///   through `__rt.from_handle(...)` if the pointee stays in the Object model.
/// - Byte-backed aggregates evaluate to their linear address `addr` itself.
pub(super) fn load_linear(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    addr: Expr,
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
        // Transparent wrappers over a scalar/pointer load their inner field directly.
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            if let Some(f) = fields.get(*idx) {
                load_linear(types, byte_set, f.ty, addr_offset(addr, f.offset))
            } else {
                jsast::undefined()
            }
        }
        // Object-model composites read back out of a linear scratch slot (e.g. `transmute` into
        // a non-`ByteSet` `[u8; N]`, struct, tuple, or enum) must reconstruct their JS shape
        // rather than returning a raw linear byte address.
        TypeKind::Array { elem, len } if !byte_set.contains(ty) => {
            let stride = types.get(*elem).map_or(0, |i| i.size);
            let a = jsast::id("$a");
            let elems = (0..*len)
                .map(|i| load_linear(types, byte_set, *elem, addr_offset(a.clone(), (i as u32) * stride)))
                .collect();
            jsast::call(jsast::arrow(vec!["$a".to_owned()], jsast::array(elems)), vec![addr])
        }
        TypeKind::Struct { fields, transparent_field: None, .. } if !byte_set.contains(ty) => {
            let a = jsast::id("$a");
            let entries = fields
                .iter()
                .map(|f| (f.name.clone(), load_linear(types, byte_set, f.ty, addr_offset(a.clone(), f.offset))))
                .collect();
            jsast::call(jsast::arrow(vec!["$a".to_owned()], jsast::object(entries)), vec![addr])
        }
        TypeKind::Tuple { fields } | TypeKind::Closure { upvars: fields }
            if !byte_set.contains(ty) =>
        {
            let a = jsast::id("$a");
            let elems = fields
                .iter()
                .map(|f| load_linear(types, byte_set, f.ty, addr_offset(a.clone(), f.offset)))
                .collect();
            jsast::call(jsast::arrow(vec!["$a".to_owned()], jsast::array(elems)), vec![addr])
        }
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Tag { fieldless }, variants, .. }
            if !byte_set.contains(ty) =>
        {
            load_object_enum(types, byte_set, info, *fieldless, variants, addr)
        }
        _ => addr,
    }
}

fn load_object_enum(
    types: &TypeTable,
    byte_set: &ByteSet,
    info: &TypeInfo,
    fieldless: bool,
    variants: &[crate::ir::types::VariantLayout],
    addr: Expr,
) -> Expr {
    let a = jsast::id("$a");
    let build_variant = |v: &crate::ir::types::VariantLayout| -> Expr {
        if fieldless {
            return jsast::string(v.name.clone());
        }
        let mut entries = Vec::with_capacity(1 + v.fields.len());
        entries.push(("TAG".to_owned(), jsast::string(v.name.clone())));
        for f in &v.fields {
            entries.push((f.name.clone(), load_linear(types, byte_set, f.ty, addr_offset(a.clone(), f.offset))));
        }
        jsast::object(entries)
    };
    let discr = load_discriminant(info, a.clone());
    let discr_for = |idx: usize| -> Expr {
        if let TypeKind::Enum {
            byte_layout: EnumByteLayout::Direct { tag_size, discriminants, .. },
            ..
        } = &info.kind
        {
            let val = discriminants
                .iter()
                .find(|(v, _)| *v == idx as u32)
                .map(|(_, d)| *d)
                .unwrap_or(idx as u128);
            let fits_u32 = discriminants.iter().all(|(_, d)| *d <= u128::from(u32::MAX));
            if *tag_size > 4 && !fits_u32 {
                return jsast::bigint(val);
            }
            return jsast::num((val as u32) as f64);
        }
        jsast::num(idx as f64)
    };
    let mut expr = variants.first().map(build_variant).unwrap_or_else(jsast::undefined);
    for (idx, v) in variants.iter().enumerate().skip(1) {
        let cond = jsast::binary(BinOp::StrictEq, discr.clone(), discr_for(idx));
        expr = jsast::cond(cond, build_variant(v), expr);
    }
    jsast::call(jsast::arrow(vec!["$a".to_owned()], expr), vec![addr])
}

/// Stores `value` of type `ty` into linear memory at `addr`.
pub(super) fn store_linear(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    addr: Expr,
    value: Expr,
) -> Vec<Stmt> {
    store_linear_inner(types, byte_set, ty, addr, value, 0)
}

fn store_linear_inner(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    addr: Expr,
    value: Expr,
    depth: usize,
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
                store_linear_inner(types, byte_set, f.ty, addr_offset(addr, f.offset), value, depth)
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
            let mut body = store_linear_inner(types, byte_set, *elem, elem_addr, elem_val, depth + 1);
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
                ));
            }
            vec![Stmt::Block(stmts)]
        }
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Tag { fieldless }, variants, .. }
            if !byte_set.contains(ty) =>
        {
            let a_name = format!("$a{depth}");
            let v_name = format!("$v{depth}");
            let tag_expr = if *fieldless {
                jsast::id(&v_name)
            } else {
                jsast::member(jsast::id(&v_name), "TAG")
            };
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
                    ));
                }
                if let Some(tag_stmt) = store_discriminant(info, jsast::id(&a_name), idx as u32) {
                    branch.push(tag_stmt);
                }
                stmts.push(jsast::if_(
                    jsast::binary(BinOp::StrictEq, tag_expr.clone(), jsast::string(v.name.clone())),
                    branch,
                ));
            }
            vec![Stmt::Block(stmts)]
        }
        _ => {
            // Composite value is a linear address: copy its bytes into `addr`.
            vec![jsast::expr_stmt(jsast::rt_call(
                "lin_copy",
                vec![addr, value, jsast::num(info.size as f64)],
            ))]
        }
    }
}

/// Loads a scalar from linear memory at `addr`.
pub(super) fn load_scalar(scalar: ScalarKind, addr: Expr) -> Expr {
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
            // Little-endian 128-bit: lo | (hi << 64n).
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
pub(super) fn store_scalar(scalar: ScalarKind, addr: Expr, value: Expr) -> Stmt {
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
        ScalarKind::Int { bits: 64, signed: false } => dv_set("setBigUint64", addr, value),
        ScalarKind::Int { bits: 64, signed: true } => dv_set("setBigInt64", addr, value),
        ScalarKind::Int { bits: 128, .. } => {
            let mask64 = jsast::bigint(u64::MAX);
            let lo = jsast::binary(BinOp::BitAnd, value.clone(), mask64);
            let hi = jsast::binary(BinOp::Shr, value, jsast::bigint(64u32));
            jsast::expr_stmt(jsast::seq(vec![
                dv_set_expr("setBigUint64", addr.clone(), lo),
                dv_set_expr("setBigUint64", addr_offset(addr, 8), hi),
            ]))
        }
        ScalarKind::Int { .. } => dv_set("setUint32", addr, value),
    }
}

/// Reads an enum discriminant from linear memory at `addr`.
pub(super) fn load_discriminant(info: &TypeInfo, addr: Expr) -> Expr {
    let (TypeKind::Enum { byte_layout, .. } | TypeKind::Coroutine { byte_layout, .. }) = &info.kind
    else {
        return jsast::num(0);
    };
    match byte_layout {
        EnumByteLayout::Empty => jsast::num(0),
        EnumByteLayout::Single { variant } => jsast::num(*variant as f64),
        EnumByteLayout::Direct { tag_offset, tag_size, tag_signed, discriminants } => {
            let tag_addr = addr_offset(addr, *tag_offset);
            let raw = load_scalar(
                ScalarKind::Int { bits: u16::from(*tag_size) * 8, signed: *tag_signed },
                tag_addr,
            );
            if *tag_size > 4 && discriminants.iter().all(|(_, d)| *d <= u128::from(u32::MAX)) {
                jsast::call(jsast::id("Number"), vec![raw])
            } else {
                raw
            }
        }
        EnumByteLayout::Niche {
            tag_offset,
            tag_size,
            untagged_variant,
            niche_start,
            niche_end,
            niche_value_start,
        } => {
            let tag_addr = addr_offset(addr, *tag_offset);
            let raw = load_scalar(
                ScalarKind::Int { bits: u16::from(*tag_size) * 8, signed: false },
                tag_addr,
            );
            if *niche_start == *niche_end {
                let cmp = jsast::binary(
                    BinOp::StrictEq,
                    raw,
                    int_lit(u16::from(*tag_size) * 8, *niche_value_start),
                );
                jsast::cond(cmp, jsast::num(*niche_start as f64), jsast::num(*untagged_variant as f64))
            } else {
                // Multi-niche: `(raw - niche_value_start) <= (niche_end - niche_start)`
                let count = (*niche_end - *niche_start) as f64;
                let rel = jsast::binary(
                    BinOp::Sub,
                    raw,
                    int_lit(u16::from(*tag_size) * 8, *niche_value_start),
                );
                let in_range = jsast::binary(
                    BinOp::BitAnd,
                    jsast::binary(BinOp::Ge, rel.clone(), jsast::num(0)),
                    jsast::binary(BinOp::Le, rel.clone(), jsast::num(count)),
                );
                jsast::cond(
                    in_range,
                    jsast::binary(BinOp::Add, rel, jsast::num(*niche_start as f64)),
                    jsast::num(*untagged_variant as f64),
                )
            }
        }
    }
}

/// Writes an enum variant's tag into linear memory at `addr`.
pub(super) fn store_discriminant(info: &TypeInfo, addr: Expr, variant: u32) -> Option<Stmt> {
    let (TypeKind::Enum { byte_layout, .. } | TypeKind::Coroutine { byte_layout, .. }) = &info.kind
    else {
        return None;
    };
    match byte_layout {
        EnumByteLayout::Empty | EnumByteLayout::Single { .. } => None,
        EnumByteLayout::Direct { tag_offset, tag_size, tag_signed, discriminants } => {
            let discr = discriminants
                .iter()
                .find(|(v, _)| *v == variant)
                .map(|(_, d)| *d)
                .unwrap_or(u128::from(variant));
            let tag_addr = addr_offset(addr, *tag_offset);
            Some(store_scalar(
                ScalarKind::Int { bits: u16::from(*tag_size) * 8, signed: *tag_signed },
                tag_addr,
                int_lit(u16::from(*tag_size) * 8, discr),
            ))
        }
        EnumByteLayout::Niche {
            tag_offset,
            tag_size,
            untagged_variant,
            niche_start,
            niche_value_start,
            ..
        } => {
            if variant == *untagged_variant {
                return None;
            }
            let val = niche_value_start.wrapping_add(u128::from(variant - *niche_start));
            let tag_addr = addr_offset(addr, *tag_offset);
            Some(store_scalar(
                ScalarKind::Int { bits: u16::from(*tag_size) * 8, signed: false },
                tag_addr,
                int_lit(u16::from(*tag_size) * 8, val),
            ))
        }
    }
}

pub(super) fn int_lit(bits: u16, value: u128) -> Expr {
    if bits > 32 {
        jsast::bigint(value)
    } else {
        jsast::num((value as u32) as f64)
    }
}

fn rt_member(name: &str) -> Expr {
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

pub(super) use super::const_decode::decode_const_bytes;
