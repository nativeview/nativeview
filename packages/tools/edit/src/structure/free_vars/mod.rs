//! `syn::visit::Visit`-based free-variable and scope-binding analysis for `ViewNode` subtrees.
//!
//! Shared by both `Move` (cross-scope capture guard) and `ExtractComponent` (parameter inference).

mod macros;

use std::collections::BTreeSet;

use nativeview_view_syntax::{IfCond, InterpPart, StringAnalysis, ViewArg, ViewBlock, ViewNode};
use syn::visit::{self, Visit};
use syn::{BinOp, Expr, Pat, Stmt};

/// Result of analyzing free variables referenced anywhere inside a [`ViewNode`] subtree.
#[derive(Debug, Default)]
pub(crate) struct FreeVarAnalysis {
    /// Distinct unbound local identifiers in deterministic first-appearance order.
    pub(crate) free_vars: Vec<String>,
    /// Identifiers that are mutably borrowed (`&mut x`) or assigned (`x = ...`, `x += ...`).
    pub(crate) mutably_used: BTreeSet<String>,
    /// Identifiers referenced solely as direct `callee(...)` function calls.
    pub(crate) called_only: BTreeSet<String>,
    /// Whether `self` is referenced anywhere inside the subtree.
    pub(crate) captures_self: bool,
    /// Whether any embedded Rust expression failed to parse with `syn`.
    pub(crate) unparseable_expr: Option<String>,
}

/// Analyzes every expression, prop value, interpolated string, condition, scrutinee, guard,
/// iterator, and key inside `node`, respecting inner `for` / `if let` / `match` / `let` / closure
/// bindings while excluding struct field names, method names, named prop labels, paths/types, and
/// keywords.
pub(crate) fn analyze_free_vars(
    node: &ViewNode,
    known_outer_locals: &BTreeSet<String>,
) -> FreeVarAnalysis {
    let mut state = Analyzer {
        known_outer_locals,
        scopes: Vec::new(),
        seen_order: Vec::new(),
        seen_set: BTreeSet::new(),
        mutably_used: BTreeSet::new(),
        value_used: BTreeSet::new(),
        called_set: BTreeSet::new(),
        captures_self: false,
        unparseable_expr: None,
    };
    state.visit_view_node(node);
    let called_only = state
        .called_set
        .difference(&state.value_used)
        .cloned()
        .collect();
    FreeVarAnalysis {
        free_vars: state.seen_order,
        mutably_used: state.mutably_used,
        called_only,
        captures_self: state.captures_self,
        unparseable_expr: state.unparseable_expr,
    }
}

/// Returns `true` if the Rust expression string `raw` references `target` as a free variable
/// (ignoring field names, method names, and shadowed local bindings).
pub(crate) fn expr_str_mentions_ident(raw: &str, target: &str) -> bool {
    let mut known = BTreeSet::new();
    known.insert(target.to_owned());
    let mut state = Analyzer {
        known_outer_locals: &known,
        scopes: Vec::new(),
        seen_order: Vec::new(),
        seen_set: BTreeSet::new(),
        mutably_used: BTreeSet::new(),
        value_used: BTreeSet::new(),
        called_set: BTreeSet::new(),
        captures_self: false,
        unparseable_expr: None,
    };
    state.visit_expr_str(raw);
    state.seen_set.contains(target)
}

/// Collects every bound variable identifier from a Rust pattern string using `syn::Pat`.
pub(crate) fn collect_pat_idents_str(pat_src: &str, out: &mut BTreeSet<String>) {
    if let Ok(pat) = syn::parse::Parser::parse_str(Pat::parse_multi_with_leading_vert, pat_src) {
        collect_syn_pat_idents(&pat, out);
    }
}

/// Collects every bound variable identifier introduced by an [`IfCond`] (`if let` / let-chain).
pub(crate) fn collect_if_cond_bindings(cond: &IfCond, out: &mut BTreeSet<String>) {
    match cond {
        IfCond::Expr(_) => {}
        IfCond::Let { pat, .. } => collect_pat_idents_str(&pat.raw, out),
        IfCond::LetChain(e) => {
            if let Ok(expr) = syn::parse_str::<Expr>(&e.raw) {
                collect_let_chain_pat_idents(&expr, out);
            }
        }
    }
}

