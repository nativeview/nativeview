//! The convenience constructors every lowering builds its trees with.

use super::*;

pub use super::fold::{duplicable, folds_property, is_already_copied, rt_member};
pub(crate) use super::fold::is_effect_free;
use super::fold::{fold_array_elem, fold_property, try_inline_single_temp};

/// A number literal. Accepts anything that converts to `f64`, so `num(1)` works.
pub fn num(value: impl Into<f64>) -> Expr {
    Expr::Num(value.into())
}

/// A `BigInt` literal, printed with the trailing `n`. Accepts `i128` and `u128` alike.
pub fn bigint(value: impl fmt::Display) -> Expr {
    Expr::BigInt(value.to_string())
}

/// A string literal.
pub fn string(value: impl Into<String>) -> Expr {
    Expr::Str(value.into())
}

/// A boolean literal.
pub fn boolean(value: bool) -> Expr {
    Expr::Bool(value)
}

/// `undefined`, which is also the representation of unit and of zero sized types.
pub fn undefined() -> Expr {
    Expr::Undefined
}

/// `null`.
pub fn null() -> Expr {
    Expr::Null
}

/// An identifier reference.
pub fn id(name: impl Into<String>) -> Expr {
    Expr::Ident(name.into())
}

/// `obj.name`, with a property read out of an object literal folded away.
///
/// `{ buf: xs, off: 0 }.buf` is `xs`. The fold exists for the pointer model: a `&mut` to a local
/// is the slot literal `{ buf: x, off: 0 }`, dereferencing it is `p.buf[p.off]`, and putting the
/// two together without this would print `{ buf: x, off: 0 }.buf[{ buf: x, off: 0 }.off]` where
/// `x[0]` is meant. Every entry that is dropped has to be one whose evaluation could not be
/// observed, and a duplicated key declines the fold rather than guessing which one JavaScript
/// would have kept.
pub fn member(obj: Expr, name: impl Into<String>) -> Expr {
    let name = name.into();
    if let Expr::Object(entries) = &obj
        && let Some(value) = fold_property(entries, &name)
    {
        return value;
    }
    Expr::Member(Box::new(obj), name)
}

/// `obj[index]`, spelled `obj.name` when the index is a fixed property name, and folded directly
/// when indexing a fresh array literal (or comma sequence ending in one) by a constant integer
/// index whose dropped siblings are side-effect-free.
///
/// A slot whose `off` is a string names a field, so `p.buf[p.off]` on one folds to `x["field"]`;
/// that is the same property access as `x.field`, and the printer only puts the brackets back for
/// a name that is not an identifier. Likewise `[x][0]` (from `"rust-call"` argument packs) and
/// `($t0 = a + b, [$t0 >>> 0, $t0 >>> 0 !== $t0])[0|1]` fold away the dead tuple allocation.
pub fn index(obj: Expr, index: Expr) -> Expr {
    if let Expr::Str(name) = &index
        && is_plain_ident(name)
    {
        return member(obj, name.clone());
    }
    if let Expr::Num(n) = index
        && n >= 0.0
        && n.fract() == 0.0
        && n <= (usize::MAX as f64)
    {
        let idx = n as usize;
        match obj {
            Expr::Array(items) => match fold_array_elem(items, idx) {
                Ok(kept) => return kept,
                Err(items) => return Expr::Index(Box::new(Expr::Array(items)), Box::new(index)),
            },
            Expr::Seq(mut seq_items) => {
                if matches!(seq_items.last(), Some(Expr::Array(_)))
                    && let Some(Expr::Array(items)) = seq_items.pop()
                {
                    match fold_array_elem(items, idx) {
                        Ok(kept) => {
                            if seq_items.len() == 1
                                && let Some(simplified) = try_inline_single_temp(&seq_items[0], &kept)
                            {
                                return simplified;
                            }
                            seq_items.push(kept);
                            return if seq_items.len() == 1 {
                                seq_items.pop().unwrap_or(Expr::Undefined)
                            } else {
                                Expr::Seq(seq_items)
                            };
                        }
                        Err(items) => {
                            seq_items.push(Expr::Array(items));
                            return Expr::Index(Box::new(Expr::Seq(seq_items)), Box::new(index));
                        }
                    }
                }
                return Expr::Index(Box::new(Expr::Seq(seq_items)), Box::new(index));
            }
            other => return Expr::Index(Box::new(other), Box::new(index)),
        }
    }
    Expr::Index(Box::new(obj), Box::new(index))
}

