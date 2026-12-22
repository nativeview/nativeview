//! The pass: walking a region, queueing assignments and flushing them where they must land.

use super::*;

/// Empties the queue into the output, in order.
fn flush_all(queue: &mut Vec<Entry>, out: &mut Vec<Stmt>) {
    for entry in queue.drain(..) {
        out.push(jsast::assign_stmt(jsast::id(entry.name), entry.value));
    }
}

/// Unnests sequences, so that one walk sees every region that runs in textual order.
fn flatten<C>(region: Flow<Vec<Stmt>, C>, out: &mut Vec<Flow<Vec<Stmt>, C>>) {
    match region {
        Flow::Seq(children) => {
            for child in children {
                flatten(child, out);
            }
        }
        other => out.push(other),
    }
}

/// Moves the statements collected so far into a block region.
fn close<C>(out: &mut Vec<Flow<Vec<Stmt>, C>>, stmts: &mut Vec<Stmt>) {
    if !stmts.is_empty() {
        out.push(Flow::Block(std::mem::take(stmts)));
    }
}

/// Takes the value of a trailing `name = value;`, removing the statement.
///
/// A source map marker prints nothing, so one sitting after the assignment does not make it any
/// less trailing: looking through it is what keeps `js-source-map=on` from silently turning
/// destination passing off and emitting different JavaScript.
fn take_assignment(stmts: &mut Vec<Stmt>, name: &str) -> Option<Expr> {
    let last = stmts.iter().rposition(|stmt| !matches!(stmt, Stmt::Loc(_)))?;
    let matches = match &stmts[last] {
        Stmt::Expr(Expr::Assign(target, _)) => {
            matches!(&**target, Expr::Ident(ident) if ident == name)
        }
        _ => false,
    };
    if !matches {
        return None;
    }
    match stmts.remove(last) {
        Stmt::Expr(Expr::Assign(_, value)) => Some(*value),
        _ => None,
    }
}

impl Queuer {
    /// Rewrites one region and everything under it.
    ///
    /// A `Seq` is the only place a queued entry can outlive the statement that produced it: its
    /// children run one after another with nothing between them, so the region tree's order *is*
    /// textual order and an assignment at the end of one block can reach a read in the next. Every
    /// other region is a boundary, and the queue is emptied at it.
    pub(super) fn region<C: ScrutExpr>(&self, region: Flow<Vec<Stmt>, C>, top: bool) -> Flow<Vec<Stmt>, C> {
        let mut children = Vec::new();
        flatten(region, &mut children);

        let mut queue: Vec<Entry> = Vec::new();
        let mut stmts: Vec<Stmt> = Vec::new();
        let mut out: Vec<Flow<Vec<Stmt>, C>> = Vec::new();

        for child in children {
            match child {
                Flow::Seq(_) => unreachable!("sequences are flattened"),
                Flow::Block(block) => {
                    for stmt in block {
                        self.statement(stmt, top, &mut queue, &mut stmts);
                    }
                }
                Flow::LetTmp { tmp, mut value } => {
                    let name = crate::body::emit::tmp_name(tmp);
                    self.assignment(value.expr_mut(), &name, &mut queue, &mut stmts);
                    close(&mut out, &mut stmts);
                    out.push(Flow::LetTmp { tmp, value });
                }
                Flow::SetSel(tmp, value) => {
                    let name = crate::body::emit::tmp_name(tmp);
                    self.flush(&mut queue, &mut stmts, Purity::Const, &[], &[name]);
                    close(&mut out, &mut stmts);
                    out.push(Flow::SetSel(tmp, value));
                }
                Flow::If { scrut, test, then_, else_ } => {
                    let scrut = self.scrutinee(scrut, &mut queue);
                    flush_all(&mut queue, &mut stmts);
                    close(&mut out, &mut stmts);
                    out.push(Flow::If {
                        scrut,
                        test,
                        then_: Box::new(self.region(*then_, false)),
                        else_: Box::new(self.region(*else_, false)),
                    });
                }
                Flow::Switch { scrut, arms, default, label } => {
                    let scrut = self.scrutinee(scrut, &mut queue);
                    flush_all(&mut queue, &mut stmts);
                    close(&mut out, &mut stmts);
                    out.push(Flow::Switch {
                        scrut,
                        arms: arms
                            .into_iter()
                            .map(|(values, body)| (values, self.region(body, false)))
                            .collect(),
                        default: Box::new(self.region(*default, false)),
                        label,
                    });
                }
                // Destination passing: the assignment to the return place, if it is still the last
                // thing emitted, becomes the value of the `return` instead.
                Flow::Return => {
                    flush_all(&mut queue, &mut stmts);
                    if self.rewrite_return {
                        let value = if self.unit_return {
                            None
                        } else if self.ret_boxed {
                            Some(self.ret_read.clone())
                        } else {
                            Some(take_assignment(&mut stmts, &self.ret).unwrap_or_else(|| {
                                jsast::id(self.ret.clone())
                            }))
                        };
                        stmts.push(Stmt::Return(value));
                    } else {
                        close(&mut out, &mut stmts);
                        out.push(Flow::Return);
                    }
                }
                Flow::Labeled { label, body } => {
                    flush_all(&mut queue, &mut stmts);
                    close(&mut out, &mut stmts);
                    out.push(Flow::Labeled { label, body: Box::new(self.region(*body, false)) });
                }
                Flow::Loop { label, body } => {
                    flush_all(&mut queue, &mut stmts);
                    close(&mut out, &mut stmts);
                    out.push(Flow::Loop { label, body: Box::new(self.region(*body, false)) });
                }
                Flow::Dispatch { sel, label, cases, trailing_break } => {
                    flush_all(&mut queue, &mut stmts);
                    close(&mut out, &mut stmts);
                    out.push(Flow::Dispatch {
                        sel,
                        label,
                        cases: cases
                            .into_iter()
                            .map(|(value, body)| (value, self.region(body, false)))
                            .collect(),
                        trailing_break,
                    });
                }
                jump @ (Flow::Break(_)
                | Flow::Continue(_)
                | Flow::Unreachable
                | Flow::Throw) => {
                    flush_all(&mut queue, &mut stmts);
                    close(&mut out, &mut stmts);
                    out.push(jump);
                }
            }
        }

        flush_all(&mut queue, &mut stmts);
        close(&mut out, &mut stmts);
        if out.len() == 1 { out.pop().unwrap_or(Flow::Seq(Vec::new())) } else { Flow::Seq(out) }
    }