/// Collects every bound variable identifier from a parsed [`syn::Pat`].
pub(crate) fn collect_syn_pat_idents(pat: &Pat, out: &mut BTreeSet<String>) {
    match pat {
        Pat::Ident(pi) => {
            let name = pi.ident.to_string();
            // Bare uppercase idents without `mut`/`ref`/subpat can be unit enum variants like
            // `None` in patterns; exclude obvious variants (`None`, PascalCase unit variants).
            let is_unit_variant = pi.mutability.is_none()
                && pi.by_ref.is_none()
                && pi.subpat.is_none()
                && name.starts_with(|c: char| c.is_ascii_uppercase());
            if !is_unit_variant && name != "_" {
                out.insert(name);
            }
            if let Some((_, sub)) = &pi.subpat {
                collect_syn_pat_idents(sub, out);
            }
        }
        Pat::Tuple(t) => t.elems.iter().for_each(|e| collect_syn_pat_idents(e, out)),
        Pat::TupleStruct(ts) => ts.elems.iter().for_each(|e| collect_syn_pat_idents(e, out)),
        Pat::Struct(st) => st
            .fields
            .iter()
            .for_each(|f| collect_syn_pat_idents(&f.pat, out)),
        Pat::Slice(sl) => sl.elems.iter().for_each(|e| collect_syn_pat_idents(e, out)),
        Pat::Reference(r) => collect_syn_pat_idents(&r.pat, out),
        Pat::Paren(p) => collect_syn_pat_idents(&p.pat, out),
        Pat::Type(pt) => collect_syn_pat_idents(&pt.pat, out),
        Pat::Or(or) => or.cases.iter().for_each(|c| collect_syn_pat_idents(c, out)),
        _ => {}
    }
}

pub(crate) fn collect_let_chain_pat_idents(expr: &Expr, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Let(el) => collect_syn_pat_idents(&el.pat, out),
        Expr::Binary(b) if matches!(b.op, BinOp::And(_)) => {
            collect_let_chain_pat_idents(&b.left, out);
            collect_let_chain_pat_idents(&b.right, out);
        }
        Expr::Paren(p) => collect_let_chain_pat_idents(&p.expr, out),
        Expr::Group(g) => collect_let_chain_pat_idents(&g.expr, out),
        _ => {}
    }
}

pub(super) struct Analyzer<'a> {
    known_outer_locals: &'a BTreeSet<String>,
    scopes: Vec<BTreeSet<String>>,
    seen_order: Vec<String>,
    seen_set: BTreeSet<String>,
    mutably_used: BTreeSet<String>,
    value_used: BTreeSet<String>,
    called_set: BTreeSet<String>,
    captures_self: bool,
    unparseable_expr: Option<String>,
}

