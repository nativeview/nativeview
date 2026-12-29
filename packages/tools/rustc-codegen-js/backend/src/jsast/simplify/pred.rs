//! Type/value predicates and exact ECMA-262 integer/BigInt conversion helpers.

use super::super::*;

pub(super) fn strip_32bit_wrap(expr: Expr) -> Expr {
    match expr {
        Expr::Binary(BinOp::BitOr | BinOp::UShr, inner, rhs) if is_zero_num(&rhs) => {
            strip_32bit_wrap(*inner)
        }
        other => other,
    }
}

pub(super) fn strip_shift_mask31(expr: Expr) -> Expr {
    if let Expr::Binary(BinOp::BitAnd, inner, mask) = expr {
        if matches!(&*mask, Expr::Num(n) if *n == 31.0) {
            return *inner;
        }
        return Expr::Binary(BinOp::BitAnd, inner, mask);
    }
    expr
}

pub(super) fn is_zero_num(expr: &Expr) -> bool {
    matches!(expr, Expr::Num(n) if *n == 0.0)
}

pub(super) fn is_member_of(expr: &Expr, obj: &str, prop: &str) -> bool {
    matches!(expr, Expr::Member(o, p) if matches!(&**o, Expr::Ident(id) if id == obj) && p == prop)
}

pub(super) fn bigint_mask_kind(callee: &Expr) -> Option<bool> {
    if is_member_of(callee, "BigInt", "asIntN") {
        Some(true)
    } else if is_member_of(callee, "BigInt", "asUintN") {
        Some(false)
    } else {
        None
    }
}

pub(super) fn parse_bigint(expr: &Expr) -> Option<(bool, u128)> {
    match expr {
        Expr::BigInt(s) => {
            let (neg, digits) = match s.strip_prefix('-') {
                Some(d) => (true, d),
                None => (false, s.as_str()),
            };
            let mag = digits.parse::<u128>().ok()?;
            Some((neg && mag > 0, mag))
        }
        Expr::Unary(UnOp::Neg, inner) => {
            let (neg, mag) = parse_bigint(inner)?;
            Some((!neg && mag > 0, mag))
        }
        _ => None,
    }
}

pub(super) fn truncate_bigint(signed: bool, bits: u32, neg: bool, mag: u128) -> String {
    let raw = if neg { mag.wrapping_neg() } else { mag };
    let mask = if bits == 128 { u128::MAX } else { (1u128 << bits) - 1 };
    let u = raw & mask;
    if !signed {
        return u.to_string();
    }
    let sign_bit = 1u128 << (bits - 1);
    if (u & sign_bit) != 0 {
        let abs_mag = ((!u) & mask).wrapping_add(1);
        format!("-{abs_mag}")
    } else {
        u.to_string()
    }
}

/// Exact ECMA-262 `ToUint32(n)`.
pub(super) fn js_to_u32(n: f64) -> u32 {
    if !n.is_finite() || n == 0.0 {
        return 0;
    }
    let mut rem = n.trunc() % 4_294_967_296.0;
    if rem < 0.0 {
        rem += 4_294_967_296.0;
    }
    rem as u32
}

/// Exact ECMA-262 `ToInt32(n)`.
pub(super) fn js_to_i32(n: f64) -> i32 {
    js_to_u32(n) as i32
}

pub(super) fn is_known_bool(expr: &Expr) -> bool {
    match expr {
        Expr::Bool(_) | Expr::Unary(UnOp::Not, _) => true,
        Expr::Binary(
            BinOp::StrictEq | BinOp::StrictNe | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge,
            _,
            _,
        ) => true,
        Expr::Binary(BinOp::And | BinOp::Or, a, b) => is_known_bool(a) && is_known_bool(b),
        Expr::Cond(_, a, b) => is_known_bool(a) && is_known_bool(b),
        _ => false,
    }
}

