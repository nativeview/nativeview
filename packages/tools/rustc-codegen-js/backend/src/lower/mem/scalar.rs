//! Scalar linear-memory (`DataView` / `U8`) load/store and slice-load helpers.

use crate::classify::ByteSet;
use crate::ir::types::ScalarKind;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::addr_offset;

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
            if is_bigint_literal(&v) {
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

/// True when `value` is a pure BigInt literal (including negated literals like `-5n`).
fn is_bigint_literal(value: &Expr) -> bool {
    matches!(value, Expr::BigInt(_))
        || matches!(value, Expr::Unary(jsast::UnOp::Neg, inner) if matches!(&**inner, Expr::BigInt(_)))
}

/// Coerces an uninitialized `MaybeUninit<u64/i64/u128/i128>` (`undefined`) to `0n` before
/// passing it to `DataView.setBig*64` or BigInt shifts, which otherwise throw a `TypeError`.
fn bigint_or_zero(value: Expr) -> Expr {
    if is_bigint_literal(&value) {
        value
    } else if matches!(value, Expr::Undefined) {
        jsast::bigint(0u32)
    } else {
        jsast::binary(BinOp::Nullish, value, jsast::bigint(0u32))
    }
}

pub(in crate::lower) fn int_lit(bits: u16, value: u128) -> Expr {
    if bits > 32 {
        jsast::bigint(value)
    } else {
        jsast::num((value as u32) as f64)
    }
}

pub(in crate::lower) fn rt_member(name: &str) -> Expr {
    jsast::member(jsast::id("__rt"), name)
}

pub(super) fn dv_get(method: &str, addr: Expr) -> Expr {
    let args = if method == "getInt8" || method == "getUint8" {
        vec![addr]
    } else {
        vec![addr, jsast::boolean(true)]
    };
    jsast::method_call(rt_member("DV"), method, args)
}

pub(super) fn dv_set_expr(method: &str, addr: Expr, value: Expr) -> Expr {
    let args = if method == "setInt8" || method == "setUint8" {
        vec![addr, value]
    } else {
        vec![addr, value, jsast::boolean(true)]
    };
    jsast::method_call(rt_member("DV"), method, args)
}

pub(super) fn dv_set(method: &str, addr: Expr, value: Expr) -> Stmt {
    jsast::expr_stmt(dv_set_expr(method, addr, value))
}

pub(super) fn slice_load_args(
    types: &TypeTable,
    byte_set: &ByteSet,
    elem: TypeId,
    addr: Expr,
) -> Vec<Expr> {
    if let Some(kind) = super::super::operand::scalar_slot_kind(types, elem) {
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
                            super::super::operand::scalar_slot_kind(types, *inner).unwrap_or("u8");
                        return vec![addr, jsast::string("slice"), jsast::string(inner_kind)];
                    }
                    _ => {}
                }
            }
            TypeKind::Ptr { pointee, .. } if elem_info.size == 4 => {
                let kind = if byte_set.contains(*pointee)
                    && super::super::operand::scalar_slot_kind(types, *pointee).is_none()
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
