//! Sound AST expression and statement peephole simplifications.
//!
//! Runs after `body/queue/` and structurizer emission (before prelude liveness filtering) on both
//! Object-model (`base/flow.rs`) and hybrid (`lower/`) function bodies, cutting both raw JS bytes
//! and V8 `--jitless` Ignition bytecode/register count while preserving strict JavaScript
//! semantics (signed/unsigned wrap, BigInt vs Number separation, NaN, side effects, and TDZ).

mod expr;
mod pred;
mod stmt;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use super::*;

pub(crate) use expr::simplify_expr;
pub(crate) use stmt::{compact_switch, stmts_use_label};

const MAX_STMT_ROUNDS: usize = 3;
const MAX_DEAD_WRITE_ROUNDS: usize = 4;

/// Simplifies a function body's expressions, (when `!preserve_locs`) control-flow statements, and
/// dead pure writes to function-local variables in `local_names`.
pub(crate) fn simplify_body(
    body: &mut Vec<Stmt>,
    local_names: &HashSet<String>,
    preserve_locs: bool,
) {
    if preserve_locs {
        for s in body.iter_mut() {
            simplify_stmt_exprs(s);
        }
        return;
    }
    let safe_locals = uncaptured_locals(body, local_names);
    for _ in 0..MAX_STMT_ROUNDS {
        let before = body.clone();
        stmt::simplify_stmts(body, None, &safe_locals);
        if matches!(body.last(), Some(Stmt::Return(None))) {
            body.pop();
        }
        if *body == before {
            break;
        }
    }
    prune_dead_local_writes(body, &safe_locals, false);
}

/// Excludes any local captured by a nested arrow or function declaration so neither return
/// folding (`x = rhs; return x;` -> `return rhs;`) nor dead-write pruning can drop a store
/// observable through an escaped closure.
fn uncaptured_locals(body: &[Stmt], local_names: &HashSet<String>) -> HashSet<String> {
    if local_names.is_empty() {
        return HashSet::new();
    }
    let mut captured = HashSet::new();
    collect_captured_stmts(body, &mut captured);
    if captured.is_empty() {
        return local_names.clone();
    }
    local_names.iter().filter(|n| !captured.contains(*n)).cloned().collect()
}

fn collect_captured_stmts(stmts: &[Stmt], out: &mut HashSet<String>) {
    for s in stmts {
        match s {
            Stmt::FunctionDecl { body, .. } => {
                for inner in body {
                    visit_idents(inner, &mut |id| {
                        out.insert(id.to_owned());
                    });
                }
            }
            Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Const(_, e) => collect_captured_expr(e, out),
            Stmt::Let(_, Some(e)) | Stmt::Return(Some(e)) => collect_captured_expr(e, out),
            Stmt::Lets(decls) => {
                for (_, init) in decls {
                    if let Some(e) = init {
                        collect_captured_expr(e, out);
                    }
                }
            }
            Stmt::If(test, then_, els) => {
                collect_captured_expr(test, out);
                collect_captured_stmts(then_, out);
                if let Some(e) = els {
                    collect_captured_stmts(e, out);
                }
            }
            Stmt::Switch(disc, cases) => {
                collect_captured_expr(disc, out);
                for c in cases {
                    for t in &c.tests {
                        collect_captured_expr(t, out);
                    }
                    collect_captured_stmts(&c.body, out);
                }
            }
            Stmt::While(test, body) => {
                collect_captured_expr(test, out);
                collect_captured_stmts(body, out);
            }
            Stmt::Labeled(_, inner) => collect_captured_stmts(std::slice::from_ref(inner), out),
            Stmt::LoopForever(_, body) | Stmt::Block(body) => collect_captured_stmts(body, out),
            _ => {}
        }
    }
}

fn collect_captured_expr(expr: &Expr, out: &mut HashSet<String>) {
    match expr {
        Expr::Arrow(_, ArrowBody::Expr(b)) => collect_expr_idents(b, out),
        Expr::Member(obj, _) | Expr::Unary(_, obj) => collect_captured_expr(obj, out),
        Expr::Index(a, b) | Expr::Binary(_, a, b) | Expr::Assign(a, b) => {
            collect_captured_expr(a, out);
            collect_captured_expr(b, out);
        }
        Expr::Call(c, args) | Expr::New(c, args) => {
            collect_captured_expr(c, out);
            for arg in args {
                collect_captured_expr(arg, out);
            }
        }
        Expr::Cond(t, c, a) => {
            collect_captured_expr(t, out);
            collect_captured_expr(c, out);
            collect_captured_expr(a, out);
        }
        Expr::Object(entries) => {
            for (_, v) in entries {
                collect_captured_expr(v, out);
            }
        }
        Expr::Array(items) | Expr::Seq(items) => {
            for item in items {
                collect_captured_expr(item, out);
            }
        }
        _ => {}
    }
}

