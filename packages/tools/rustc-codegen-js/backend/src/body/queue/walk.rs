//! Walking the tree of an emitted statement: the identifiers it reads and the roots it assigns.

use super::*;

/// Calls `f` with every identifier `stmt` reads or writes.
///
/// Member names and object keys are `String`s rather than expressions in this AST, so `a.length`
/// contributes only `a` — see `jsast::visit_idents`, which this mirrors for the two things the
/// queue needs and that one does not offer: counting, and a version that takes an expression.
pub(super) fn each_ident_stmt(stmt: &Stmt, f: &mut dyn FnMut(&str)) {
    fn list(stmts: &[Stmt], f: &mut dyn FnMut(&str)) {
        for stmt in stmts {
            each_ident_stmt(stmt, f);
        }
    }
    match stmt {
        Stmt::Expr(expr) | Stmt::Throw(expr) => each_ident(expr, f),
        Stmt::Let(_, init) => {
            if let Some(init) = init {
                each_ident(init, f);
            }
        }
        Stmt::Lets(decls) => {
            for (_, init) in decls {
                if let Some(init) = init {
                    each_ident(init, f);
                }
            }
        }
        Stmt::Const(_, init) => each_ident(init, f),
        Stmt::Return(value) => {
            if let Some(value) = value {
                each_ident(value, f);
            }
        }
        Stmt::If(test, then_, else_) => {
            each_ident(test, f);
            list(then_, f);
            if let Some(else_) = else_ {
                list(else_, f);
            }
        }
        Stmt::Switch(disc, cases) => {
            each_ident(disc, f);
            for case in cases {
                for test in &case.tests {
                    each_ident(test, f);
                }
                list(&case.body, f);
            }
        }
        Stmt::Labeled(_, inner) => each_ident_stmt(inner, f),
        Stmt::LoopForever(_, body) | Stmt::Block(body) | Stmt::FunctionDecl { body, .. } => {
            list(body, f)
        }
        Stmt::While(test, body) => {
            each_ident(test, f);
            list(body, f);
        }
        // An import declares its bindings rather than mentioning them; see `jsast::visit_idents`.
        Stmt::Import { .. }
        | Stmt::Continue(_)
        | Stmt::Break(_)
        | Stmt::Comment(_)
        | Stmt::Loc(_) => {}
    }
}

/// Calls `f` with every identifier `expr` *reads*, function bodies included.
///
/// The target of an assignment to a bare name is a write and is skipped: `_5 = _5 + 1` reads
/// `_5` once. Writes are collected separately, by [`assigned_roots`].
pub(super) fn each_ident(expr: &Expr, f: &mut dyn FnMut(&str)) {
    match expr {
        Expr::Ident(name) => f(name),
        Expr::Assign(target, value) if matches!(&**target, Expr::Ident(_)) => each_ident(value, f),
        Expr::Member(object, _) => each_ident(object, f),
        // A slot dereference names its pointer twice and reads it *once*: substituting the
        // pointer's expression into both halves collapses them back to one place expression (see
        // [`Subst::expr`]), so counting two mentions here would decline a substitution that costs
        // nothing. The substitution is atomic — both halves or neither — which is what makes this
        // count honest rather than optimistic.
        Expr::Index(object, index) if slot_deref_name(object, index).is_some() => {
            f(slot_deref_name(object, index).unwrap_or_default())
        }
        Expr::Index(object, index) => {
            each_ident(object, f);
            each_ident(index, f);
        }
        Expr::Call(callee, args) | Expr::New(callee, args) => {
            each_ident(callee, f);
            for arg in args {
                each_ident(arg, f);
            }
        }
        Expr::Unary(_, operand) => each_ident(operand, f),
        Expr::Binary(_, lhs, rhs)
        | Expr::Assign(lhs, rhs) => {
            each_ident(lhs, f);
            each_ident(rhs, f);
        }
        Expr::Cond(test, consequent, alternate) => {
            each_ident(test, f);
            each_ident(consequent, f);
            each_ident(alternate, f);
        }
        Expr::Object(entries) => {
            for (_, value) in entries {
                each_ident(value, f);
            }
        }
        Expr::Array(items) | Expr::Seq(items) => {
            for item in items {
                each_ident(item, f);
            }
        }
        Expr::Arrow(_, body) => match body {
            ArrowBody::Expr(body) => each_ident(body, f),
            ArrowBody::Block(body) => {
                for stmt in body {
                    each_ident_stmt(stmt, f);
                }
            }
        },
        Expr::Num(_)
        | Expr::BigInt(_)
        | Expr::Str(_)
        | Expr::Bool(_)
        | Expr::Undefined
        | Expr::Null
        | Expr::Raw(_) => {}
    }
}

