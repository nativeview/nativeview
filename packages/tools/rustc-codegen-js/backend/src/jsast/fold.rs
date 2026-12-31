//! Peephole folding and purity predicates used by [`super::build`] AST constructors.

use super::Expr;

/// Whether reading `name` out of this object literal folds away to one of its entries.
///
/// The question [`super::build::member`] answers by folding, asked ahead of time: `body/queue/`
/// moves an expression to where it is read only when doing so does not duplicate it, and a slot
/// literal substituted into both halves of `p.buf[p.off]` duplicates nothing exactly when both
/// reads fold.
pub fn folds_property(entries: &[(String, Expr)], name: &str) -> bool {
    fold_property(entries, name).is_some()
}

/// Whether writing `value` several times costs no more than evaluating it once and does the same
/// thing. An object literal can only be repeated by a caller who does nothing but read `reads` off it.
pub fn duplicable(value: &Expr, reads: &[&str]) -> bool {
    match value {
        Expr::Ident(_) | Expr::Num(_) | Expr::BigInt(_) | Expr::Bool(_) => true,
        Expr::Member(object, _) => duplicable(object, reads),
        Expr::Index(object, index) => {
            duplicable(object, reads)
                && matches!(&**index, Expr::Num(_) | Expr::Str(_) | Expr::Ident(_))
        }
        Expr::Object(entries) => {
            !reads.is_empty() && reads.iter().all(|name| folds_property(entries, name))
        }
        _ => false,
    }
}

/// The value an object literal gives `name`, when reading it can drop the other entries.
pub(super) fn fold_property(entries: &[(String, Expr)], name: &str) -> Option<Expr> {
    let mut found: Option<&Expr> = None;
    for (key, value) in entries {
        if key == name {
            // A repeated key is JavaScript's business, not this peephole's.
            if found.is_some() {
                return None;
            }
            found = Some(value);
        } else if !is_droppable(value) {
            return None;
        }
    }
    found.cloned()
}

/// Whether an expression can be dropped without changing what the program does in a slot literal
/// property fold (`fold_property`).
fn is_droppable(expr: &Expr) -> bool {
    match expr {
        Expr::Num(_)
        | Expr::BigInt(_)
        | Expr::Str(_)
        | Expr::Bool(_)
        | Expr::Undefined
        | Expr::Null
        | Expr::Ident(_)
        | Expr::Arrow(..) => true,
        Expr::Member(object, _) | Expr::Unary(_, object) => is_droppable(object),
        Expr::Index(lhs, rhs) | Expr::Binary(_, lhs, rhs) => is_droppable(lhs) && is_droppable(rhs),
        Expr::Cond(test, consequent, alternate) => {
            is_droppable(test) && is_droppable(consequent) && is_droppable(alternate)
        }
        Expr::Array(items) | Expr::Seq(items) => items.iter().all(is_droppable),
        Expr::Object(entries) => entries.iter().all(|(_, value)| is_droppable(value)),
        Expr::Call(..) | Expr::New(..) | Expr::Assign(..) => false,
    }
}

/// Whether an expression is strictly effect-free and cannot throw (no property/index derefs,
/// calls, allocations with side effects, or assignments). Safe to drop when discarding ZST write
/// RHS values or unused elements of a folded array literal.
pub(crate) fn is_effect_free(expr: &Expr) -> bool {
    match expr {
        Expr::Num(_)
        | Expr::BigInt(_)
        | Expr::Str(_)
        | Expr::Bool(_)
        | Expr::Undefined
        | Expr::Null
        | Expr::Ident(_)
        | Expr::Arrow(..) => true,
        Expr::Unary(_, operand) => is_effect_free(operand),
        Expr::Binary(_, lhs, rhs) => is_effect_free(lhs) && is_effect_free(rhs),
        Expr::Cond(test, consequent, alternate) => {
            is_effect_free(test) && is_effect_free(consequent) && is_effect_free(alternate)
        }
        Expr::Array(items) | Expr::Seq(items) => items.iter().all(is_effect_free),
        Expr::Object(entries) => entries.iter().all(|(_, value)| is_effect_free(value)),
        Expr::Member(..)
        | Expr::Index(..)
        | Expr::Call(..)
        | Expr::New(..)
        | Expr::Assign(..) => false,
    }
}

