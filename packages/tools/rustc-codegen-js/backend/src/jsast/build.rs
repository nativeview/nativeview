//! The convenience constructors every lowering builds its trees with.

use super::*;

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
/// observed ([`is_droppable`]), and a duplicated key declines the fold rather than guessing which
/// one JavaScript would have kept.
pub fn member(obj: Expr, name: impl Into<String>) -> Expr {
    let name = name.into();
    if let Expr::Object(entries) = &obj
        && let Some(value) = fold_property(entries, &name) {
            return value;
        }
    Expr::Member(Box::new(obj), name)
}

/// Whether reading `name` out of this object literal folds away to one of its entries.
///
/// The question [`member`] answers by folding, asked ahead of time: `body/queue/` moves an expression
/// to where it is read only when doing so does not duplicate it, and a slot literal substituted
/// into both halves of `p.buf[p.off]` duplicates nothing exactly when both reads fold.
pub fn folds_property(entries: &[(String, Expr)], name: &str) -> bool {
    fold_property(entries, name).is_some()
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

/// Whether an expression can be dropped without changing what the program does.
///
/// Deliberately narrow: anything that calls or assigns is kept.
pub(super) fn is_droppable(expr: &Expr) -> bool {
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
        Expr::Call(..)
        | Expr::New(..)
        | Expr::Assign(..) => false,
    }
}

/// `obj[index]`, spelled `obj.name` when the index is a fixed property name.
///
/// A slot whose `off` is a string names a field, so `p.buf[p.off]` on one folds to `x["field"]`;
/// that is the same property access as `x.field`, and the printer only puts the brackets back for
/// a name that is not an identifier.
pub fn index(obj: Expr, index: Expr) -> Expr {
    if let Expr::Str(name) = &index
        && is_plain_ident(name) {
            return member(obj, name.clone());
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
    if let [value] = args.as_slice()
        && is_already_copied(&name, value) {
            return args.remove(0);
        }
    call(member(id("__rt"), name), args)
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
