//! The per item pass: renaming a function's locals to the shortest names that are free.

use super::*;

/// Renames the locals of every item in a codegen unit. A no-op unless `js-minify` is on.
pub(crate) fn shorten_locals(items: &mut [JsItem]) {
    if !crate::opts::get().minify {
        return;
    }
    for item in items {
        shorten_locals_in(&mut item.decl);
    }
}

/// Renames the locals of one declaration.
///
/// The declaration's own name is the item's, which only the link step may touch, so it goes into
/// the exclusion set rather than into the pool. Everything a function body declares — parameters,
/// `let`s, `const`s, the parameters of the arrows in it — is one flat pool, which is both simpler
/// than js_of_ocaml's per-scope bitsets and correct: renaming by name is a bijection over the
/// function's identifiers, so whatever shadowing the input had, the output has exactly the same.
pub(crate) fn shorten_locals_in(decl: &mut Stmt) {
    let mut collect = Collect::default();
    let own: Option<String> = match decl {
        Stmt::FunctionDecl { name, params, body } => {
            for param in params.iter_mut() {
                collect.add_param(param);
            }
            walk_stmts(body, &mut collect);
            Some(name.clone())
        }
        // A module level binding: a `static`, a vtable. Its name is the item's; its initializer may
        // still hold arrows with parameters of their own.
        Stmt::Let(name, Some(init)) | Stmt::Const(name, init) => {
            walk_expr(init, &mut collect);
            Some(name.clone())
        }
        _ => return,
    };

    let mut excluded: BTreeSet<String> = GLOBALS.iter().map(|name| (*name).to_string()).collect();
    excluded.extend(own);
    for name in collect.tally.keys() {
        if !collect.declared.contains(name) {
            excluded.insert(name.clone());
        }
    }

    let vars = assign(&collect.params, &collect.declared, &collect.tally, &excluded);
    // Labels are a namespace of their own in JavaScript: `a: for (;;) break a;` is legal beside a
    // variable `a`, so the labels start the alphabet again.
    let no_exclusions = BTreeSet::new();
    let labels = assign(&[], &collect.labels, &collect.label_tally, &no_exclusions);

    let scratch = (collect.has_switch && !collect.tally.contains_key("eval")).then(|| {
        excluded.extend(vars.values().cloned());
        Names::locals(&excluded).take()
    });
    let mut apply = Apply { vars: &vars, labels: &labels, scratch };
    match decl {
        Stmt::FunctionDecl { params, body, .. } => {
            for param in params.iter_mut() {
                apply.param(param);
            }
            walk_stmts(body, &mut apply);
        }
        Stmt::Let(_, Some(init)) | Stmt::Const(_, init) => walk_expr(init, &mut apply),
        _ => {}
    }
}

/// The allocation itself: parameters positionally, then the rest by falling occurrence count.
///
/// The tie-break on the name is not cosmetic. It makes the output a function of the input alone —
/// two runs of the same compilation must agree — and js_of_ocaml measured 1.8% off its compressed
/// size by ordering ties this way rather than leaving them to the hash table.
pub(super) fn assign(
    params: &[String],
    declared: &BTreeSet<String>,
    tally: &BTreeMap<String, usize>,
    excluded: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    let mut names = Names::locals(excluded);
    let mut out = BTreeMap::new();

    for param in params {
        out.entry(param.clone()).or_insert_with(|| names.take());
    }

    let mut rest: Vec<(&String, usize)> = tally
        .iter()
        .filter(|(name, _)| declared.contains(*name) && !out.contains_key(*name))
        .map(|(name, count)| (name, *count))
        .collect();
    rest.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    for (name, _) in rest {
        out.insert(name.clone(), names.take());
    }
    out
}

