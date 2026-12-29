//! Expression algebraic simplifications and sound constant folding.

use super::super::*;
use super::pred::*;

/// Simplifies an expression used strictly in a boolean condition context (`if`, `while`, `?:`).
pub(super) fn simplify_cond(expr: &mut Expr) {
    simplify_expr(expr);
    loop {
        match expr {
            Expr::Unary(UnOp::Not, inner) if matches!(&**inner, Expr::Unary(UnOp::Not, _)) => {
                if let Expr::Unary(UnOp::Not, inner) = std::mem::replace(expr, Expr::Undefined)
                    && let Expr::Unary(UnOp::Not, orig) = *inner
                {
                    *expr = *orig;
                    continue;
                }
            }
            Expr::Call(callee, args)
                if args.len() == 1
                    && matches!(&**callee, Expr::Ident(id) if id == "Boolean") =>
            {
                *expr = args.remove(0);
                continue;
            }
            _ => break,
        }
    }
}

/// Bottom-up sound algebraic simplification and constant folding on a JS expression.
pub(crate) fn simplify_expr(expr: &mut Expr) {
    match expr {
        Expr::Member(obj, _) => simplify_expr(obj),
        Expr::Index(obj, idx) => {
            simplify_expr(obj);
            simplify_expr(idx);
        }
        Expr::Call(callee, args) | Expr::New(callee, args) => {
            simplify_expr(callee);
            for arg in args {
                simplify_expr(arg);
            }
        }
        Expr::Unary(_, op) => simplify_expr(op),
        Expr::Binary(_, lhs, rhs) => {
            simplify_expr(lhs);
            simplify_expr(rhs);
        }
        Expr::Assign(lhs, rhs) => {
            simplify_expr(lhs);
            simplify_expr(rhs);
        }
        Expr::Cond(test, cons, alt) => {
            simplify_cond(test);
            simplify_expr(cons);
            simplify_expr(alt);
        }
        Expr::Object(entries) => {
            for (_, v) in entries {
                simplify_expr(v);
            }
        }
        Expr::Array(items) | Expr::Seq(items) => {
            for item in items {
                simplify_expr(item);
            }
        }
        Expr::Arrow(_, ArrowBody::Expr(b)) => simplify_expr(b),
        Expr::Num(_)
        | Expr::BigInt(_)
        | Expr::Str(_)
        | Expr::Bool(_)
        | Expr::Undefined
        | Expr::Null
        | Expr::Ident(_) => return,
    }

    let taken = std::mem::replace(expr, Expr::Undefined);
    *expr = fold_expr_once(taken);
}

fn fold_expr_once(expr: Expr) -> Expr {
    match expr {
        Expr::Unary(UnOp::Not, inner) => fold_not(*inner),
        Expr::Unary(UnOp::BitNot, inner) => match *inner {
            Expr::Num(n) => Expr::Num(f64::from(!js_to_i32(n))),
            Expr::Binary(BinOp::BitOr | BinOp::UShr, x, rhs)
                if is_zero_num(&rhs) && is_known_number(&x) =>
            {
                Expr::Unary(UnOp::BitNot, x)
            }
            other => Expr::Unary(UnOp::BitNot, Box::new(other)),
        },
        Expr::Unary(UnOp::Neg, inner) => match *inner {
            Expr::Num(n) if n.is_finite() => Expr::Num(-n),
            other => Expr::Unary(UnOp::Neg, Box::new(other)),
        },
        Expr::Cond(test, cons, alt) => match *test {
            Expr::Bool(true) => *cons,
            Expr::Bool(false) => *alt,
            Expr::Unary(UnOp::Not, inner) => Expr::Cond(inner, alt, cons),
            other => {
                if *cons == Expr::Bool(true) && *alt == Expr::Bool(false) && is_known_bool(&other) {
                    other
                } else if *cons == Expr::Bool(false)
                    && *alt == Expr::Bool(true)
                    && is_known_bool(&other)
                {
                    fold_not(other)
                } else {
                    Expr::Cond(Box::new(other), cons, alt)
                }
            }
        },
        Expr::Binary(op, lhs, rhs) => fold_binary(op, *lhs, *rhs),
        Expr::Call(callee, args) => fold_call(*callee, args),
        other => other,
    }
}