impl Analyzer<'_> {
    pub(super) fn is_bound(&self, name: &str) -> bool {
        self.scopes.iter().rev().any(|s| s.contains(name))
    }

    pub(super) fn push_scope(&mut self, names: BTreeSet<String>) {
        self.scopes.push(names);
    }

    pub(super) fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn bind_in_current(&mut self, pat: &Pat) {
        if let Some(top) = self.scopes.last_mut() {
            collect_syn_pat_idents(pat, top);
        }
    }

    pub(super) fn record_ident(&mut self, name: &str, is_callee: bool) {
        if name == "_" {
            return;
        }
        if name == "self" {
            self.captures_self = true;
            if self.seen_set.insert("self".to_owned()) {
                self.seen_order.push("self".to_owned());
            }
            self.value_used.insert("self".to_owned());
            return;
        }
        if self.is_bound(name) {
            return;
        }
        // Skip types, enum variants, and constants unless explicitly bound in the enclosing fn.
        if !self.known_outer_locals.contains(name)
            && name.starts_with(|c: char| c.is_ascii_uppercase())
        {
            return;
        }
        if matches!(name, "Self" | "crate" | "super" | "true" | "false") {
            return;
        }
        if self.seen_set.insert(name.to_owned()) {
            self.seen_order.push(name.to_owned());
        }
        if is_callee {
            self.called_set.insert(name.to_owned());
        } else {
            self.value_used.insert(name.to_owned());
        }
    }

    fn record_mut_target(&mut self, expr: &Expr) {
        if let Some(root) = root_ident_of_place(expr)
            && !self.is_bound(&root)
        {
            self.mutably_used.insert(root);
        }
    }

    fn visit_expr_str(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        match syn::parse_str::<Expr>(trimmed) {
            Ok(expr) => self.visit_expr(&expr),
            Err(_) => {
                if self.unparseable_expr.is_none() {
                    self.unparseable_expr = Some(trimmed.to_owned());
                }
            }
        }
    }

    pub(super) fn visit_interp(&mut self, analysis: &StringAnalysis) {
        if let StringAnalysis::Dynamic(dyn_str) = analysis {
            for part in &dyn_str.parts {
                if let InterpPart::Expr(slot) = part {
                    self.visit_expr_str(&slot.expr);
                }
            }
        }
    }

    pub(super) fn visit_view_block(&mut self, block: &ViewBlock) {
        for child in &block.children {
            self.visit_view_node(child);
        }
    }

    fn visit_view_node(&mut self, node: &ViewNode) {
        match node {
            ViewNode::Element(el) => {
                let mut pos_idx = 0usize;
                for arg in el.args.iter().flatten() {
                    match arg {
                        ViewArg::Positional { value, .. } => {
                            let is_interp_text = pos_idx == 0
                                && el.is_primitive()
                                && el.tag_name() == "Text"
                                && el.text_arg.is_some();
                            pos_idx += 1;
                            if is_interp_text {
                                if let Some(ref ta) = el.text_arg {
                                    self.visit_interp(ta);
                                }
                            } else {
                                self.visit_expr_str(&value.raw);
                            }
                        }
                        ViewArg::Named { value, .. } => {
                            // Prop label (`name`) is NEVER a free variable; only visit `value`.
                            self.visit_expr_str(&value.raw);
                        }
                    }
                }
                if let Some(ref ch) = el.children {
                    self.visit_view_block(ch);
                }
            }
            ViewNode::TextLit(lit) => self.visit_interp(&lit.analysis),
            ViewNode::Expr(e) => self.visit_expr_str(&e.expr.raw),
            ViewNode::If(if_node) => {
                for br in &if_node.branches {
                    match &br.cond {
                        IfCond::Expr(e) => {
                            self.visit_expr_str(&e.raw);
                            self.visit_view_block(&br.body);
                        }
                        IfCond::Let { pat, expr } => {
                            self.visit_expr_str(&expr.raw);
                            let mut bound = BTreeSet::new();
                            collect_pat_idents_str(&pat.raw, &mut bound);
                            self.push_scope(bound);
                            self.visit_view_block(&br.body);
                            self.pop_scope();
                        }
                        IfCond::LetChain(e) => {
                            self.push_scope(BTreeSet::new());
                            self.visit_expr_str(&e.raw);
                            self.visit_view_block(&br.body);
                            self.pop_scope();
                        }
                    }
                }
                if let Some(ref eb) = if_node.else_branch {
                    self.visit_view_block(eb);
                }
            }
            ViewNode::Match(m_node) => {
                self.visit_expr_str(&m_node.scrutinee.raw);
                for arm in &m_node.arms {
                    let mut bound = BTreeSet::new();
                    collect_pat_idents_str(&arm.pat.raw, &mut bound);
                    self.push_scope(bound);
                    if let Some(ref g) = arm.guard {
                        self.visit_expr_str(&g.raw);
                    }
                    self.visit_view_block(&arm.body);
                    self.pop_scope();
                }
            }
            ViewNode::For(f_node) => {
                self.visit_expr_str(&f_node.iter.raw);
                let mut bound = BTreeSet::new();
                collect_pat_idents_str(&f_node.pat.raw, &mut bound);
                self.push_scope(bound);
                if let Some(ref k) = f_node.key {
                    self.visit_expr_str(&k.raw);
                }
                self.visit_view_block(&f_node.body);
                self.pop_scope();
            }
        }
    }
}

