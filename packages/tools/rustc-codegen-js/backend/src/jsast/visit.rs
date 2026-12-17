//! Walking a statement for every identifier it references.

use super::*;

/// Calls `f` with every identifier a statement mentions, in source order.
///
/// Only [`Expr::Ident`] counts. Member names and object keys are `String`s in this AST rather than
/// expressions, so `a.length` and `{ get: ... }` are structurally excluded — an item can never be
/// mistaken for a property of the same name. That is what lets the backend collect a function's
/// outgoing references mechanically instead of recording them by hand at every call site.
///
/// Declared names — a `let`, a parameter, a function's own name — are *not* reported: nothing
/// depends on them, and reporting them would make every function look like it referenced itself.
/// [`Expr::Raw`] is opaque text and contributes nothing; do not put a reference
/// to another item inside one.
pub fn visit_idents(stmt: &Stmt, f: &mut impl FnMut(&str)) {
    Visitor { f }.stmt(stmt);
}

pub(super) struct Visitor<'a, F> {
    f: &'a mut F,
}

impl<F: FnMut(&str)> Visitor<'_, F> {
    pub(super) fn stmts(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.stmt(stmt);
        }
    }

    pub(super) fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Expr(expr) | Stmt::Throw(expr) => self.expr(expr),
            Stmt::Let(_, init) => {
                if let Some(init) = init {
                    self.expr(init);
                }
            }
            Stmt::Lets(decls) => {
                for (_, init) in decls {
                    if let Some(init) = init {
                        self.expr(init);
                    }
                }
            }
            Stmt::Const(_, init) => self.expr(init),
            Stmt::Return(value) => {
                if let Some(value) = value {
                    self.expr(value);
                }
            }
            Stmt::If(test, then, els) => {
                self.expr(test);
                self.stmts(then);
                if let Some(els) = els {
                    self.stmts(els);
                }
            }
            Stmt::Switch(disc, cases) => {
                self.expr(disc);
                for case in cases {
                    for test in &case.tests {
                        self.expr(test);
                    }
                    self.stmts(&case.body);
                }
            }
            Stmt::Labeled(_, inner) => self.stmt(inner),
            Stmt::LoopForever(_, body) | Stmt::Block(body) => self.stmts(body),
            Stmt::While(test, body) => {
                self.expr(test);
                self.stmts(body);
            }
            Stmt::FunctionDecl { body, .. } => self.stmts(body),
            // An import *declares* its specifiers, exactly like a `let` or a parameter, so it
            // reports nothing: an import that reported its own bindings would be a reference to
            // itself, and the link step would root every import ever emitted.
            Stmt::Import { .. }
            | Stmt::Continue(_)
            | Stmt::Break(_)
            | Stmt::Comment(_)
            | Stmt::Loc(_) => {}
        }
    }

    pub(super) fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Ident(name) => (self.f)(name),
            Expr::Member(obj, _) => self.expr(obj),
            Expr::Index(obj, index) => {
                self.expr(obj);
                self.expr(index);
            }
            Expr::Call(callee, args) | Expr::New(callee, args) => {
                self.expr(callee);
                for arg in args {
                    self.expr(arg);
                }
            }
            Expr::Unary(_, operand) => self.expr(operand),
            Expr::Binary(_, lhs, rhs)
            | Expr::Assign(lhs, rhs) => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Expr::Cond(test, consequent, alternate) => {
                self.expr(test);
                self.expr(consequent);
                self.expr(alternate);
            }
            Expr::Object(entries) => {
                for (_, value) in entries {
                    self.expr(value);
                }
            }
            Expr::Array(items) | Expr::Seq(items) => {
                for item in items {
                    self.expr(item);
                }
            }
            Expr::Arrow(_, body) => match body {
                ArrowBody::Expr(body) => self.expr(body),
                ArrowBody::Block(body) => self.stmts(body),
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
}
