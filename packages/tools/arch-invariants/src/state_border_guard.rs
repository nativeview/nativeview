//! Mechanical `syn` AST guard enforcing `[INV:ui-state-invariant-border-width]`: `nve-ui`
//! components keep the same border width in every interaction/data state (selected,
//! highlighted, active, open, error, today, hover, pressed, drag-over, disabled, …). A state that
//! changes border width shifts layout by the delta and leaves no reserved border for Forced
//! Colors to paint; reserve the width (transparent when idle) and vary only the color.
//!
//! Checked: every expression flowing into a `border_width:` field (also shorthand), a
//! `.border(w, _)` or a `.border_width(w)` call. The value is resolved through same-function
//! `let` bindings (including tuple destructuring), `if`/`else if`/`else` chains, `match` arms and
//! blocks; when the leaf values differ (literal or not), every identifier of every condition that
//! selects between them must be a theme identifier or focus-related. Also flagged:
//! `.on_<state>_with(|p| … .border(…) / .border_width(…) …)` state-rule patches.
//!
//! Allowed: theme-level (not state) conditions on high contrast (`hc`, `theme.is_high_contrast()`)
//! and per-instance configuration props fixed for a component's lifetime (`variant`, e.g. a
//! borderless `CardVariant::Subtle`), which are not interaction/data states.
//! FOCUS EXEMPTION (temporary): conditions whose non-theme identifiers are all focus-related
//! (`focused`, `is_focus_visible`, …) and `on_focus_with` / `on_focus_visible_with` patches may
//! still widen the border, because the engine has no layout-neutral `outline` primitive yet.
//! Tracked by the "Layout-neutral `outline` focus-ring primitive" item in `docs/BACKLOG.md`;
//! delete this exemption when that slice lands.

use std::collections::HashMap;

use quote::ToTokens;
use syn::visit::{self, Visit};

use crate::dynamic_type_guard::{literal_f64, unwrap_expr};
use crate::{is_cfg_test_attr, is_test_or_bench_rs, line_at, RepoIndex, Violation};

const UI_COMPONENTS_DIR: &str = "packages/framework/ui/src/components";
/// Identifiers of theme-level and per-instance configuration (not interaction-state) conditions.
const NON_STATE_IDENTS: &[&str] = &["theme", "hc", "is_high_contrast", "variant"];
/// `let` → `if`/`match` → `let` resolution depth; deeper chains are treated as opaque values.
const MAX_RESOLVE_DEPTH: u8 = 8;

fn is_focus_ident(ident: &str) -> bool {
    ident.contains("focus")
}

/// Identifiers (paths, fields, method names) of a condition expression or pattern.
fn idents_of<'ast>(node: impl FnOnce(&mut dyn Visit<'ast>)) -> Vec<String> {
    struct Idents(Vec<String>);
    impl<'ast> Visit<'ast> for Idents {
        fn visit_ident(&mut self, i: &'ast proc_macro2::Ident) {
            self.0.push(i.to_string());
        }
    }
    let mut v = Idents(Vec::new());
    node(&mut v);
    v.0
}

/// One leaf value a border width can take: a numeric literal or opaque expression tokens.
#[derive(PartialEq)]
enum Leaf {
    Literal(f64),
    Tokens(String),
}

impl Leaf {
    fn of(expr: &syn::Expr) -> Self {
        literal_f64(expr).map_or_else(|| Self::Tokens(expr.to_token_stream().to_string()), Self::Literal)
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Literal(a), Self::Literal(b)) => (a - b).abs() <= 1e-6,
            _ => self == other,
        }
    }
}

/// Every leaf a border-width expression can evaluate to, plus the identifiers of every
/// condition (`if` conditions, `match` scrutinees and guards) that selects between them.
#[derive(Default)]
struct WidthChoice {
    leaves: Vec<Leaf>,
    conditions: Vec<String>,
}

type Bindings<'ast> = HashMap<String, (&'ast syn::Expr, Option<usize>)>;

/// Tail expression of a block (`{ …; value }`), if any.
fn block_value(block: &syn::Block) -> Option<&syn::Expr> {
    match block.stmts.last() {
        Some(syn::Stmt::Expr(e, None)) => Some(e),
        _ => None,
    }
}