fn fold_not(inner: Expr) -> Expr {
    match inner {
        Expr::Bool(b) => Expr::Bool(!b),
        Expr::Binary(BinOp::StrictEq, a, b) => Expr::Binary(BinOp::StrictNe, a, b),
        Expr::Binary(BinOp::StrictNe, a, b) => Expr::Binary(BinOp::StrictEq, a, b),
        Expr::Binary(op @ (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), a, b)
            if is_never_nan(&a) && is_never_nan(&b) =>
        {
            let inv = match op {
                BinOp::Lt => BinOp::Ge,
                BinOp::Le => BinOp::Gt,
                BinOp::Gt => BinOp::Le,
                _ => BinOp::Lt,
            };
            Expr::Binary(inv, a, b)
        }
        Expr::Unary(UnOp::Not, orig) if is_known_bool(&orig) => *orig,
        other => Expr::Unary(UnOp::Not, Box::new(other)),
    }
}

fn fold_binary(op: BinOp, lhs: Expr, rhs: Expr) -> Expr {
    match (op, &lhs) {
        (BinOp::And, Expr::Bool(false)) => return Expr::Bool(false),
        (BinOp::And, Expr::Bool(true)) => return rhs,
        (BinOp::Or, Expr::Bool(true)) => return Expr::Bool(true),
        (BinOp::Or, Expr::Bool(false)) => return rhs,
        _ => {}
    }

    match (op, &lhs, &rhs) {
        (BinOp::StrictEq, e, Expr::Bool(true)) | (BinOp::StrictNe, e, Expr::Bool(false))
            if is_known_bool(e) =>
        {
            return lhs;
        }
        (BinOp::StrictEq, e, Expr::Bool(false)) | (BinOp::StrictNe, e, Expr::Bool(true))
            if is_known_bool(e) =>
        {
            return fold_not(lhs);
        }
        _ => {}
    }

    if let (Expr::Num(a), Expr::Num(b)) = (&lhs, &rhs)
        && let Some(folded) = fold_num_binary(op, *a, *b)
    {
        return folded;
    }

    if let (Some((an, am)), Some((bn, bm))) = (parse_bigint(&lhs), parse_bigint(&rhs))
        && let Some(folded) = fold_bigint_binary(op, an, am, bn, bm)
    {
        return folded;
    }

    match op {
        BinOp::BitOr if is_zero_num(&rhs) => fold_i32_wrap(lhs),
        BinOp::UShr if is_zero_num(&rhs) => fold_u32_wrap(lhs),
        BinOp::BitAnd => {
            let lhs = if is_known_number(&rhs) { strip_32bit_wrap(lhs) } else { lhs };
            let rhs = if is_known_number(&lhs) { strip_32bit_wrap(rhs) } else { rhs };
            if let (Expr::Binary(BinOp::BitAnd, inner, m1), Expr::Num(m2)) = (&lhs, &rhs)
                && let Expr::Num(m1v) = &**m1
            {
                let combined = js_to_i32(*m1v) & js_to_i32(*m2);
                if combined == -1 {
                    return fold_i32_wrap((**inner).clone());
                }
                return fold_binary(
                    BinOp::BitAnd,
                    (**inner).clone(),
                    Expr::Num(f64::from(combined)),
                );
            }
            Expr::Binary(BinOp::BitAnd, Box::new(lhs), Box::new(rhs))
        }
        BinOp::BitOr | BinOp::BitXor => {
            let lhs = if is_known_number(&rhs) { strip_32bit_wrap(lhs) } else { lhs };
            let rhs = if is_known_number(&lhs) { strip_32bit_wrap(rhs) } else { rhs };
            if is_zero_num(&rhs) && is_known_i32(&lhs) {
                return lhs;
            }
            Expr::Binary(op, Box::new(lhs), Box::new(rhs))
        }
        BinOp::Shl | BinOp::Shr | BinOp::UShr => {
            let num_shift = op == BinOp::UShr || is_known_number(&lhs) || is_known_number(&rhs);
            let lhs = if num_shift { strip_32bit_wrap(lhs) } else { lhs };
            let rhs = if num_shift { strip_shift_mask31(strip_32bit_wrap(rhs)) } else { rhs };
            if is_zero_num(&rhs) && num_shift {
                return if op == BinOp::UShr { fold_u32_wrap(lhs) } else { fold_i32_wrap(lhs) };
            }
            Expr::Binary(op, Box::new(lhs), Box::new(rhs))
        }
        BinOp::Add | BinOp::Sub
            if is_zero_num(&rhs) && (is_known_i32(&lhs) || is_known_u32(&lhs)) =>
        {
            lhs
        }
        _ => Expr::Binary(op, Box::new(lhs), Box::new(rhs)),
    }
}