    /// One statement of a block payload.
    pub(super) fn statement(&self, stmt: Stmt, top: bool, queue: &mut Vec<Entry>, out: &mut Vec<Stmt>) {
        // A location comment and a source map marker name nothing and do nothing; letting either
        // flush the queue would make `js-line-comments` and `js-source-map` change the code around
        // the locations they record.
        if matches!(stmt, Stmt::Comment(_) | Stmt::Loc(_)) {
            out.push(stmt);
            return;
        }

        // An assignment to a bare name is the shape everything here is about; it is also the only
        // one whose target must not be read as a use.
        let mut stmt = match stmt {
            Stmt::Expr(Expr::Assign(target, value)) => match *target {
                Expr::Ident(name) => {
                    let mut value = *value;
                    let purity = self.assignment(&mut value, &name, queue, out);
                    self.place(name, value, purity, top, queue, out);
                    return;
                }
                target => Stmt::Expr(Expr::Assign(Box::new(target), value)),
            },
            stmt => stmt,
        };
        let once = self.substitutable(queue, |entry| count_in_stmt(&stmt, entry));
        let purity = match &mut stmt {
            Stmt::Expr(expr) | Stmt::Throw(expr) | Stmt::Return(Some(expr)) => {
                self.substitute(expr, queue, &once)
            }
            // The branches of an `Assert`'s guard run conditionally, so only its test is open to
            // substitution and the statement as a whole counts as an effect.
            Stmt::If(test, ..) => {
                self.substitute(test, queue, &once);
                Purity::Effect
            }
            _ => Purity::Effect,
        };

        let mut writes = Vec::new();
        assigned_roots(&stmt, &mut writes);
        let still = self.mentioned(queue, |entry| count_in_stmt(&stmt, entry) > 0);
        self.flush(queue, out, purity, &still, &writes);
        out.push(stmt);
    }