/// How many times `stmt` mentions `name`.
pub(super) fn count_in_stmt(stmt: &Stmt, name: &str) -> usize {
    let mut count = 0;
    each_ident_stmt(stmt, &mut |ident| {
        if ident == name {
            count += 1;
        }
    });
    count
}

/// How many times `expr` mentions `name`.
pub(super) fn count_in_expr(expr: &Expr, name: &str) -> usize {
    let mut count = 0;
    each_ident(expr, &mut |ident| {
        if ident == name {
            count += 1;
        }
    });
    count
}

/// The variable an assignment target names, for the targets that name one.
///
/// `_5 = ..` and `_5.x = ..` both write to `_5`; a queued entry that mentions it has to be
/// flushed before either.
pub(super) fn assigned_root(target: &Expr) -> Option<&str> {
    match target {
        Expr::Ident(name) => Some(name),
        Expr::Member(object, _) => assigned_root(object),
        Expr::Index(object, _) => assigned_root(object),
        _ => None,
    }
}

/// Every variable a statement assigns to, however deeply the assignment is buried.
pub(super) fn assigned_roots(stmt: &Stmt, out: &mut Vec<String>) {
    match stmt {
        Stmt::Expr(expr) | Stmt::Throw(expr) | Stmt::Const(_, expr) => {
            collect_assigned(expr, out)
        }
        Stmt::Let(_, Some(expr)) | Stmt::Return(Some(expr)) => collect_assigned(expr, out),
        Stmt::If(test, then_, else_) => {
            collect_assigned(test, out);
            for stmt in then_.iter().chain(else_.iter().flatten()) {
                assigned_roots(stmt, out);
            }
        }
        Stmt::While(test, body) => {
            collect_assigned(test, out);
            for stmt in body {
                assigned_roots(stmt, out);
            }
        }
        Stmt::Switch(disc, cases) => {
            collect_assigned(disc, out);
            for stmt in cases.iter().flat_map(|case| &case.body) {
                assigned_roots(stmt, out);
            }
        }
        Stmt::Labeled(_, inner) => assigned_roots(inner, out),
        Stmt::LoopForever(_, body) | Stmt::Block(body) => {
            for stmt in body {
                assigned_roots(stmt, out);
            }
        }
        _ => {}
    }
}

pub(super) fn collect_assigned(expr: &Expr, out: &mut Vec<String>) {
    if let Expr::Assign(target, _) = expr
        && let Some(root) = assigned_root(target)
    {
        out.push(root.to_string());
    }
    // The assignment may be nested: a hoisted temporary rides in a comma expression.
    match expr {
        Expr::Member(object, _) | Expr::Unary(_, object) => collect_assigned(object, out),
        Expr::Index(lhs, rhs)
        | Expr::Binary(_, lhs, rhs)
        | Expr::Assign(lhs, rhs) => {
            collect_assigned(lhs, out);
            collect_assigned(rhs, out);
        }
        Expr::Call(callee, args) | Expr::New(callee, args) => {
            collect_assigned(callee, out);
            for arg in args {
                collect_assigned(arg, out);
            }
        }
        Expr::Cond(test, consequent, alternate) => {
            collect_assigned(test, out);
            collect_assigned(consequent, out);
            collect_assigned(alternate, out);
        }
        Expr::Object(entries) => {
            for (_, value) in entries {
                collect_assigned(value, out);
            }
        }
        Expr::Array(items) | Expr::Seq(items) => {
            for item in items {
                collect_assigned(item, out);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Substitution
// ---------------------------------------------------------------------------
