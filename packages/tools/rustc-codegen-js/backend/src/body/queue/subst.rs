//! Substitution: replacing a read of a queued temporary with the expression it holds.

use super::*;

/// One pass over an expression, replacing reads of queued names with the expressions behind them.
///
/// The walk follows JavaScript's evaluation order, accumulating in `seen` how impure everything
/// evaluated so far is. A substitution is only made when the entry commutes with that — putting
/// an entry into the second operand of `a.x + _5` runs `a.x` *before* whatever `_5` held, and
/// that reordering has to be one the ladder allows.
///
/// Positions that are evaluated conditionally — the arms of a `?:`, the right operand of `&&`,
/// the body of an arrow — are walked for their purity but never substituted into: an expression
/// moved there might not run at all, or might run more than once.
pub(super) struct Subst<'a> {
    pub(super) queuer: &'a Queuer,
    pub(super) queue: &'a mut Vec<Entry>,
    /// The names that occur exactly once in the statement, and so may be substituted.
    pub(super) once: &'a HashSet<String>,
    /// How impure everything already evaluated in this expression is.
    pub(super) seen: Purity,
}

impl Subst<'_> {
    pub(super) fn expr(&mut self, expr: &mut Expr) {
        match expr {
            Expr::Ident(name) => {
                if let Some(value) = self.take(name) {
                    *expr = value;
                } else {
                    self.saw(self.queuer.ident_purity(name));
                }
            }
            Expr::Member(object, name) => {
                if pure_global(object) {
                    if is_mutable_rt_member(object, name) {
                        self.saw(Purity::Read);
                    }
                    return;
                }
                self.expr(object);
                self.saw(Purity::Read);
                // A substitution may have put a slot literal where the pointer's name was, and
                // reading a property straight out of a literal is the value it was given.
                if matches!(&**object, Expr::Object(_)) {
                    let name = name.clone();
                    let object = std::mem::replace(&mut **object, Expr::Undefined);
                    *expr = jsast::member(object, name);
                }
            }
            // `p.buf[p.off]`: one read, and one substitution site. Both halves are replaced
            // together or neither is, because the counting rule in [`each_ident`] treats them as
            // a single mention and a half substituted pair would leave a dangling name behind.
            Expr::Index(object, index) if slot_deref_name(object, index).is_some() => {
                let name = slot_deref_name(object, index).unwrap_or_default().to_string();
                self.saw(Purity::Read);
                if !self.foldable(&name) {
                    self.saw(self.queuer.ident_purity(&name));
                    return;
                }
                let Some(pointer) = self.take(&name) else {
                    self.saw(self.queuer.ident_purity(&name));
                    return;
                };
                *expr = jsast::index(
                    jsast::member(pointer.clone(), crate::ptr::BUF),
                    jsast::member(pointer, crate::ptr::OFF),
                );
            }
            Expr::Index(object, index) => {
                self.expr(object);
                self.expr(index);
                self.saw(Purity::Read);
                if matches!(&**object, Expr::Array(_) | Expr::Seq(_))
                    || matches!(&**index, Expr::Str(_))
                {
                    let obj = std::mem::replace(&mut **object, Expr::Undefined);
                    let idx = std::mem::replace(&mut **index, Expr::Undefined);
                    *expr = jsast::index(obj, idx);
                }
            }
            Expr::Call(callee, args) => {
                let purity = self.queuer.callee_purity(callee);
                // The callee is a name or a member of one; only its object can hold a read.
                match &mut **callee {
                    Expr::Member(object, _) if !pure_global(object) => self.expr(object),
                    Expr::Ident(_) | Expr::Member(..) => {}
                    other => self.opaque(other),
                }
                for arg in args.iter_mut() {
                    self.expr(arg);
                }
                // A substitution may have put a fresh value where the name of the copied one was.
                if let ([value], Some(helper)) = (args.as_mut_slice(), jsast::rt_member(callee))
                    && jsast::is_already_copied(helper, value) {
                        *expr = std::mem::replace(value, Expr::Undefined);
                        return;
                    }
                // The call happens after its arguments, so an argument may still be substituted
                // even when the call itself is an effect.
                self.saw(purity);
            }
            Expr::New(callee, args) => {
                let purity = match &**callee {
                    Expr::Ident(name) if name == "Array" => Purity::Read,
                    _ => Purity::Effect,
                };
                for arg in args {
                    self.expr(arg);
                }
                self.saw(purity);
            }
            Expr::Unary(_, operand) => self.expr(operand),
            // `&&`, `||`, and `??` only evaluate their right operand conditionally: only pure,
            // non-throwing `Purity::Const` temporaries may move into the conditional arm.
            Expr::Binary(BinOp::And | BinOp::Or | BinOp::Nullish, lhs, rhs) => {
                self.expr(lhs);
                self.expr_conditional(rhs);
            }
            Expr::Binary(_, lhs, rhs) => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Expr::Assign(target, value) => {
                self.assign_target(target);
                self.expr(value);
                self.saw(Purity::Effect);
            }
            Expr::Cond(test, consequent, alternate) => {
                self.expr(test);
                self.expr_conditional(consequent);
                self.expr_conditional(alternate);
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
            Expr::Arrow(..) => self.opaque(expr),
            Expr::Num(_)
            | Expr::BigInt(_)
            | Expr::Str(_)
            | Expr::Bool(_)
            | Expr::Undefined
            | Expr::Null => {}
        }
    }

    /// The left hand side of an assignment.
    ///
    /// Nothing is substituted into an assignment target — it has to stay a place — with one
    /// exception: the pointer of a `p.buf[p.off] = v` may move in, because a slot literal whose
    /// properties fold away leaves `x[0]`, which is as assignable as what it replaced.
    pub(super) fn assign_target(&mut self, target: &mut Expr) {
        if let Expr::Index(object, index) = target
            && slot_deref_name(object, index).is_some() {
                self.expr(target);
                return;
            }
        self.opaque(target);
    }

    /// Whether the queued expression for `name` may be substituted into *both* halves of a slot
    /// dereference.
    pub(super) fn foldable(&self, name: &str) -> bool {
        self.queue
            .iter()
            .find(|entry| entry.name == name)
            .is_some_and(|entry| duplicable_pointer(&entry.value))
    }

    /// The queued expression for `name`, if it may be substituted here.
    pub(super) fn take(&mut self, name: &str) -> Option<Expr> {
        if !self.once.contains(name) {
            return None;
        }
        let index = self.queue.iter().position(|entry| entry.name == name)?;
        if !commutes(self.seen, self.queue[index].purity) {
            return None;
        }
        let entry = self.queue.remove(index);
        self.seen = self.seen.max(entry.purity);
        Some(entry.value)
    }

    /// Accounts for a conditionally evaluated subexpression while still forwarding strictly
    /// pure, non-throwing `Purity::Const` single-use temporaries into it.
    pub(super) fn expr_conditional(&mut self, expr: &mut Expr) {
        self.subst_const_only(expr);
        self.opaque(expr);
    }

    fn subst_const_only(&mut self, expr: &mut Expr) {
        match expr {
            Expr::Ident(name) => {
                if self.once.contains(name)
                    && let Some(index) = self.queue.iter().position(|e| {
                        e.name == *name
                            && e.purity == Purity::Const
                            && cannot_throw(&e.value)
                    })
                {
                    let entry = self.queue.remove(index);
                    *expr = entry.value;
                }
            }
            Expr::Member(obj, name) if !pure_global(obj) => {
                self.subst_const_only(obj);
                if matches!(&**obj, Expr::Object(_)) {
                    let name = name.clone();
                    let object = std::mem::replace(&mut **obj, Expr::Undefined);
                    *expr = jsast::member(object, name);
                }
            }
            // Mirror `Subst::expr`: `p.buf[p.off]` is counted as one read of `p`, so both halves
            // must fold together (when `p` is foldable, `Purity::Const`, and non-throwing) or
            // neither half may substitute.
            Expr::Index(obj, idx) if slot_deref_name(obj, idx).is_some() => {
                let name = slot_deref_name(obj, idx).unwrap_or_default().to_string();
                if self.once.contains(&name)
                    && self.foldable(&name)
                    && let Some(index) = self.queue.iter().position(|e| {
                        e.name == name
                            && e.purity == Purity::Const
                            && cannot_throw(&e.value)
                    })
                {
                    let pointer = self.queue.remove(index).value;
                    *expr = jsast::index(
                        jsast::member(pointer.clone(), crate::ptr::BUF),
                        jsast::member(pointer, crate::ptr::OFF),
                    );
                }
            }
            Expr::Index(obj, idx) => {
                self.subst_const_only(obj);
                self.subst_const_only(idx);
                if matches!(&**obj, Expr::Array(_) | Expr::Seq(_))
                    || matches!(&**idx, Expr::Str(_))
                {
                    let object = std::mem::replace(&mut **obj, Expr::Undefined);
                    let index = std::mem::replace(&mut **idx, Expr::Undefined);
                    *expr = jsast::index(object, index);
                }
            }
            Expr::Call(callee, args) | Expr::New(callee, args) => {
                if let Expr::Member(obj, _) = &mut **callee
                    && !pure_global(obj)
                {
                    self.subst_const_only(obj);
                }
                for arg in args {
                    self.subst_const_only(arg);
                }
            }
            Expr::Unary(_, op) => self.subst_const_only(op),
            Expr::Binary(_, lhs, rhs) => {
                self.subst_const_only(lhs);
                self.subst_const_only(rhs);
            }
            Expr::Cond(c, t, e) => {
                self.subst_const_only(c);
                self.subst_const_only(t);
                self.subst_const_only(e);
            }
            Expr::Object(entries) => {
                for (_, v) in entries {
                    self.subst_const_only(v);
                }
            }
            Expr::Array(items) | Expr::Seq(items) => {
                for item in items {
                    self.subst_const_only(item);
                }
            }
            _ => {}
        }
    }

    /// Accounts for a subexpression without substituting into it.
    pub(super) fn opaque(&mut self, expr: &Expr) {
        self.saw(self.queuer.purity(expr));
    }

    pub(super) fn saw(&mut self, purity: Purity) {
        self.seen = self.seen.max(purity);
    }
}