fn fold_i32_wrap(expr: Expr) -> Expr {
    if let Expr::Num(n) = expr {
        return Expr::Num(f64::from(js_to_i32(n)));
    }
    if is_known_i32(&expr) {
        return expr;
    }
    if let Expr::Binary(BinOp::UShr, inner, rhs) = expr {
        if is_zero_num(&rhs) {
            return fold_i32_wrap(*inner);
        }
        return Expr::Binary(
            BinOp::BitOr,
            Box::new(Expr::Binary(BinOp::UShr, inner, rhs)),
            Box::new(Expr::Num(0.0)),
        );
    }
    Expr::Binary(BinOp::BitOr, Box::new(expr), Box::new(Expr::Num(0.0)))
}

fn fold_u32_wrap(expr: Expr) -> Expr {
    if let Expr::Num(n) = expr {
        return Expr::Num(f64::from(js_to_u32(n)));
    }
    if is_known_u32(&expr) {
        return expr;
    }
    if let Expr::Binary(BinOp::BitOr, inner, rhs) = expr {
        if is_zero_num(&rhs) {
            return fold_u32_wrap(*inner);
        }
        return Expr::Binary(
            BinOp::UShr,
            Box::new(Expr::Binary(BinOp::BitOr, inner, rhs)),
            Box::new(Expr::Num(0.0)),
        );
    }
    Expr::Binary(BinOp::UShr, Box::new(expr), Box::new(Expr::Num(0.0)))
}

fn fold_call(callee: Expr, mut args: Vec<Expr>) -> Expr {
    if is_member_of(&callee, "Math", "imul") && args.len() == 2 {
        let b = strip_32bit_wrap(args.pop().unwrap_or(Expr::Undefined));
        let a = strip_32bit_wrap(args.pop().unwrap_or(Expr::Undefined));
        if let (Expr::Num(x), Expr::Num(y)) = (&a, &b) {
            return Expr::Num(f64::from(js_to_i32(*x).wrapping_mul(js_to_i32(*y))));
        }
        return Expr::Call(Box::new(callee), vec![a, b]);
    }
    if is_member_of(&callee, "Math", "clz32") && args.len() == 1 {
        let a = strip_32bit_wrap(args.pop().unwrap_or(Expr::Undefined));
        if let Expr::Num(x) = a {
            return Expr::Num(f64::from(js_to_u32(x).leading_zeros()));
        }
        return Expr::Call(Box::new(callee), vec![a]);
    }
    if is_member_of(&callee, "Math", "fround")
        && args.len() == 1
        && matches!(&args[0], Expr::Call(c, inner) if inner.len() == 1 && is_member_of(c, "Math", "fround"))
    {
        return args.remove(0);
    }
    if matches!(&callee, Expr::Ident(id) if id == "BigInt") && args.len() == 1 {
        match &args[0] {
            Expr::Num(n)
                if n.is_finite()
                    && n.fract() == 0.0
                    && n.abs() < 9_007_199_254_740_992.0 =>
            {
                return Expr::BigInt((*n as i64).to_string());
            }
            Expr::BigInt(_) => return args.remove(0),
            _ => {}
        }
    }
    if matches!(&callee, Expr::Ident(id) if id == "Number")
        && args.len() == 1
        && let Some((neg, mag)) = parse_bigint(&args[0])
        && mag < (1u128 << 53)
    {
        let v = mag as f64;
        return Expr::Num(if neg && mag > 0 { -v } else { v });
    }
    if let Some(signed) = bigint_mask_kind(&callee)
        && args.len() == 2
        && let Expr::Num(bits_f) = args[0]
        && (1.0..=128.0).contains(&bits_f)
        && bits_f.fract() == 0.0
    {
        let bits = bits_f as u32;
        if let Some((neg, mag)) = parse_bigint(&args[1]) {
            return Expr::BigInt(truncate_bigint(signed, bits, neg, mag));
        }
        if matches!(
            &args[1],
            Expr::Call(inner_callee, inner_args)
                if bigint_mask_kind(inner_callee).is_some()
                    && inner_args.len() == 2
                    && matches!(
                        inner_args[0],
                        Expr::Num(inner_bits)
                            if inner_bits >= bits_f
                                && inner_bits <= 128.0
                                && inner_bits.fract() == 0.0
                    )
        ) && let Expr::Call(_, mut inner_args) = args.remove(1)
        {
            let inner_val = inner_args.remove(1);
            return fold_call(callee, vec![args.remove(0), inner_val]);
        }
    }
    Expr::Call(Box::new(callee), args)
}