/// `callee(args...)`.
pub fn call(callee: Expr, args: Vec<Expr>) -> Expr {
    Expr::Call(Box::new(callee), args)
}

/// `obj.name(args...)`.
pub fn method_call(obj: Expr, name: impl Into<String>, args: Vec<Expr>) -> Expr {
    call(member(obj, name), args)
}

/// `new callee(args...)`.
pub fn new(callee: Expr, args: Vec<Expr>) -> Expr {
    Expr::New(Box::new(callee), args)
}

/// A prefix operator application.
pub fn unary(op: UnOp, operand: Expr) -> Expr {
    Expr::Unary(op, Box::new(operand))
}

/// `-operand`.
pub fn neg(operand: Expr) -> Expr {
    unary(UnOp::Neg, operand)
}

/// `!operand`.
pub fn not(operand: Expr) -> Expr {
    unary(UnOp::Not, operand)
}

/// `~operand`.
pub fn bit_not(operand: Expr) -> Expr {
    unary(UnOp::BitNot, operand)
}

/// An infix operator application.
pub fn binary(op: BinOp, lhs: Expr, rhs: Expr) -> Expr {
    Expr::Binary(op, Box::new(lhs), Box::new(rhs))
}

/// `target = value`.
pub fn assign(target: Expr, value: Expr) -> Expr {
    Expr::Assign(Box::new(target), Box::new(value))
}

/// `test ? consequent : alternate`.
pub fn cond(test: Expr, consequent: Expr, alternate: Expr) -> Expr {
    Expr::Cond(Box::new(test), Box::new(consequent), Box::new(alternate))
}

/// An object literal.
pub fn object(entries: Vec<(String, Expr)>) -> Expr {
    Expr::Object(entries)
}