/// Whether evaluating `expr` is guaranteed never to throw an exception (safe to skip or delay
/// into a short-circuiting conditional branch).
fn cannot_throw(expr: &Expr) -> bool {
    match expr {
        Expr::Num(_)
        | Expr::BigInt(_)
        | Expr::Str(_)
        | Expr::Bool(_)
        | Expr::Undefined
        | Expr::Null
        | Expr::Ident(_)
        | Expr::Arrow(..) => true,
        Expr::Unary(_, op) => cannot_throw(op),
        Expr::Binary(op, a, b) => {
            !matches!(op, BinOp::Div | BinOp::Rem) && cannot_throw(a) && cannot_throw(b)
        }
        Expr::Cond(c, t, e) => cannot_throw(c) && cannot_throw(t) && cannot_throw(e),
        Expr::Object(entries) => entries.iter().all(|(_, v)| cannot_throw(v)),
        Expr::Array(items) | Expr::Seq(items) => items.iter().all(cannot_throw),
        Expr::Member(obj, _) => pure_global(obj),
        Expr::Call(callee, args) => {
            matches!(&**callee, Expr::Member(obj, _) if matches!(&**obj, Expr::Ident(n) if n == "Math"))
                && args.iter().all(cannot_throw)
        }
        Expr::Index(..) | Expr::New(..) | Expr::Assign(..) => false,
    }
}

// ---------------------------------------------------------------------------
// The pass
// ---------------------------------------------------------------------------
