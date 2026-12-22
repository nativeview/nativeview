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
    !matches!(info.kind, TypeKind::Scalar(_) | TypeKind::Ptr { .. } | TypeKind::Zst)
}

/// Adds a constant byte offset to a linear address expression.
pub(super) fn addr_offset(base: Expr, offset: u32) -> Expr {
    if offset == 0 {
        base
    } else {
        jsast::binary(BinOp::Add, base, jsast::num(offset as f64))
    }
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
        TypeKind::Ptr { pointee, .. } => {
            let raw = dv_get("getUint32", addr);
            if byte_set.contains(*pointee) {
                raw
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
        _ => addr,
    }
}

/// Stores `value` of type `ty` into linear memory at `addr`.
pub(super) fn store_linear(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    addr: Expr,
    value: Expr,
) -> Vec<Stmt> {
    let Some(info) = types.get(ty) else { return Vec::new() };
    if info.is_zst || info.size == 0 {
        return Vec::new();
    }
    match &info.kind {
        TypeKind::Zst => Vec::new(),
        TypeKind::Scalar(scalar) => vec![store_scalar(*scalar, addr, value)],
        TypeKind::Ptr { pointee, .. } => {
            let encoded = if byte_set.contains(*pointee) {
                jsast::binary(BinOp::UShr, value, jsast::num(0))
            } else {
                jsast::rt_call("handle_of", vec![value])
            };
            vec![dv_set("setUint32", addr, encoded)]
        }
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            if let Some(f) = fields.get(*idx) {
                store_linear(types, byte_set, f.ty, addr_offset(addr, f.offset), value)
            } else {
                Vec::new()
            }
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
        EnumByteLayout::Direct { tag_offset, tag_size, tag_signed, .. } => {
            let tag_addr = addr_offset(addr, *tag_offset);
            load_scalar(
                ScalarKind::Int { bits: u16::from(*tag_size) * 8, signed: *tag_signed },
                tag_addr,
            )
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
