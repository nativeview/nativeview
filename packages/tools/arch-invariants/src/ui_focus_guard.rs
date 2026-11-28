//! Mechanical `syn` AST guard enforcing `[INV:ui-controls-no-focus-signal-hack]`:
//! UI components under `packages/framework/ui/src/components/` MUST express `:hover`, `:active`,
//! `:focus`, `:focus-visible`, and `:disabled` visuals declaratively via `TypedStyle` /
//! `Interaction::state_rules` — never via `let mut *focused* = use_signal(|| false)` state hacks.

use syn::visit::{self, Visit};

use crate::{is_cfg_test_attr, is_test_or_bench_rs, line_at, RepoIndex, Violation};

const UI_COMPONENTS_DIR: &str = "packages/framework/ui/src/components";

fn is_focus_hack_ident(name: &str) -> bool {
    name.eq_ignore_ascii_case("focused")
        || name.eq_ignore_ascii_case("has_focus")
        || name
            .get(name.len().saturating_sub(8)..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case("_focused"))
        || name
            .get(..10)
            .is_some_and(|head| head.eq_ignore_ascii_case("is_focused"))
}

fn is_bool_false_signal_init(expr: &syn::Expr) -> bool {
    let syn::Expr::Call(call) = expr else {
        return false;
    };
    let callee = match &*call.func {
        syn::Expr::Path(p) => p
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default(),
        _ => return false,
    };
    if callee == "use_signal" {
        if let Some(syn::Expr::Closure(cl)) = call.args.first()
            && let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Bool(b),
                ..
            }) = &*cl.body
        {
            return !b.value;
        }
    } else if callee == "new"
        && let syn::Expr::Path(p) = &*call.func
        && p.path.segments.iter().any(|s| s.ident == "Signal")
        && let Some(syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Bool(b),
            ..
        })) = call.args.first()
    {
        return !b.value;
    }
    false
}

fn pat_ident_name(pat: &syn::Pat) -> Option<(String, usize)> {
    match pat {
        syn::Pat::Ident(pi) => Some((pi.ident.to_string(), pi.ident.span().start().line)),
        syn::Pat::Type(pt) => pat_ident_name(&pt.pat),
        _ => None,
    }
}

pub fn scan_ui_focus_signal_hacks(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    if is_cfg_test_attr(&ast.attrs) {
        return;
    }
    struct FocusSignalVisitor<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }
    impl<'ast> Visit<'ast> for FocusSignalVisitor<'_> {
        fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
            if is_cfg_test_attr(&m.attrs) {
                return;
            }
            visit::visit_item_mod(self, m);
        }

        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            if is_cfg_test_attr(&f.attrs) {
                return;
            }
            visit::visit_item_fn(self, f);
        }

        fn visit_local(&mut self, local: &'ast syn::Local) {
            if let Some(init) = &local.init
                && let Some((name, ln)) = pat_ident_name(&local.pat)
                && is_focus_hack_ident(&name)
                && is_bool_false_signal_init(&init.expr)
            {
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    format!(
                        "Component focus signal hack `{name} = use_signal(|| false)` is banned ([INV:ui-controls-no-focus-signal-hack]); use declarative TypedStyle StateRules (`on_focus_visible_with` / `on_focus_with`)"
                    ),
                ));
            }
            visit::visit_local(self, local);
        }
    }
    let mut visitor = FocusSignalVisitor { rel, raw, out };
    visitor.visit_file(ast);
}

pub fn check_ui_controls_no_focus_signal_hack(idx: &RepoIndex) -> Vec<Violation> {
    let files = idx.rs_files_under(UI_COMPONENTS_DIR);
    assert!(
        !files.is_empty(),
        "expected production UI component sources under {UI_COMPONENTS_DIR}"
    );
    let mut violations = Vec::new();
    for rel in files {
        if is_test_or_bench_rs(&rel) {
            continue;
        }
        if let Some(parsed) = idx.parse_rust(&rel) {
            scan_ui_focus_signal_hacks(&rel, &parsed.raw, &parsed.ast, &mut violations);
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_focus_signal_hack_and_allows_legitimate_open_signal() {
        let bad = r#"
            fn FakeButton() {
                let mut focused = use_signal(|| false);
                let mut trigger_focused = use_signal(|| false);
                let mut internal_open = use_signal(|| false);
            }
        "#;
        let ast = syn::parse_file(bad).expect("parse synthetic");
        let mut out = Vec::new();
        scan_ui_focus_signal_hacks("packages/framework/ui/src/components/fake.rs", bad, &ast, &mut out);
        assert_eq!(out.len(), 2, "expected 2 focus-signal violations, got {out:?}");
        assert!(out[0].reason.contains("focused"));
        assert!(out[1].reason.contains("trigger_focused"));
    }
}