pub(super) fn is_known_number(expr: &Expr) -> bool {
    match expr {
        Expr::Num(_) => true,
        Expr::Binary(BinOp::UShr, _, _) => true,
        Expr::Binary(
            BinOp::BitOr | BinOp::BitAnd | BinOp::BitXor | BinOp::Shl | BinOp::Shr
            | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
            a,
            b,
        ) => is_known_number(a) || is_known_number(b),
        Expr::Binary(BinOp::Add, a, b) => is_known_number(a) && is_known_number(b),
        Expr::Unary(UnOp::BitNot | UnOp::Neg, a) => is_known_number(a),
        Expr::Call(callee, _) => {
            is_member_of(callee, "Math", "imul")
                || is_member_of(callee, "Math", "clz32")
                || is_member_of(callee, "Math", "fround")
                || matches!(&**callee, Expr::Ident(id) if id == "Number")
                || is_dv_num_get(callee)
        }
        Expr::Cond(_, a, b) => is_known_number(a) && is_known_number(b),
        _ => false,
    }
}

pub(super) fn is_known_i32(expr: &Expr) -> bool {
    match expr {
        Expr::Num(n) => {
            n.is_finite()
                && n.fract() == 0.0
                && *n >= f64::from(i32::MIN)
                && *n <= f64::from(i32::MAX)
                && !(*n == 0.0 && n.is_sign_negative())
        }
        Expr::Binary(BinOp::BitOr | BinOp::BitAnd | BinOp::BitXor | BinOp::Shl | BinOp::Shr, a, b) => {
            is_known_number(a) || is_known_number(b)
        }
        Expr::Binary(BinOp::UShr, _, rhs) => {
            matches!(&**rhs, Expr::Num(k) if k.is_finite() && (js_to_u32(*k) & 31) >= 1)
        }
        Expr::Unary(UnOp::BitNot, a) => is_known_number(a),
        Expr::Call(callee, _) => {
            is_member_of(callee, "Math", "imul")
                || is_member_of(callee, "Math", "clz32")
                || is_dv_i32_get(callee)
        }
        Expr::Cond(_, a, b) => is_known_i32(a) && is_known_i32(b),
        _ => false,
    }
}

pub(super) fn is_known_u32(expr: &Expr) -> bool {
    match expr {
        Expr::Num(n) => {
            n.is_finite()
                && n.fract() == 0.0
                && *n >= 0.0
                && *n <= f64::from(u32::MAX)
                && !(*n == 0.0 && n.is_sign_negative())
        }
        Expr::Binary(BinOp::UShr, _, _) => true,
        Expr::Binary(BinOp::BitAnd, a, b) => is_nonneg_i32_lit(a) || is_nonneg_i32_lit(b),
        Expr::Call(callee, _) => {
            is_member_of(callee, "Math", "clz32") || is_dv_u32_get(callee)
        }
        Expr::Cond(_, a, b) => is_known_u32(a) && is_known_u32(b),
        _ => false,
    }
}

fn is_nonneg_i32_lit(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Num(n)
            if n.is_finite() && n.fract() == 0.0 && *n >= 0.0 && *n <= f64::from(i32::MAX)
    )
}

pub(super) fn is_never_nan(expr: &Expr) -> bool {
    match expr {
        Expr::Num(n) => !n.is_nan(),
        Expr::BigInt(_) | Expr::Bool(_) => true,
        e if is_known_i32(e) || is_known_u32(e) => true,
        Expr::Call(callee, _) => bigint_mask_kind(callee).is_some(),
        _ => false,
    }
}

fn is_dv_num_get(callee: &Expr) -> bool {
    is_dv_i32_get(callee) || is_dv_u32_get(callee)
}

fn is_dv_i32_get(callee: &Expr) -> bool {
    matches!(
        callee,
        Expr::Member(obj, method)
            if is_member_of(obj, "__rt", "DV")
                && matches!(method.as_str(), "getInt8" | "getUint8" | "getInt16" | "getUint16" | "getInt32")
    )
}

fn is_dv_u32_get(callee: &Expr) -> bool {
    matches!(
        callee,
        Expr::Member(obj, method)
            if is_member_of(obj, "__rt", "DV")
                && matches!(method.as_str(), "getUint8" | "getUint16" | "getUint32")
    )
}