/// Drops standalone pure, non-throwing assignments `x = rhs;` whose target `x` is a function-local
/// variable in `local_names` that is never read anywhere in `body`.
///
/// Catches dead temporaries left behind after [`simplify_body`] constant-folds away a branch or
/// assertion that previously read `x` (e.g. `let p; p = c === -2147483648;` after a folded
/// overflow check), letting the prelude drop `let p` as well.
pub(crate) fn prune_dead_local_writes(
    body: &mut Vec<Stmt>,
    local_names: &HashSet<String>,
    preserve_locs: bool,
) {
    if preserve_locs || local_names.is_empty() || body.is_empty() {
        return;
    }
    for _ in 0..MAX_DEAD_WRITE_ROUNDS {
        let mut read = HashSet::new();
        collect_reads_stmts(body, &mut read);
        let mut changed = false;
        drop_dead_writes_stmts(body, local_names, &read, &mut changed);
        if !changed {
            break;
        }
    }
}

fn collect_reads_stmts(stmts: &[Stmt], read: &mut HashSet<String>) {
    for s in stmts {
        collect_reads_stmt(s, read);
    }
}

fn collect_reads_stmt(s: &Stmt, read: &mut HashSet<String>) {
    match s {
        Stmt::Expr(Expr::Assign(lhs, rhs)) if matches!(&**lhs, Expr::Ident(_)) => {
            collect_expr_idents(rhs, read);
        }
        Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Const(_, e) => collect_expr_idents(e, read),
        Stmt::Let(_, Some(e)) => collect_expr_idents(e, read),
        Stmt::Lets(decls) => {
            for (_, init) in decls {
                if let Some(e) = init {
                    collect_expr_idents(e, read);
                }
            }
        }
        Stmt::Return(Some(e)) => collect_expr_idents(e, read),
        Stmt::If(test, then_, els) => {
            collect_expr_idents(test, read);
            collect_reads_stmts(then_, read);
            if let Some(e) = els {
                collect_reads_stmts(e, read);
            }
        }
        Stmt::Switch(disc, cases) => {
            collect_expr_idents(disc, read);
            for c in cases {
                for t in &c.tests {
                    collect_expr_idents(t, read);
                }
                collect_reads_stmts(&c.body, read);
            }
        }
        Stmt::While(test, body) => {
            collect_expr_idents(test, read);
            collect_reads_stmts(body, read);
        }
        Stmt::Labeled(_, inner) => collect_reads_stmt(inner, read),
        Stmt::LoopForever(_, body) | Stmt::Block(body) | Stmt::FunctionDecl { body, .. } => {
            collect_reads_stmts(body, read);
        }
        _ => {}
    }
}

fn drop_dead_writes_stmts(
    stmts: &mut Vec<Stmt>,
    locals: &HashSet<String>,
    read: &HashSet<String>,
    changed: &mut bool,
) {
    stmts.retain_mut(|s| {
        if let Stmt::Expr(Expr::Assign(lhs, rhs)) = s
            && let Expr::Ident(name) = &**lhs
            && locals.contains(name)
            && !read.contains(name)
            && is_nonthrowing_pure(rhs)
        {
            *changed = true;
            return false;
        }
        match s {
            Stmt::If(_, then_, els) => {
                drop_dead_writes_stmts(then_, locals, read, changed);
                if let Some(e) = els {
                    drop_dead_writes_stmts(e, locals, read, changed);
                }
            }
            Stmt::Switch(_, cases) => {
                for c in cases {
                    drop_dead_writes_stmts(&mut c.body, locals, read, changed);
                }
            }
            Stmt::While(_, body) | Stmt::LoopForever(_, body) | Stmt::Block(body) => {
                drop_dead_writes_stmts(body, locals, read, changed);
            }
            Stmt::Labeled(_, inner) => {
                let mut single = vec![std::mem::replace(&mut **inner, Stmt::Block(Vec::new()))];
                drop_dead_writes_stmts(&mut single, locals, read, changed);
                **inner = single.pop().unwrap_or_else(|| Stmt::Block(Vec::new()));
            }
            _ => {}
        }
        true
    });
}