pub(super) fn fold_array_elem(mut items: Vec<Expr>, idx: usize) -> Result<Expr, Vec<Expr>> {
    if idx >= items.len() {
        return Err(items);
    }
    if !items.iter().enumerate().all(|(i, e)| i == idx || is_effect_free(e)) {
        return Err(items);
    }
    Ok(items.swap_remove(idx))
}

/// Simplifies `($t = rhs, mask($t))` to `mask(rhs)` when `$t` is a compiler temporary used
/// strictly once inside a pure single-chain masking expression (e.g. `($t0 = a + b, $t0 >>> 0)`
/// -> `a + b >>> 0`).
pub(super) fn try_inline_single_temp(init: &Expr, body: &Expr) -> Option<Expr> {
    let Expr::Assign(target, rhs) = init else { return None };
    let Expr::Ident(tmp) = &**target else { return None };
    if !tmp.starts_with("$t") {
        return None;
    }
    substitute_single_mask_chain(body, tmp, rhs)
}

fn substitute_single_mask_chain(expr: &Expr, tmp: &str, rhs: &Expr) -> Option<Expr> {
    match expr {
        Expr::Ident(name) if name == tmp => Some(rhs.clone()),
        Expr::Binary(op, lhs, lit) if matches!(&**lit, Expr::Num(_) | Expr::BigInt(_)) => {
            let inner = substitute_single_mask_chain(lhs, tmp, rhs)?;
            Some(Expr::Binary(*op, Box::new(inner), lit.clone()))
        }
        Expr::Call(callee, args)
            if args.len() == 2
                && matches!(&args[0], Expr::Num(_))
                && matches!(
                    &**callee,
                    Expr::Member(obj, m)
                        if matches!(&**obj, Expr::Ident(id) if id == "BigInt")
                            && matches!(m.as_str(), "asUintN" | "asIntN")
                ) =>
        {
            let inner = substitute_single_mask_chain(&args[1], tmp, rhs)?;
            Some(Expr::Call(callee.clone(), vec![args[0].clone(), inner]))
        }
        _ => None,
    }
}

/// Whether `__rt.<helper>(value)` is a copy whose result is what `value` already evaluates to.
///
/// * `shallow_copy` owes its caller a new outermost object. An array or object literal is one, and
///   so is the result of either copy helper.
/// * `clone_val` owes its caller a tree that is new at every level, so each level of a literal has
///   to be new too. A name inside one may stand for an aggregate, which keeps the copy.
pub fn is_already_copied(helper: &str, value: &Expr) -> bool {
    match helper {
        "shallow_copy" => {
            matches!(value, Expr::Array(_) | Expr::Object(_))
                || is_rt_call(value, "shallow_copy")
                || is_rt_call(value, "clone_val")
        }
        "clone_val" => is_new_at_every_level(value),
        "_own" => {
            is_new_at_every_level(value)
                || is_rt_call(value, "_own")
                || is_rt_call(value, "shallow_copy")
                || is_rt_call(value, "clone_val")
        }
        _ => false,
    }
}

fn is_new_at_every_level(value: &Expr) -> bool {
    match value {
        Expr::Num(_)
        | Expr::BigInt(_)
        | Expr::Str(_)
        | Expr::Bool(_)
        | Expr::Undefined
        | Expr::Null => true,
        Expr::Array(items) => items.iter().all(is_new_at_every_level),
        Expr::Object(entries) => entries.iter().all(|(_, value)| is_new_at_every_level(value)),
        _ => is_rt_call(value, "clone_val"),
    }
}

/// Whether `expr` is a call of the shim function `name`.
fn is_rt_call(expr: &Expr, name: &str) -> bool {
    matches!(expr, Expr::Call(callee, _) if rt_member(callee) == Some(name))
}

/// The shim function `callee` names, if it is one.
pub fn rt_member(callee: &Expr) -> Option<&str> {
    match callee {
        Expr::Member(object, name) if matches!(&**object, Expr::Ident(rt) if rt == "__rt") => {
            Some(name)
        }
        _ => None,
    }
}