fn fold_num_binary(op: BinOp, a: f64, b: f64) -> Option<Expr> {
    let is_safe_int = |x: f64| x.is_finite() && x.fract() == 0.0 && x.abs() <= 4_503_599_627_370_496.0;
    match op {
        BinOp::BitAnd => Some(Expr::Num(f64::from(js_to_i32(a) & js_to_i32(b)))),
        BinOp::BitOr => Some(Expr::Num(f64::from(js_to_i32(a) | js_to_i32(b)))),
        BinOp::BitXor => Some(Expr::Num(f64::from(js_to_i32(a) ^ js_to_i32(b)))),
        BinOp::Shl => Some(Expr::Num(f64::from(js_to_i32(a).wrapping_shl(js_to_u32(b) & 31)))),
        BinOp::Shr => Some(Expr::Num(f64::from(js_to_i32(a).wrapping_shr(js_to_u32(b) & 31)))),
        BinOp::UShr => Some(Expr::Num(f64::from(js_to_u32(a).wrapping_shr(js_to_u32(b) & 31)))),
        BinOp::Add if is_safe_int(a) && is_safe_int(b) => {
            let r = a + b;
            (r.is_finite()
                && r.abs() <= 9_007_199_254_740_991.0
                && !(r == 0.0 && r.is_sign_negative()))
            .then_some(Expr::Num(r))
        }
        BinOp::Sub if is_safe_int(a) && is_safe_int(b) => {
            let r = a - b;
            (r.is_finite()
                && r.abs() <= 9_007_199_254_740_991.0
                && !(r == 0.0 && r.is_sign_negative()))
            .then_some(Expr::Num(r))
        }
        BinOp::Mul if is_safe_int(a) && is_safe_int(b) => {
            let r = a * b;
            (r.is_finite()
                && r.abs() <= 9_007_199_254_740_991.0
                && !(r == 0.0 && r.is_sign_negative()))
            .then_some(Expr::Num(r))
        }
        BinOp::StrictEq => Some(Expr::Bool(a == b)),
        BinOp::StrictNe => Some(Expr::Bool(a != b)),
        BinOp::Lt => Some(Expr::Bool(a < b)),
        BinOp::Le => Some(Expr::Bool(a <= b)),
        BinOp::Gt => Some(Expr::Bool(a > b)),
        BinOp::Ge => Some(Expr::Bool(a >= b)),
        _ => None,
    }
}

fn fold_bigint_binary(op: BinOp, an: bool, am: u128, bn: bool, bm: u128) -> Option<Expr> {
    let cmp = match (an && am > 0, bn && bm > 0) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (false, false) => am.cmp(&bm),
        (true, true) => bm.cmp(&am),
    };
    match op {
        BinOp::StrictEq => return Some(Expr::Bool(cmp == std::cmp::Ordering::Equal)),
        BinOp::StrictNe => return Some(Expr::Bool(cmp != std::cmp::Ordering::Equal)),
        BinOp::Lt => return Some(Expr::Bool(cmp == std::cmp::Ordering::Less)),
        BinOp::Le => return Some(Expr::Bool(cmp != std::cmp::Ordering::Greater)),
        BinOp::Gt => return Some(Expr::Bool(cmp == std::cmp::Ordering::Greater)),
        BinOp::Ge => return Some(Expr::Bool(cmp != std::cmp::Ordering::Less)),
        _ => {}
    }
    match op {
        BinOp::BitAnd if !an && !bn => Some(Expr::BigInt((am & bm).to_string())),
        BinOp::BitOr if !an && !bn => Some(Expr::BigInt((am | bm).to_string())),
        BinOp::BitXor if !an && !bn => Some(Expr::BigInt((am ^ bm).to_string())),
        BinOp::Shl if !an && !bn && bm <= 127 => {
            let s = bm as u32;
            (am == 0 || am.leading_zeros() >= s).then(|| Expr::BigInt((am << s).to_string()))
        }
        BinOp::Shr if !bn && bm <= 127 => {
            let s = bm as u32;
            if !an || am == 0 {
                Some(Expr::BigInt((am >> s).to_string()))
            } else if s == 0 {
                Some(Expr::BigInt(format!("-{am}")))
            } else {
                let mag = ((am - 1) >> s) + 1;
                Some(Expr::BigInt(format!("-{mag}")))
            }
        }
        _ => None,
    }
}