impl<'ast> Visit<'ast> for Analyzer<'_> {
    fn visit_expr_path(&mut self, node: &'ast syn::ExprPath) {
        if node.qself.is_none()
            && node.path.leading_colon.is_none()
            && node.path.segments.len() == 1
        {
            let seg = &node.path.segments[0];
            if seg.arguments.is_none() {
                let name = seg.ident.to_string();
                self.record_ident(&name, false);
            }
        }
    }

    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        if let Expr::Path(ep) = &*node.func
            && ep.qself.is_none()
            && ep.path.leading_colon.is_none()
            && ep.path.segments.len() == 1
            && ep.path.segments[0].arguments.is_none()
        {
            let name = ep.path.segments[0].ident.to_string();
            self.record_ident(&name, true);
        } else {
            self.visit_expr(&node.func);
        }
        for arg in &node.args {
            self.visit_expr(arg);
        }
    }

    fn visit_expr_field(&mut self, node: &'ast syn::ExprField) {
        self.visit_expr(&node.base);
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        self.visit_expr(&node.receiver);
        for arg in &node.args {
            self.visit_expr(arg);
        }
    }

    fn visit_expr_struct(&mut self, node: &'ast syn::ExprStruct) {
        for field in &node.fields {
            self.visit_expr(&field.expr);
        }
        if let Some(ref rest) = node.rest {
            self.visit_expr(rest);
        }
    }

    fn visit_block(&mut self, node: &'ast syn::Block) {
        self.push_scope(BTreeSet::new());
        for stmt in &node.stmts {
            match stmt {
                Stmt::Local(local) => {
                    if let Some(ref init) = local.init {
                        self.visit_expr(&init.expr);
                        if let Some((_, ref div)) = init.diverge {
                            self.visit_expr(div);
                        }
                    }
                    self.bind_in_current(&local.pat);
                }
                Stmt::Expr(expr, _) => self.visit_expr(expr),
                Stmt::Macro(m) => self.visit_macro_tokens(&m.mac),
                Stmt::Item(_) => {}
            }
        }
        self.pop_scope();
    }

    fn visit_expr_closure(&mut self, node: &'ast syn::ExprClosure) {
        let mut bound = BTreeSet::new();
        for input in &node.inputs {
            collect_syn_pat_idents(input, &mut bound);
        }
        self.push_scope(bound);
        self.visit_expr(&node.body);
        self.pop_scope();
    }

    fn visit_expr_for_loop(&mut self, node: &'ast syn::ExprForLoop) {
        self.visit_expr(&node.expr);
        let mut bound = BTreeSet::new();
        collect_syn_pat_idents(&node.pat, &mut bound);
        self.push_scope(bound);
        self.visit_block(&node.body);
        self.pop_scope();
    }

    fn visit_expr_if(&mut self, node: &'ast syn::ExprIf) {
        self.push_scope(BTreeSet::new());
        self.visit_expr(&node.cond);
        self.visit_block(&node.then_branch);
        self.pop_scope();
        if let Some((_, ref else_expr)) = node.else_branch {
            self.visit_expr(else_expr);
        }
    }

    fn visit_expr_while(&mut self, node: &'ast syn::ExprWhile) {
        self.push_scope(BTreeSet::new());
        self.visit_expr(&node.cond);
        self.visit_block(&node.body);
        self.pop_scope();
    }

    fn visit_expr_let(&mut self, node: &'ast syn::ExprLet) {
        self.visit_expr(&node.expr);
        self.bind_in_current(&node.pat);
    }

    fn visit_expr_match(&mut self, node: &'ast syn::ExprMatch) {
        self.visit_expr(&node.expr);
        for arm in &node.arms {
            let mut bound = BTreeSet::new();
            collect_syn_pat_idents(&arm.pat, &mut bound);
            self.push_scope(bound);
            if let Some((_, ref guard)) = arm.guard {
                self.visit_expr(guard);
            }
            self.visit_expr(&arm.body);
            self.pop_scope();
        }
    }

    fn visit_expr_reference(&mut self, node: &'ast syn::ExprReference) {
        if node.mutability.is_some() {
            self.record_mut_target(&node.expr);
        }
        visit::visit_expr_reference(self, node);
    }

    fn visit_expr_assign(&mut self, node: &'ast syn::ExprAssign) {
        self.record_mut_target(&node.left);
        visit::visit_expr_assign(self, node);
    }

    fn visit_expr_binary(&mut self, node: &'ast syn::ExprBinary) {
        if matches!(
            node.op,
            BinOp::AddAssign(_)
                | BinOp::SubAssign(_)
                | BinOp::MulAssign(_)
                | BinOp::DivAssign(_)
                | BinOp::RemAssign(_)
                | BinOp::BitXorAssign(_)
                | BinOp::BitAndAssign(_)
                | BinOp::BitOrAssign(_)
                | BinOp::ShlAssign(_)
                | BinOp::ShrAssign(_)
        ) {
            self.record_mut_target(&node.left);
        }
        visit::visit_expr_binary(self, node);
    }

    fn visit_expr_macro(&mut self, node: &'ast syn::ExprMacro) {
        self.visit_macro_tokens(&node.mac);
    }
}

fn root_ident_of_place(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(ep) if ep.qself.is_none() && ep.path.segments.len() == 1 => {
            Some(ep.path.segments[0].ident.to_string())
        }
        Expr::Field(f) => root_ident_of_place(&f.base),
        Expr::Index(i) => root_ident_of_place(&i.expr),
        Expr::Paren(p) => root_ident_of_place(&p.expr),
        Expr::Unary(u) => root_ident_of_place(&u.expr),
        _ => None,
    }
}
