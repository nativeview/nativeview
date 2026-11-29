//! Mechanical `syn` AST guard enforcing `[INV:ui-state-invariant-border-width]`: `nve-ui`
//! components keep the same border width in every interaction/data state (selected,
//! highlighted, active, today, hover, pressed, drag-over, disabled, …). A state that changes
//! border width shifts layout by the delta and leaves no reserved border for Forced Colors to
//! paint; reserve the width (transparent when idle) and vary only the color.
//!
//! Checked shapes:
//! - `border_width: if <cond> { a } else { b }` (struct fields, e.g. `TypedSurfaceStyle` /
//!   `ControlColors`) and `.border(if …, _)` / `.border_width(if …)` with differing literal branches;
//! - `.on_<state>_with(|p| … .border(…) / .border_width(…) …)` state-rule patches.
//!
//! Allowed: theme-level (not state) conditions on high contrast (`hc`, `is_high_contrast()`).
//! FOCUS EXEMPTION (temporary): `focused` conditions and `on_focus_with` /
//! `on_focus_visible_with` patches may still widen the border, because the engine has no
//! layout-neutral `outline` primitive yet. Tracked by the "Layout-neutral `outline` focus-ring
//! primitive" item in `docs/BACKLOG.md`; delete this exemption when that slice lands.

use syn::visit::{self, Visit};

use crate::dynamic_type_guard::{literal_f64, unwrap_expr};
use crate::{is_cfg_test_attr, is_test_or_bench_rs, line_at, RepoIndex, Violation};

const UI_COMPONENTS_DIR: &str = "packages/framework/ui/src/components";

/// Space-separated identifiers (paths, fields, method names) of a condition expression.
fn cond_idents(expr: &syn::Expr) -> String {
    struct Idents(Vec<String>);
    impl<'ast> Visit<'ast> for Idents {
        fn visit_ident(&mut self, i: &'ast proc_macro2::Ident) {
            self.0.push(i.to_string());
        }
    }
    let mut v = Idents(Vec::new());
    v.visit_expr(expr);
    v.0.join(" ")
}

/// Theme-level (not interaction-state) conditions that may pick a different width.
fn is_theme_condition(cond: &str) -> bool {
    cond.split(' ').any(|t| t == "hc" || t == "is_high_contrast")
}

/// See the module docs: focus is exempt until `[INV:ui-focus-ring-outline]` ships.
fn is_focus_exempt(text: &str) -> bool {
    text.contains("focus")
}

/// `Some(cond)` when `expr` is an `if`/`else` whose literal branches differ.
fn state_dependent_width(expr: &syn::Expr) -> Option<String> {
    let syn::Expr::If(ifx) = unwrap_expr(expr) else {
        return None;
    };
    let then_val = match ifx.then_branch.stmts.as_slice() {
        [syn::Stmt::Expr(e, None)] => literal_f64(e)?,
        _ => return None,
    };
    let (_, else_expr) = ifx.else_branch.as_ref()?;
    let else_val = match unwrap_expr(else_expr) {
        syn::Expr::Block(b) => match b.block.stmts.as_slice() {
            [syn::Stmt::Expr(e, None)] => literal_f64(e)?,
            _ => return None,
        },
        other => literal_f64(other)?,
    };
    ((then_val - else_val).abs() > 1e-6).then(|| cond_idents(&ifx.cond))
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

    struct V<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }

    impl V<'_> {
        fn check_width(&mut self, expr: &syn::Expr, line: usize) {
            if let Some(cond) = state_dependent_width(expr)
                && !is_theme_condition(&cond)
                && !is_focus_exempt(&cond)
            {
                self.push(line, format!(
                    "border width depends on state `{cond}` ([INV:ui-state-invariant-border-width]); reserve one width (transparent when idle) and vary only the color"
                ));
            }
        }

        fn push(&mut self, line: usize, reason: String) {
            self.out.push(Violation::new(self.rel, line, line_at(self.raw, line), reason));
        }
    }

    impl<'ast> Visit<'ast> for V<'_> {
        fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
            if !is_cfg_test_attr(&m.attrs) {
                visit::visit_item_mod(self, m);
            }
        }

        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            if !is_cfg_test_attr(&f.attrs) {
                visit::visit_item_fn(self, f);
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
                    && !is_focus_exempt(m)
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

    V { rel, raw, out }.visit_file(ast);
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

    #[test]
    fn flags_state_widths_and_state_rule_borders_but_not_theme_or_focus() {
        let bad = r#"
            fn Row() {
                let a = TypedSurfaceStyle { border_width: if is_selected { 1.0 } else { 0.0 }, ..x };
                let b = ControlColors { border_width: if today { 1.0 } else { 0.0 }, ..y };
                let c = TypedStyle::new().border(if active { 2.0 } else { 1.0 }, col);
                let d = TypedStyle::new().on_drag_over_with(|p| p.bg(bg).border(2.0, col));
                let e = TypedStyle::new().on_hover_with(|p| p.border_width(2.0));
            }
        "#;
        assert_eq!(scan(bad).len(), 5, "{:?}", scan(bad));

        let ok = r#"
            fn Row() {
                let a = TypedSurfaceStyle { border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 }, ..x };
                let b = ControlColors { border_width: if hc { 2.0 } else { 1.0 }, ..y };
                let c = TypedSurfaceStyle { border_width: 1.0, ..z };
                let d = TypedStyle::new().on_hover_with(|p| p.bg(h).border_color(f));
                let e = TypedStyle::new().on_focus_visible_with(|p| p.border(2.0, f));
                let g = TypedSurfaceStyle { border_width: if is_sel { 1.0 } else { 1.0 }, ..z };
            }
            #[cfg(test)]
            mod tests { fn t() { let _ = S { border_width: if sel { 1.0 } else { 0.0 } }; } }
        "#;
        assert!(scan(ok).is_empty(), "{:?}", scan(ok));
    }
}
