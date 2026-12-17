//! Printing statements: blocks, declarations, `if` chains and the statement position hazards.

use super::*;

/// Whether a statement can stand as an unbraced `if`/`while` body in compact output.
///
/// Nothing here can contain an `if`, so nothing here can catch an `else` that was meant for an
/// enclosing one, and nothing here is a declaration, which the grammar does not allow in that
/// position at all.
fn is_terminal_stmt(stmt: &Stmt) -> bool {
    matches!(
        stmt,
        Stmt::Expr(_) | Stmt::Return(_) | Stmt::Break(_) | Stmt::Continue(_) | Stmt::Throw(_)
    )
}

/// The parts of an `else` branch that is a single `if`, markers aside.
///
/// A [`Stmt::Loc`] prints nothing, so a branch of markers and one `if` is still an `else if`
/// chain. Reading it as one is what keeps `-Cllvm-args=js-source-map=on` from changing the
/// JavaScript it is supposed to only describe.
#[allow(clippy::type_complexity)]
fn single_if(stmts: &[Stmt]) -> Option<(&[Stmt], &Expr, &[Stmt], Option<&[Stmt]>)> {
    let (last, markers) = stmts.split_last()?;
    if !markers.iter().all(|stmt| matches!(stmt, Stmt::Loc(_))) {
        return None;
    }
    match last {
        Stmt::If(test, then, els) => Some((markers, test, then, els.as_deref())),
        _ => None,
    }
}

/// Whether the leftmost token of a printed expression makes it unusable as a statement on its
/// own, which happens for object literals and for function or class expressions.
fn needs_stmt_parens(printed: &str) -> bool {
    printed.starts_with('{')
        || starts_with_word(printed, "function")
        || starts_with_word(printed, "class")
}

/// Whether `text` starts with `word` followed by something that cannot continue it.
fn starts_with_word(text: &str, word: &str) -> bool {
    match text.strip_prefix(word) {
        Some(rest) => !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$'),
        None => false,
    }
}

impl Printer {
    /// Writes ` { .. }` for a statement body, leaving the cursor after the closing brace.
    pub(super) fn body(&mut self, stmts: &[Stmt]) {
        if stmts.is_empty() {
            self.out.push_str(if self.compact() { "{}" } else { " {}" });
            return;
        }
        self.out.push_str(if self.compact() { "{" } else { " {\n" });
        self.indent += 1;
        for stmt in stmts {
            self.stmt(stmt);
        }
        self.indent -= 1;
        self.drop_final_semi();
        self.write_indent();
        self.out.push('}');
    }

    /// Writes the body of an `if`, a `while` or a `for (;;)`, dropping the braces when compact
    /// output can.
    ///
    /// Only a body that is exactly one statement of a *terminal* kind loses its braces: an
    /// expression, a `return`, a `break`, a `continue` or a `throw`. None of those can contain an
    /// `if`, which is what makes the rule immune to the dangling-else problem — `if (a) if (b) x;
    /// else y;` binds the `else` to the inner `if`, so the braces of an outer `then` branch are
    /// load bearing whenever that branch could hold one. Declarations are excluded too: a `let` is
    /// not a statement the grammar allows there at all.
    pub(super) fn branch_body(&mut self, stmts: &[Stmt]) {
        if self.compact()
            && let [only] = stmts
                && is_terminal_stmt(only) {
                    self.stmt(only);
                    return;
                }
        self.body(stmts);
    }

    /// Writes a statement on its own line, including the indentation and the newline.
    ///
    /// A [`Stmt::Loc`] marker writes nothing at all, indentation included: it only arms the
    /// mapping the next statement opens.
    pub(super) fn stmt(&mut self, stmt: &Stmt) {
        if let Stmt::Loc(loc) = stmt {
            if let Some(state) = &mut self.maps {
                state.pending = Some(loc.clone());
            }
            return;
        }
        // A comment has no compact spelling: it would need the newline that compact output does
        // not have, and it says nothing to a reader who is not reading this anyway.
        if self.compact() && matches!(stmt, Stmt::Comment(_)) {
            return;
        }
        self.write_indent();
        self.map_stmt();
        self.stmt_bare(stmt);
    }