/// Strictly pure and guaranteed not to throw (even for BigInt `/` or `%` by `0n`, or `>>>` on
/// BigInt).
fn is_nonthrowing_pure(expr: &Expr) -> bool {
    match expr {
        Expr::Num(_)
        | Expr::BigInt(_)
        | Expr::Str(_)
        | Expr::Bool(_)
        | Expr::Undefined
        | Expr::Null
        | Expr::Ident(_)
        | Expr::Arrow(..) => true,
        Expr::Unary(_, op) => is_nonthrowing_pure(op),
        Expr::Binary(BinOp::Div | BinOp::Rem, lhs, rhs) => {
            pred::is_known_number(lhs)
                && pred::is_known_number(rhs)
                && is_nonthrowing_pure(lhs)
                && is_nonthrowing_pure(rhs)
        }
        Expr::Binary(BinOp::UShr, lhs, rhs) => {
            pred::is_known_number(lhs)
                && pred::is_known_number(rhs)
                && is_nonthrowing_pure(lhs)
                && is_nonthrowing_pure(rhs)
        }
        Expr::Binary(_, lhs, rhs) => is_nonthrowing_pure(lhs) && is_nonthrowing_pure(rhs),
        Expr::Cond(t, c, a) => {
            is_nonthrowing_pure(t) && is_nonthrowing_pure(c) && is_nonthrowing_pure(a)
        }
        Expr::Array(items) | Expr::Seq(items) => items.iter().all(is_nonthrowing_pure),
        Expr::Object(entries) => entries.iter().all(|(_, v)| is_nonthrowing_pure(v)),
        Expr::Member(..) | Expr::Index(..) | Expr::Call(..) | Expr::New(..) | Expr::Assign(..) => {
            false
        }
    }
}

/// Folds consecutive leading bare assignments `x = rhs;` at the head of `body` into `let`
/// declarations in `decls` when `x` had no initializer and folding cannot trigger TDZ.
pub(crate) fn fold_leading_let_inits(
    decls: &mut Vec<(String, Option<Expr>)>,
    body: &mut Vec<Stmt>,
    preserve_locs: bool,
) {
    if preserve_locs || decls.is_empty() || body.is_empty() {
        return;
    }

    let mut used_in_existing_inits: HashSet<String> = HashSet::new();
    for (_, init) in decls.iter() {
        if let Some(e) = init {
            collect_expr_idents(e, &mut used_in_existing_inits);
        }
    }

    let mut fixed: Vec<(String, Option<Expr>)> = Vec::with_capacity(decls.len());
    let mut uninit: Vec<String> = Vec::new();
    for (name, init) in decls.drain(..) {
        if init.is_some() || used_in_existing_inits.contains(&name) {
            fixed.push((name, init));
        } else {
            uninit.push(name);
        }
    }

    let mut remaining_uninit: HashSet<String> = uninit.iter().cloned().collect();
    let mut consumed = 0usize;
    while consumed < body.len() {
        let Stmt::Expr(Expr::Assign(target, value)) = &body[consumed] else {
            break;
        };
        let Expr::Ident(lhs) = &**target else {
            break;
        };
        if !remaining_uninit.contains(lhs) {
            break;
        }
        let mut refs = HashSet::new();
        collect_expr_idents(value, &mut refs);
        if refs.iter().any(|r| remaining_uninit.contains(r)) {
            break;
        }
        remaining_uninit.remove(lhs);
        consumed += 1;
    }

    if consumed > 0 {
        for s in body.drain(..consumed) {
            if let Stmt::Expr(Expr::Assign(target, value)) = s
                && let Expr::Ident(lhs) = *target
            {
                fixed.push((lhs, Some(*value)));
            }
        }
    }
    for name in uninit {
        if remaining_uninit.contains(&name) {
            fixed.push((name, None));
        }
    }
    *decls = fixed;
}

fn collect_expr_idents(e: &Expr, out: &mut HashSet<String>) {
    visit_expr_idents(e, &mut |name| {
        out.insert(name.to_owned());
    });
}

fn simplify_stmt_exprs(s: &mut Stmt) {
    match s {
        Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Const(_, e) => simplify_expr(e),
        Stmt::Let(_, Some(e)) => simplify_expr(e),
        Stmt::Lets(decls) => {
            for (_, init) in decls {
                if let Some(e) = init {
                    simplify_expr(e);
                }
            }
        }
        Stmt::Return(Some(e)) => {
            simplify_expr(e);
            if matches!(e, Expr::Undefined) {
                *s = Stmt::Return(None);
            }
        }
        Stmt::If(test, then_, els) => {
            expr::simplify_cond(test);
            for inner in then_ {
                simplify_stmt_exprs(inner);
            }
            if let Some(e) = els {
                for inner in e {
                    simplify_stmt_exprs(inner);
                }
            }
        }
        Stmt::Switch(disc, cases) => {
            simplify_expr(disc);
            for c in cases {
                for t in &mut c.tests {
                    simplify_expr(t);
                }
                for inner in &mut c.body {
                    simplify_stmt_exprs(inner);
                }
            }
        }
        Stmt::While(test, body) => {
            expr::simplify_cond(test);
            for inner in body {
                simplify_stmt_exprs(inner);
            }
        }
        Stmt::Labeled(_, inner) => simplify_stmt_exprs(inner),
        Stmt::LoopForever(_, body) | Stmt::Block(body) | Stmt::FunctionDecl { body, .. } => {
            for inner in body {
                simplify_stmt_exprs(inner);
            }
        }
        _ => {}
    }
}