/// Resolves `expr` (projected to tuple element `index`, if set) into `out`.
fn resolve(expr: &syn::Expr, index: Option<usize>, bindings: &Bindings<'_>, depth: u8, out: &mut WidthChoice) {
    let expr = unwrap_expr(expr);
    let mut opaque = || {
        let mut leaf = Leaf::of(expr);
        if let (Some(i), Leaf::Tokens(t)) = (index, &mut leaf) {
            t.push_str(&format!(" .{i}"));
        }
        out.leaves.push(leaf);
    };
    if depth >= MAX_RESOLVE_DEPTH {
        return opaque();
    }
    let depth = depth + 1;
    match expr {
        syn::Expr::If(ifx) => {
            let (Some((_, else_expr)), Some(then)) = (&ifx.else_branch, block_value(&ifx.then_branch)) else {
                return opaque();
            };
            out.conditions.extend(idents_of(|v| v.visit_expr(&ifx.cond)));
            resolve(then, index, bindings, depth, out);
            resolve(else_expr, index, bindings, depth, out);
        }
        syn::Expr::Match(m) => {
            out.conditions.extend(idents_of(|v| v.visit_expr(&m.expr)));
            for arm in &m.arms {
                if let Some((_, guard)) = &arm.guard {
                    out.conditions.extend(idents_of(|v| v.visit_expr(guard)));
                }
                resolve(&arm.body, index, bindings, depth, out);
            }
        }
        syn::Expr::Block(b) => match block_value(&b.block) {
            Some(value) => resolve(value, index, bindings, depth, out),
            None => opaque(),
        },
        syn::Expr::Tuple(t) if index.is_some_and(|i| i < t.elems.len()) => {
            resolve(&t.elems[index.unwrap_or_default()], None, bindings, depth, out);
        }
        syn::Expr::Path(p) => match p.path.get_ident().and_then(|i| bindings.get(&i.to_string())) {
            Some(&(bound, bound_index)) if index.is_none() || bound_index.is_none() => {
                resolve(bound, index.or(bound_index), bindings, depth, out);
            }
            _ => opaque(),
        },
        _ => opaque(),
    }
}

/// `Some(state identifiers)` when the width resolves to differing leaves selected by a
/// condition with at least one identifier that is neither theme-level nor focus-related.
fn state_dependent_width(expr: &syn::Expr, bindings: &Bindings<'_>) -> Option<Vec<String>> {
    let mut choice = WidthChoice::default();
    resolve(expr, None, bindings, 0, &mut choice);
    let first = choice.leaves.first()?;
    if choice.leaves.iter().all(|l| l.same(first)) {
        return None;
    }
    let mut state: Vec<String> = choice
        .conditions
        .into_iter()
        .filter(|i| !NON_STATE_IDENTS.contains(&i.as_str()) && !is_focus_ident(i))
        .collect();
    state.dedup();
    (!state.is_empty()).then_some(state)
}

fn sets_border_width(expr: &syn::Expr) -> bool {
    struct Finder(bool);
    impl<'ast> Visit<'ast> for Finder {
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            if matches!(call.method.to_string().as_str(), "border" | "border_width") {
                self.0 = true;
            }
            visit::visit_expr_method_call(self, call);
        }
    }
    let mut f = Finder(false);
    f.visit_expr(expr);
    f.0
}