/// What a walk does at each kind of name. One walk, two implementations: one reads, one writes.
pub(super) trait Visit {
    fn declared(&mut self, name: &mut String);
    fn param(&mut self, name: &mut String);
    fn used(&mut self, name: &mut String);
    fn label_declared(&mut self, name: &mut String);
    fn label_used(&mut self, name: &mut String);
    fn switch(&mut self, stmt: &mut Stmt);
}

/// Every name a declaration binds, every name it mentions, and how often.
#[derive(Default)]
pub(super) struct Collect {
    has_switch: bool,
    pub(super) declared: BTreeSet<String>,
    /// Parameters in the order they are declared, function's own first. Deduplicated: two arrows
    /// may spell their parameter the same way.
    pub(super) params: Vec<String>,
    /// Occurrences of every identifier, bound or free. A name not in `declared` is free.
    pub(super) tally: BTreeMap<String, usize>,
    pub(super) labels: BTreeSet<String>,
    pub(super) label_tally: BTreeMap<String, usize>,
}

impl Collect {
    pub(super) fn add_param(&mut self, name: &str) {
        let bare = name.strip_prefix("...").unwrap_or(name);
        if self.declared.insert(bare.to_owned()) {
            self.params.push(bare.to_owned());
        }
        *self.tally.entry(bare.to_owned()).or_default() += 1;
    }
}

impl Visit for Collect {
    fn switch(&mut self, _: &mut Stmt) {
        self.has_switch = true;
    }

    fn declared(&mut self, name: &mut String) {
        self.declared.insert(name.clone());
        *self.tally.entry(name.clone()).or_default() += 1;
    }

    fn param(&mut self, name: &mut String) {
        self.add_param(name);
    }

    fn used(&mut self, name: &mut String) {
        let bare = name.strip_prefix("...").unwrap_or(name);
        *self.tally.entry(bare.to_owned()).or_default() += 1;
    }

    fn label_declared(&mut self, name: &mut String) {
        self.labels.insert(name.clone());
        *self.label_tally.entry(name.clone()).or_default() += 1;
    }

    fn label_used(&mut self, name: &mut String) {
        *self.label_tally.entry(name.clone()).or_default() += 1;
    }
}

pub(super) struct Apply<'a> {
    scratch: Option<String>,
    pub(super) vars: &'a BTreeMap<String, String>,
    pub(super) labels: &'a BTreeMap<String, String>,
}

impl Apply<'_> {
    pub(super) fn rename(map: &BTreeMap<String, String>, name: &mut String) {
        if let Some(bare) = name.strip_prefix("...") {
            if let Some(short) = map.get(bare) {
                *name = format!("...{short}");
            }
        } else if let Some(short) = map.get(name.as_str()) {
            name.clone_from(short);
        }
    }
}

impl Visit for Apply<'_> {
    fn switch(&mut self, stmt: &mut Stmt) {
        let Some(scratch) = &self.scratch else { return };
        // A free identifier can be a getter on the global object. Only lexical bindings
        // allocated by this pass are safe to read again across literal case tests.
        if let Stmt::Switch(Expr::Ident(disc), _) = stmt
            && !self.vars.values().any(|local| local == disc)
        {
            return;
        }
        jsast::compact_switch(stmt, scratch);
    }

    fn declared(&mut self, name: &mut String) {
        Apply::rename(self.vars, name);
    }

    fn param(&mut self, name: &mut String) {
        Apply::rename(self.vars, name);
    }

    fn used(&mut self, name: &mut String) {
        Apply::rename(self.vars, name);
    }

    fn label_declared(&mut self, name: &mut String) {
        Apply::rename(self.labels, name);
    }

    fn label_used(&mut self, name: &mut String) {
        Apply::rename(self.labels, name);
    }
}

pub(super) fn walk_stmts<V: Visit>(stmts: &mut [Stmt], v: &mut V) {
    for stmt in stmts {
        walk_stmt(stmt, v);
    }
}