    /// Writes a statement assuming the indentation is already there. Always ends with a
    /// newline.
    pub(super) fn stmt_bare(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Expr(expr) => {
                let start = self.out.len();
                self.expr(expr, 0);
                if needs_stmt_parens(&self.out[start..]) {
                    self.out.insert(start, '(');
                    self.out.push(')');
                }
                self.end_stmt();
            }
            Stmt::Let(name, init) => {
                self.declaration("let", std::slice::from_ref(&(name.clone(), init.clone())));
            }
            Stmt::Lets(decls) => self.declaration("let", decls),
            Stmt::Const(name, init) => {
                self.declaration("const", &[(name.clone(), Some(init.clone()))]);
            }
            Stmt::Return(value) => {
                self.out.push_str("return");
                if let Some(value) = value {
                    if !self.compact() {
                        self.out.push(' ');
                    }
                    let start = self.out.len();
                    self.expr(value, 0);
                    self.glue(start);
                }
                self.end_stmt();
            }
            Stmt::If(test, then, els) => {
                self.if_chain(test, then, els.as_deref());
                self.newline();
            }
            Stmt::Switch(disc, cases) => {
                self.spaced("switch");
                self.out.push('(');
                self.expr(disc, 0);
                self.out.push(')');
                self.out.push_str(if self.compact() { "{" } else { " {\n" });
                self.indent += 1;
                for case in cases {
                    if case.tests.is_empty() {
                        self.write_indent();
                        self.out.push_str("default:");
                        self.newline();
                    } else {
                        for test in &case.tests {
                            self.write_indent();
                            self.spaced("case");
                            let start = self.out.len();
                            self.expr(test, PREC_ASSIGN);
                            self.glue(start);
                            self.out.push(':');
                            self.newline();
                        }
                    }
                    self.indent += 1;
                    for stmt in &case.body {
                        self.stmt(stmt);
                    }
                    self.indent -= 1;
                }
                self.indent -= 1;
                self.drop_final_semi();
                self.write_indent();
                self.out.push('}');
                self.newline();
            }
            Stmt::Labeled(label, inner) => {
                self.out.push_str(label);
                self.spaced(":");
                self.stmt_bare(inner);
            }
            Stmt::LoopForever(label, body) => {
                if let Some(label) = label {
                    self.out.push_str(label);
                    self.spaced(":");
                }
                self.out.push_str(if self.compact() { "for(;;)" } else { "for (;;)" });
                self.branch_body(body);
                self.newline();
            }
            Stmt::While(test, body) => {
                self.spaced("while");
                self.out.push('(');
                self.expr(test, 0);
                self.out.push(')');
                self.branch_body(body);
                self.newline();
            }
            Stmt::Continue(label) => {
                self.out.push_str("continue");
                if let Some(label) = label {
                    self.out.push(' ');
                    self.out.push_str(label);
                }
                self.end_stmt();
            }
            Stmt::Break(label) => {
                self.out.push_str("break");
                if let Some(label) = label {
                    self.out.push(' ');
                    self.out.push_str(label);
                }
                self.end_stmt();
            }
            Stmt::Throw(value) => {
                self.out.push_str("throw");
                if !self.compact() {
                    self.out.push(' ');
                }
                let start = self.out.len();
                self.expr(value, 0);
                self.glue(start);
                self.end_stmt();
            }
            Stmt::FunctionDecl { name, params, body } => {
                // The space is not optional: a declaration always names the function.
                self.out.push_str("function ");
                let start = self.out.len();
                self.out.push_str(name);
                let paren = self.out.len();
                self.params(params);
                // Chrome takes a bound name from the mapping at the identifier and a *function's*
                // stack name from the one at its opening parenthesis, so the named range covers
                // both and stops before the parameters, which have names of their own.
                self.name_mapping(name, start, paren + 1);
                self.body(body);
                self.newline();
            }
            Stmt::Import { specifiers, source } => {
                // The keyword is followed by `*` or `{`, neither of which can fuse with it, so the
                // space after it is the compact printer's to drop. The one before `from` is not:
                // `as ns from` and `}from` are the tightest either form gets.
                self.out.push_str("import");
                match specifiers {
                    ImportSpecifiers::Namespace(name) => {
                        if !self.compact() {
                            self.out.push(' ');
                        }
                        self.out.push('*');
                        if !self.compact() {
                            self.out.push(' ');
                        }
                        self.out.push_str("as ");
                        self.out.push_str(name);
                        self.out.push(' ');
                    }
                    ImportSpecifiers::Named(names) => {
                        if !self.compact() {
                            self.out.push(' ');
                        }
                        self.out.push('{');
                        for (i, (exported, local)) in names.iter().enumerate() {
                            if i > 0 {
                                self.out.push(',');
                            }
                            if !self.compact() {
                                self.out.push(' ');
                            }
                            self.out.push_str(exported);
                            if exported != local {
                                self.out.push_str(" as ");
                                self.out.push_str(local);
                            }
                        }
                        self.out.push_str(if self.compact() { "}" } else { " } " });
                    }
                }
                self.out.push_str("from");
                if !self.compact() {
                    self.out.push(' ');
                }
                write_js_string(&mut self.out, source);
                self.end_stmt();
            }
            Stmt::Block(stmts) => {
                if stmts.is_empty() {
                    self.out.push_str("{}");
                    self.newline();
                    return;
                }
                self.out.push('{');
                self.newline();
                self.indent += 1;
                for stmt in stmts {
                    self.stmt(stmt);
                }
                self.indent -= 1;
                self.drop_final_semi();
                self.write_indent();
                self.out.push('}');
                self.newline();
            }
            Stmt::Comment(text) => {
                self.out.push_str("// ");
                for ch in text.chars() {
                    self.out
                        .push(if matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}') { ' ' } else { ch });
                }
                self.out.push('\n');
            }
            // Handled by `stmt`, which never reaches here with one.
            Stmt::Loc(_) => {}
        }
    }

    pub(super) fn declaration(&mut self, keyword: &str, decls: &[(String, Option<Expr>)]) {
        self.out.push_str(keyword);
        self.out.push(' ');
        for (i, (name, init)) in decls.iter().enumerate() {
            if i > 0 {
                self.separator();
            }
            self.declared_name(name);
            if let Some(init) = init {
                self.spaced_around("=");
                self.expr(init, PREC_ASSIGN);
            }
        }
        self.end_stmt();
    }

    /// Writes an `if` with its `else if` chain, without the trailing newline.
    ///
    /// The `then` branch keeps its braces whenever there is an `else`: a braceless branch of the
    /// one statement kind that could hold an `if` is what the dangling-else problem is made of, and
    /// [`Printer::branch_body`] refuses those anyway — this is the second lock on the same door.
    pub(super) fn if_chain(&mut self, test: &Expr, then: &[Stmt], els: Option<&[Stmt]>) {
        self.spaced("if");
        self.out.push('(');
        self.expr(test, 0);
        self.out.push(')');
        match els {
            None => self.branch_body(then),
            Some(_) => self.body(then),
        }
        match els.map(single_if) {
            None => {}
            Some(Some((markers, test, then, els))) => {
                self.spaced_around("else");
                if self.compact() {
                    self.out.push(' ');
                }
                // The markers print nothing; running them here is what puts the `if` they
                // describe on the mapping it deserves instead of breaking the chain in two.
                for marker in markers {
                    self.stmt(marker);
                }
                self.map_stmt();
                self.if_chain(test, then, els);
            }
            Some(None) => {
                if !self.compact() {
                    self.out.push(' ');
                }
                self.out.push_str("else");
                let start = self.out.len();
                self.branch_body(els.unwrap_or_default());
                self.glue(start);
            }
        }
    }
}