pub fn scan_state_border_width(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    if is_cfg_test_attr(&ast.attrs) {
        return;
    }

    struct V<'a, 'ast> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
        /// `let` bindings of the enclosing function, in source order (later shadows earlier).
        bindings: Bindings<'ast>,
    }

    impl V<'_, '_> {
        fn check_width(&mut self, expr: &syn::Expr, line: usize) {
            if let Some(state) = state_dependent_width(expr, &self.bindings) {
                let state = state.join(", ");
                self.push(line, format!(
                    "border width depends on state `{state}` ([INV:ui-state-invariant-border-width]); reserve one width (transparent when idle) and vary only the color"
                ));
            }
        }

        fn push(&mut self, line: usize, reason: String) {
            self.out.push(Violation::new(self.rel, line, line_at(self.raw, line), reason));
        }

        fn in_fn_scope(&mut self, attrs: &[syn::Attribute], visit_body: impl FnOnce(&mut Self)) {
            if is_cfg_test_attr(attrs) {
                return;
            }
            let outer = std::mem::take(&mut self.bindings);
            visit_body(self);
            self.bindings = outer;
        }
    }

    impl<'ast> Visit<'ast> for V<'_, 'ast> {
        fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
            if !is_cfg_test_attr(&m.attrs) {
                visit::visit_item_mod(self, m);
            }
        }

        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            self.in_fn_scope(&f.attrs, |v| visit::visit_item_fn(v, f));
        }

        fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
            self.in_fn_scope(&f.attrs, |v| visit::visit_impl_item_fn(v, f));
        }

        fn visit_local(&mut self, local: &'ast syn::Local) {
            visit::visit_local(self, local);
            let Some(init) = &local.init else { return };
            let mut pat = &local.pat;
            if let syn::Pat::Type(t) = pat {
                pat = &t.pat;
            }
            match pat {
                syn::Pat::Ident(p) => {
                    self.bindings.insert(p.ident.to_string(), (&init.expr, None));
                }
                syn::Pat::Tuple(t) => {
                    for (i, elem) in t.elems.iter().enumerate() {
                        if let syn::Pat::Ident(p) = elem {
                            self.bindings.insert(p.ident.to_string(), (&init.expr, Some(i)));
                        }
                    }
                }
                _ => {}
            }
        }

        fn visit_field_value(&mut self, fv: &'ast syn::FieldValue) {
            if let syn::Member::Named(name) = &fv.member
                && name == "border_width"
            {
                self.check_width(&fv.expr, name.span().start().line);
            }
            visit::visit_field_value(self, fv);
        }

        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            let method = call.method.to_string();
            let line = call.method.span().start().line;
            match method.as_str() {
                "border" | "border_width" => {
                    if let Some(w) = call.args.first() {
                        self.check_width(w, line);
                    }
                }
                m if m.starts_with("on_")
                    && m.ends_with("_with")
                    && !is_focus_ident(m)
                    && call.args.iter().any(sets_border_width) =>
                {
                    self.push(line, format!(
                        "`.{m}(…)` state rule changes the border width ([INV:ui-state-invariant-border-width]); set the width in the base style and use `.border_color(…)` in the patch"
                    ));
                }
                _ => {}
            }
            visit::visit_expr_method_call(self, call);
        }
    }

    V { rel, raw, out, bindings: HashMap::new() }.visit_file(ast);
}