pub(super) fn walk_stmt<V: Visit>(stmt: &mut Stmt, v: &mut V) {
    match stmt {
        Stmt::Expr(expr) | Stmt::Throw(expr) => walk_expr(expr, v),
        Stmt::Let(name, init) => {
            v.declared(name);
            if let Some(init) = init {
                walk_expr(init, v);
            }
        }
        Stmt::Lets(decls) => {
            for (name, init) in decls {
                v.declared(name);
                if let Some(init) = init {
                    walk_expr(init, v);
                }
            }
        }
        Stmt::Const(name, init) => {
            v.declared(name);
            walk_expr(init, v);
        }
        Stmt::Return(value) => {
            if let Some(value) = value {
                walk_expr(value, v);
            }
        }
        Stmt::If(test, then, els) => {
            walk_expr(test, v);
            walk_stmts(then, v);
            if let Some(els) = els {
                walk_stmts(els, v);
            }
        }
        Stmt::Switch(disc, cases) => {
            walk_expr(disc, v);
            for case in cases {
                for test in &mut case.tests {
                    walk_expr(test, v);
                }
                walk_stmts(&mut case.body, v);
            }
            v.switch(stmt);
        }
        Stmt::Labeled(label, inner) => {
            v.label_declared(label);
            walk_stmt(inner, v);
        }
        Stmt::LoopForever(label, body) => {
            if let Some(label) = label {
                v.label_declared(label);
            }
            walk_stmts(body, v);
        }
        Stmt::While(test, body) => {
            walk_expr(test, v);
            walk_stmts(body, v);
        }
        Stmt::Continue(label) | Stmt::Break(label) => {
            if let Some(label) = label {
                v.label_used(label);
            }
        }
        // Never emitted inside a body today; treated as a nested binding rather than assumed away.
        Stmt::FunctionDecl { name, params, body } => {
            v.declared(name);
            for param in params {
                v.param(param);
            }
            walk_stmts(body, v);
        }
        Stmt::Block(body) => walk_stmts(body, v),
        // An import declares names the whole program shares, and `link/` keeps them exactly as
        // they are spelled: renaming one here would rewrite the binding inside the `import` and
        // leave every use of it looking for something the module does not export.
        Stmt::Import { .. } | Stmt::Comment(_) | Stmt::Loc(_) => {}
    }
}

pub(super) fn walk_expr<V: Visit>(expr: &mut Expr, v: &mut V) {
    match expr {
        Expr::Ident(name) => v.used(name),
        Expr::Member(obj, _) => walk_expr(obj, v),
        Expr::Index(obj, index) => {
            walk_expr(obj, v);
            walk_expr(index, v);
        }
        Expr::Call(callee, args) | Expr::New(callee, args) => {
            walk_expr(callee, v);
            for arg in args {
                walk_expr(arg, v);
            }
        }
        Expr::Unary(_, operand) => walk_expr(operand, v),
        Expr::Binary(_, lhs, rhs) | Expr::Assign(lhs, rhs) => {
            walk_expr(lhs, v);
            walk_expr(rhs, v);
        }
        Expr::Cond(test, consequent, alternate) => {
            walk_expr(test, v);
            walk_expr(consequent, v);
            walk_expr(alternate, v);
        }
        Expr::Object(entries) => {
            for (_, value) in entries {
                walk_expr(value, v);
            }
        }
        Expr::Array(items) | Expr::Seq(items) => {
            for item in items {
                walk_expr(item, v);
            }
        }
        Expr::Arrow(params, body) => {
            for param in params {
                v.param(param);
            }
            match body {
                ArrowBody::Expr(body) => walk_expr(body, v),
            }
        }
        Expr::Num(_)
        | Expr::BigInt(_)
        | Expr::Str(_)
        | Expr::Bool(_)
        | Expr::Undefined
        | Expr::Null => {}
    }
}

// -------------------------------------------------------------------------------------------
// Pass 2: item names, at link time
// -------------------------------------------------------------------------------------------