/// An object literal from string slices, to keep call sites short.
pub fn object_of(entries: Vec<(&str, Expr)>) -> Expr {
    Expr::Object(entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// An array literal, which is also how tuples and arrays are represented.
pub fn array(items: Vec<Expr>) -> Expr {
    Expr::Array(items)
}

/// An arrow function with an expression body.
pub fn arrow(params: Vec<String>, body: Expr) -> Expr {
    Expr::Arrow(params, ArrowBody::Expr(Box::new(body)))
}

/// A comma expression.
pub fn seq(items: Vec<Expr>) -> Expr {
    Expr::Seq(items)
}

/// `expr | 0`, the i32 wrap.
pub fn i32_wrap(expr: Expr) -> Expr {
    binary(BinOp::BitOr, expr, num(0))
}

/// `expr >>> 0`, the u32 wrap.
pub fn u32_wrap(expr: Expr) -> Expr {
    binary(BinOp::UShr, expr, num(0))
}

/// `expr << shift >> shift`, the sign extension for a value of `bits` bits.
pub fn sign_extend(bits: u32, expr: Expr) -> Expr {
    let shift = num(32u32.saturating_sub(bits));
    binary(
        BinOp::Shr,
        binary(BinOp::Shl, expr, shift.clone()),
        shift,
    )
}

/// `expr & mask`, the unsigned truncation to `bits` bits.
pub fn zero_extend(bits: u32, expr: Expr) -> Expr {
    let mask = if bits >= 32 { u32::MAX } else { (1u32 << bits) - 1 };
    binary(BinOp::BitAnd, expr, num(mask))
}

/// `Math.imul(lhs, rhs)`, the 32 bit multiply.
pub fn imul(lhs: Expr, rhs: Expr) -> Expr {
    call(member(id("Math"), "imul"), vec![lhs, rhs])
}

/// `Math.fround(expr)`, the rounding to `f32` precision.
pub fn fround(expr: Expr) -> Expr {
    call(member(id("Math"), "fround"), vec![expr])
}

/// `BigInt.asIntN(bits, expr)` or `BigInt.asUintN(bits, expr)`, the truncation of a `BigInt`.
pub fn bigint_mask(signed: bool, bits: u32, expr: Expr) -> Expr {
    let name = if signed { "asIntN" } else { "asUintN" };
    call(member(id("BigInt"), name), vec![num(bits), expr])
}

/// `BigInt(expr)`, the widening of a JS number to a `BigInt`. The argument has to be an integer
/// valued number; every masked integer this backend produces is one.
pub fn to_bigint(expr: Expr) -> Expr {
    call(id("BigInt"), vec![expr])
}

/// `Number(expr)`, the narrowing of a `BigInt` to a JS number. Truncate to the destination width
/// with [`bigint_mask`] first: past 2^53 the conversion rounds, and rounding before truncating
/// gives the wrong low bits.
pub fn to_number(expr: Expr) -> Expr {
    call(id("Number"), vec![expr])
}

/// `__rt.name(args...)`, a call into the runtime shim, with a copy of a fresh value folded away.
///
/// `__rt.shallow_copy([a, b])` is `[a, b]`: the literal builds a new array that nothing else can
/// name, so copying it only throws the first one away. See [`is_already_copied`].
pub fn rt_call(name: impl Into<String>, mut args: Vec<Expr>) -> Expr {
    let name = name.into();
    if matches!(name.as_str(), "shallow_copy" | "clone_val")
        && let [Expr::Call(callee, inner)] = args.as_mut_slice()
        && rt_member(callee) == Some("_own")
        && inner.len() == 1
    {
        args[0] = inner.remove(0);
    }
    if let [value] = args.as_slice()
        && is_already_copied(&name, value)
    {
        return args.remove(0);
    }
    call(member(id("__rt"), name), args)
}

/// An expression evaluated for its effect.
pub fn expr_stmt(expr: Expr) -> Stmt {
    Stmt::Expr(expr)
}

/// `target = value;`.
pub fn assign_stmt(target: Expr, value: Expr) -> Stmt {
    Stmt::Expr(assign(target, value))
}

/// `let name = init;`.
pub fn let_(name: impl Into<String>, init: Expr) -> Stmt {
    Stmt::Let(name.into(), Some(init))
}

/// `let a = 1, b, c = 3;`.
pub fn lets(decls: Vec<(String, Option<Expr>)>) -> Stmt {
    Stmt::Lets(decls)
}

/// `const name = init;`.
pub fn const_(name: impl Into<String>, init: Expr) -> Stmt {
    Stmt::Const(name.into(), init)
}

/// `return value;`.
pub fn ret(value: Expr) -> Stmt {
    Stmt::Return(Some(value))
}

/// `if (test) { .. }`.
pub fn if_(test: Expr, then: Vec<Stmt>) -> Stmt {
    Stmt::If(test, then, None)
}

/// `if (test) { .. } else { .. }`.
pub fn if_else(test: Expr, then: Vec<Stmt>, els: Vec<Stmt>) -> Stmt {
    Stmt::If(test, then, Some(els))
}

/// `switch (disc) { .. }`.
pub fn switch(disc: Expr, cases: Vec<SwitchCase>) -> Stmt {
    Stmt::Switch(disc, cases)
}

/// One `case` group. Several tests share one body, which is how fallthrough labels are built.
pub fn case(tests: Vec<Expr>, body: Vec<Stmt>) -> SwitchCase {
    SwitchCase { tests, body }
}

/// The `default` group.
pub fn default_case(body: Vec<Stmt>) -> SwitchCase {
    SwitchCase {
        tests: Vec::new(),
        body,
    }
}

/// `while (test) { .. }`.
pub fn while_(test: Expr, body: Vec<Stmt>) -> Stmt {
    Stmt::While(test, body)
}

/// `label: stmt`.
pub fn labeled(label: impl Into<String>, stmt: Stmt) -> Stmt {
    Stmt::Labeled(label.into(), Box::new(stmt))
}

/// `throw value;`.
pub fn throw(value: Expr) -> Stmt {
    Stmt::Throw(value)
}

/// `throw new Error("message");`.
pub fn throw_error(message: impl Into<String>) -> Stmt {
    throw(new(id("Error"), vec![string(message)]))
}

/// An unreachable/trap statement: `__rt.u()` in minified builds (aliased to a 2-char helper
/// like `$a()` at link time), or `throw new Error(message)` in readable builds.
pub fn trap(message: impl Into<String>) -> Stmt {
    if crate::opts::get().minify {
        expr_stmt(rt_call("u", Vec::new()))
    } else {
        throw_error(message)
    }
}

/// Whether `stmt` is a `throw` or minified `__rt.u()` trap statement.
pub fn is_trap(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Throw(_) => true,
        Stmt::Expr(Expr::Call(callee, args)) if args.is_empty() => {
            matches!(&**callee, Expr::Member(obj, prop) if matches!(&**obj, Expr::Ident(id) if id == "__rt") && prop == "u")
        }
        _ => false,
    }
}

/// A top level function declaration.
pub fn function(name: impl Into<String>, params: Vec<String>, body: Vec<Stmt>) -> Stmt {
    Stmt::FunctionDecl {
        name: name.into(),
        params,
        body,
    }
}

/// `import * as name from "source";`.
#[allow(dead_code)]
pub fn import_namespace(name: impl Into<String>, source: impl Into<String>) -> Stmt {
    Stmt::Import {
        specifiers: ImportSpecifiers::Namespace(name.into()),
        source: source.into(),
    }
}

/// `import { exported as local, .. } from "source";`.
pub fn import_named(names: Vec<(String, String)>, source: impl Into<String>) -> Stmt {
    Stmt::Import {
        specifiers: ImportSpecifiers::Named(names),
        source: source.into(),
    }
}

/// A `//` line comment.
pub fn comment(text: impl Into<String>) -> Stmt {
    Stmt::Comment(text.into())
}

/// What `build` makes of `value`, which it may write any number of times: anything that has to be
/// evaluated just once goes to a temporary first.
pub fn bind_once(
    value: Expr,
    fresh_temp: impl FnOnce() -> String,
    build: impl FnOnce(Expr) -> Expr,
) -> Expr {
    if duplicable(&value, &[]) {
        return build(value);
    }
    let tmp = id(fresh_temp());
    seq(vec![assign(tmp.clone(), value), build(tmp)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_folds_array_literal_and_overflow_seq_tuple() {
        assert_eq!(
            expr_to_string_styled(&index(array(vec![id("x")]), num(0)), Style::Compact),
            "x"
        );
        // Overflow tuple indexed at 0 collapses single-use `$t0` temp + array completely.
        let t = id("$t0");
        let wrapped = u32_wrap(t.clone());
        let overflow = binary(BinOp::StrictNe, wrapped.clone(), t.clone());
        let seq_expr = seq(vec![
            assign(t, binary(BinOp::Add, id("a"), id("b"))),
            array(vec![wrapped, overflow]),
        ]);
        assert_eq!(
            expr_to_string_styled(&index(seq_expr.clone(), num(0)), Style::Compact),
            "a+b>>>0"
        );
        // Overflow tuple indexed at 1 drops array allocation while keeping `$t0` evaluated once.
        assert_eq!(
            expr_to_string_styled(&index(seq_expr, num(1)), Style::Compact),
            "$t0=a+b,$t0>>>0!==$t0"
        );
        // Effectful or potentially throwing dropped siblings must NOT be folded away.
        let effectful = array(vec![call(id("side"), vec![]), id("y")]);
        assert_eq!(
            expr_to_string_styled(&index(effectful, num(1)), Style::Compact),
            "[side(),y][1]"
        );
        let member_sibling = array(vec![id("a"), member(id("b"), "field")]);
        assert_eq!(
            expr_to_string_styled(&index(member_sibling, num(0)), Style::Compact),
            "[a,b.field][0]"
        );
        let index_sibling = array(vec![id("a"), index(id("b"), num(0))]);
        assert_eq!(
            expr_to_string_styled(&index(index_sibling, num(0)), Style::Compact),
            "[a,b[0]][0]"
        );
        // Non-array last element of Seq must be preserved intact (never popped/discarded).
        assert_eq!(
            expr_to_string_styled(&index(seq(vec![id("a"), id("b")]), num(0)), Style::Compact),
            "(a,b)[0]"
        );
        assert_eq!(
            expr_to_string_styled(
                &index(seq(vec![call(id("side"), vec![]), member(id("x"), "y")]), num(0)),
                Style::Compact
            ),
            "(side(),x.y)[0]"
        );
    }

    #[test]
    fn a_value_is_evaluated_once_however_often_it_is_written() {
        let twice = |value: Expr| {
            let built = bind_once(value, || "$t0".to_owned(), |v| binary(BinOp::Or, v.clone(), v));
            program_to_string_styled(&[expr_stmt(built)], Style::Compact).trim().to_owned()
        };
        // A name, a literal and a field of either are written again, everything else is not.
        assert_eq!(twice(member(id("a"), "b")), "a.b||a.b;");
        assert_eq!(twice(index(id("a"), num(0))), "a[0]||a[0];");
        assert_eq!(twice(call(id("next"), vec![])), "$t0=next(),$t0||$t0;");
        assert_eq!(twice(member(call(id("next"), vec![]), "TAG")), "$t0=next().TAG,$t0||$t0;");
        assert_eq!(twice(index(id("a"), call(id("i"), vec![]))), "$t0=a[i()],$t0||$t0;");
        assert_eq!(twice(object_of(vec![("a", num(1))])), "$t0={a:1},$t0||$t0;");
    }
}