pub fn check_ui_state_invariant_border_width(idx: &RepoIndex) -> Vec<Violation> {
    let files = idx.rs_files_under(UI_COMPONENTS_DIR);
    assert!(!files.is_empty(), "expected production component sources under {UI_COMPONENTS_DIR}");
    let mut violations = Vec::new();
    for rel in files {
        if is_test_or_bench_rs(&rel) {
            continue;
        }
        if let Some(parsed) = idx.parse_rust(&rel) {
            scan_state_border_width(&rel, &parsed.raw, &parsed.ast, &mut violations);
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(src: &str) -> Vec<Violation> {
        let ast = syn::parse_file(src).expect("parse synthetic component");
        let mut out = Vec::new();
        scan_state_border_width("packages/framework/ui/src/components/x.rs", src, &ast, &mut out);
        out
    }

    /// Each `fn` body must yield exactly one violation.
    fn assert_each_fn_flagged_once(src: &str) {
        let fns = syn::parse_file(src).expect("parse").items.len();
        let found = scan(src);
        assert_eq!(found.len(), fns, "expected one violation per fn, got {found:#?}");
    }

    #[test]
    fn flags_literal_state_widths_and_state_rule_borders() {
        assert_each_fn_flagged_once(
            r#"
            fn a() { TypedSurfaceStyle { border_width: if is_selected { 1.0 } else { 0.0 }, ..x } }
            fn b() { ControlColors { border_width: if today { 1.0 } else { 0.0 }, ..y } }
            fn c() { TypedStyle::new().border(if active { 2.0 } else { 1.0 }, col) }
            fn d() { TypedStyle::new().on_drag_over_with(|p| p.bg(bg).border(2.0, col)) }
            fn e() { TypedStyle::new().on_hover_with(|p| p.border_width(2.0)) }
            fn f() { S { border_width: if a { 1.0 } else if b { 2.0 } else { 1.0 } } }
        "#,
        );
    }

    #[test]
    fn focus_or_theme_does_not_hide_a_state_identifier_in_the_same_condition() {
        assert_each_fn_flagged_once(
            r#"
            fn a() { S { border_width: if focused || selected { 2.0 } else { 1.0 } } }
            fn b() { S { border_width: if hc || selected { 2.0 } else { 1.0 } } }
            fn c() { S { border_width: if has_error || open || theme.is_high_contrast() { 2.0 } else { 1.0 } } }
        "#,
        );
    }

    #[test]
    fn flags_hoisted_lets_tuples_matches_and_non_literal_branches() {
        assert_each_fn_flagged_once(
            r#"
            fn hoisted() { let w = if sel { 2.0 } else { 1.0 }; S { border_width: w } }
            fn shorthand() { let border_width = if open { 2.0 } else { 1.0 }; S { border_width, ..d } }
            fn typed() { let w: f32 = if sel { 2.0 } else { 1.0 }; TypedStyle::new().border(w, c) }
            fn chained() { let a = if sel { 2.0 } else { 1.0 }; let b = a; S { border_width: b } }
            fn tuple() {
                let (w, color) = if err { (2.0, red) } else { (if hc { 2.0 } else { 1.0 }, gray) };
                S { border_width: w, border: color }
            }
            fn matched() { S { border_width: match state { St::A => 2.0, _ => 1.0 } } }
            fn guarded() { S { border_width: match v { _ if pressed => 2.0, _ => 1.0 } } }
            fn non_literal() { S { border_width: if sel { theme.x } else { 0.0 } } }
            fn block() { S { border_width: { let k = 1; if sel { k as f32 } else { 1.0 } } } }
        "#,
        );
    }

    #[test]
    fn allows_theme_focus_constant_and_identical_choices() {
        let ok = r#"
            fn a() { TypedSurfaceStyle { border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 }, ..x } }
            fn b() { ControlColors { border_width: if hc { 2.0 } else { 1.0 }, ..y } }
            fn c() { TypedSurfaceStyle { border_width: 1.0, ..z } }
            fn d() { TypedStyle::new().on_hover_with(|p| p.bg(h).border_color(f)) }
            fn e() { TypedStyle::new().on_focus_visible_with(|p| p.border(2.0, f)) }
            fn f() { TypedSurfaceStyle { border_width: if is_sel { 1.0 } else { 1.0 }, ..z } }
            fn g() { S { border_width: if focused { 2.0 } else { 1.0 } } }
            fn h() { S { border_width: if hc && is_focus_visible { 3.0 } else if hc { 2.0 } else { 1.0 } } }
            fn i() { S { border_width: if hc { theme.border.hc_width } else { theme.border.width } } }
            fn j() { let w = if theme.is_high_contrast() { 2.0 } else { 1.0 }; S { border_width: w } }
            fn k() { S { border_width: match v { V::A => 1.0, _ => 1.0 } } }
            fn l() { S { border_width: track.border_width } }
            fn m() { let w = if sel { 2.0 } else { 1.0 }; let _ = w; }
            fn n() { let w = 1.0; S { border_width: w } }
            fn o() {
                let (bg, w) = match variant { V::Subtle => (s, if hc { 1.0 } else { 0.0 }), _ => (r, 1.0) };
                S { border_width: w, background: bg }
            }
            #[cfg(test)]
            mod tests { fn t() { let _ = S { border_width: if sel { 1.0 } else { 0.0 } }; } }
        "#;
        assert!(scan(ok).is_empty(), "{:#?}", scan(ok));
    }

    #[test]
    fn let_bindings_do_not_leak_across_functions() {
        let src = r#"
            fn a() { let w = if sel { 2.0 } else { 1.0 }; let _ = w; }
            fn b() { S { border_width: w } }
            impl X { fn c(&self) { let w = if open { 2.0 } else { 1.0 }; } fn d(&self) { S { border_width: w } } }
        "#;
        assert!(scan(src).is_empty(), "{:#?}", scan(src));
    }
}