    /// Substitutes into the right hand side of an assignment and flushes what it displaces.
    ///
    /// Returns how impure the right hand side turned out to be, which is also the entry's own
    /// purity if it ends up queued.
    pub(super) fn assignment(
        &self,
        value: &mut Expr,
        target: &str,
        queue: &mut Vec<Entry>,
        out: &mut Vec<Stmt>,
    ) -> Purity {
        let once = self.substitutable(queue, |entry| count_in_expr(value, entry));
        let purity = self.substitute(value, queue, &once);
        let still = self.mentioned(queue, |entry| count_in_expr(value, entry) > 0);
        let writes = [target.to_string()];
        self.flush(queue, out, purity, &still, &writes);
        purity
    }

    /// Queues, drops or emits a finished assignment.
    pub(super) fn place(
        &self,
        name: String,
        value: Expr,
        purity: Purity,
        top: bool,
        queue: &mut Vec<Entry>,
        out: &mut Vec<Stmt>,
    ) {
        if self.inlinable.contains(&name) && self.reads(&name) == 1 {
            queue.push(Entry { name, value, purity });
            return;
        }
        // Nothing reads the target, so only what the right hand side *does* is left.
        if self.dead.contains(&name) && self.reads(&name) == 0 {
            if purity == Purity::Effect {
                out.push(jsast::expr_stmt(value));
            }
            return;
        }
        // `js-scoped-lets`: a name assigned once, at the outermost level of the body, can be
        // declared where it is assigned instead of in the prelude. Only the outermost level:
        // everything below is a branch, a loop body or a `switch` case, and the cases of one
        // `switch` share a block scope, so a declaration in one would collide with the same
        // declaration in another. Reading it before the declaration would be reading it before
        // its only assignment, which MIR does not produce.
        if self.scoped && top && self.constant.contains(&name) {
            out.push(jsast::const_(name, value));
            return;
        }
        out.push(jsast::assign_stmt(jsast::id(name), value));
    }

    /// The value an `If` or `Switch` branches on, with the queue folded into it.
    /// The caller flushes what is left immediately afterwards, so nothing has to be flushed here:
    /// every entry that stays behind is emitted before the branch either way.
    pub(super) fn scrutinee<C: ScrutExpr>(
        &self,
        scrut: Scrut<C>,
        queue: &mut Vec<Entry>,
    ) -> Scrut<C> {
        match scrut {
            Scrut::Payload(mut scrutinee) => {
                let once =
                    self.substitutable(queue, |entry| count_in_expr(scrutinee.expr(), entry));
                self.substitute(scrutinee.expr_mut(), queue, &once);
                Scrut::Payload(scrutinee)
            }
            Scrut::Tmp(tmp) => Scrut::Tmp(tmp),
        }
    }

    pub(super) fn substitute(&self, expr: &mut Expr, queue: &mut Vec<Entry>, once: &HashSet<String>) -> Purity {
        let mut subst = Subst { queuer: self, queue, once, seen: Purity::Const };
        subst.expr(expr);
        subst.seen
    }

    /// The queued names that occur exactly once, and so may move to where they are read.
    pub(super) fn substitutable(
        &self,
        queue: &[Entry],
        count: impl Fn(&str) -> usize,
    ) -> HashSet<String> {
        queue
            .iter()
            .filter(|entry| count(&entry.name) == 1)
            .map(|entry| entry.name.clone())
            .collect()
    }

    /// The queued names a predicate still finds.
    pub(super) fn mentioned(&self, queue: &[Entry], keep: impl Fn(&str) -> bool) -> Vec<String> {
        queue.iter().filter(|entry| keep(&entry.name)).map(|entry| entry.name.clone()).collect()
    }

    /// Emits every queued entry that cannot stay behind, in the order the entries were queued.
    ///
    /// An entry stays only when it commutes with what is about to be emitted, is not named by it,
    /// and does not read a variable it assigns.
    pub(super) fn flush(
        &self,
        queue: &mut Vec<Entry>,
        out: &mut Vec<Stmt>,
        purity: Purity,
        still: &[String],
        writes: &[String],
    ) {
        let mut kept = Vec::with_capacity(queue.len());
        for entry in queue.drain(..) {
            let stays = commutes(purity, entry.purity)
                && !still.contains(&entry.name)
                && !writes.iter().any(|name| count_in_expr(&entry.value, name) > 0);
            if stays {
                kept.push(entry);
            } else {
                out.push(jsast::assign_stmt(jsast::id(entry.name), entry.value));
            }
        }
        *queue = kept;
    }
}
