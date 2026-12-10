//! Mechanical `syn` AST guard enforcing `[INV:ui-controls-no-focus-signal-hack]`:
//! UI and docs components under `packages/framework/ui/src/components/` and
//! `packages/framework/docs/src/` MUST express `:hover`, `:active`, `:focus`, `:focus-visible`,
//! and `:disabled` visuals declaratively via `TypedStyle` / `Interaction::state_rules` — never via
//! reactive boolean focus signals/copy-values (`use_signal(|| false)`, `use_signal(|| true)`,
//! `use_signal(bool::default)`, `Signal::new(...)`, `CopyValue::new(...)`, or
//! `use_hook(|| CopyValue::new(...))`).

use syn::visit::{self, Visit};

use crate::{is_cfg_test_attr, line_at, RepoIndex, Violation};

const AUDITED_DIRS: [&str; 3] = [
    "packages/framework/ui/src/components",
    "packages/framework/markdown/src",
    "packages/framework/docs/src",
];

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

fn unwrap_single_expr_block(expr: &syn::Expr) -> &syn::Expr {
    let mut cur = expr;
    loop {
        match cur {
            syn::Expr::Block(b) if b.block.stmts.len() == 1 => {
                if let syn::Stmt::Expr(inner, None) = &b.block.stmts[0] {
                    cur = inner;
                    continue;
                }
                return cur;
            }
            syn::Expr::Group(g) => cur = &g.expr,
            syn::Expr::Paren(p) => cur = &p.expr,
            _ => return cur,
        }
    }
}

fn is_bool_default_path(path: &syn::Path) -> bool {
    let mut iter = path.segments.iter().rev();
    let Some(last) = iter.next() else {
        return false;
    };
    let Some(prev) = iter.next() else {
        return false;
    };
    last.ident == "default" && prev.ident == "bool"
}

fn is_bool_value_expr(expr: &syn::Expr) -> bool {
    match unwrap_single_expr_block(expr) {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Bool(_),
            ..
        }) => true,
        syn::Expr::Call(call) => match &*call.func {
            syn::Expr::Path(p) => is_bool_default_path(&p.path) && call.args.is_empty(),
            _ => false,
        },
        _ => false,
    }
}

fn is_bool_signal_init(expr: &syn::Expr) -> bool {
    let syn::Expr::Call(call) = unwrap_single_expr_block(expr) else {
        return false;
    };
    let syn::Expr::Path(p) = &*call.func else {
        return false;
    };
    let callee = p
        .path
        .segments
        .last()
        .map(|s| s.ident.to_string())
        .unwrap_or_default();
    if callee == "use_signal" {
        let Some(arg) = call.args.first() else {
            return false;
        };
        return match unwrap_single_expr_block(arg) {
            syn::Expr::Closure(cl) => is_bool_value_expr(&cl.body),
            syn::Expr::Path(arg_path) => is_bool_default_path(&arg_path.path),
            _ => false,
        };
    }
    if callee == "use_hook" {
        if let Some(arg) = call.args.first()
            && let syn::Expr::Closure(cl) = unwrap_single_expr_block(arg)
        {
            return is_bool_signal_init(&cl.body);
        }
        return false;
    }
    if callee == "new"
        && p.path
            .segments
            .iter()
            .any(|s| s.ident == "Signal" || s.ident == "CopyValue")
        && let Some(arg) = call.args.first()
    {
        return is_bool_value_expr(arg);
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
                && is_bool_signal_init(&init.expr)
            {
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    format!(
                        "Component focus signal hack `{name}` is banned ([INV:ui-controls-no-focus-signal-hack]); use declarative TypedStyle StateRules (`on_focus_visible_with` / `on_focus_with`)"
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
    let mut violations = Vec::new();
    for dir in AUDITED_DIRS {
        let files = idx.rs_files_under(dir);
        assert!(
            !files.is_empty(),
            "expected production component sources under {dir}"
        );
        for rel in files {
            if idx.is_test_tooling(&rel) {
                continue;
            }
            if let Some(parsed) = idx.parse_rust(&rel) {
                scan_ui_focus_signal_hacks(&rel, &parsed.raw, &parsed.ast, &mut violations);
            }
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_all_focus_signal_hack_forms_and_skips_legitimate_and_test_code() {
        let src = r#"
            fn FakeButton() {
                let mut focused = use_signal(|| false);
                let mut trigger_focused = use_signal(|| true);
                let mut has_focus: Signal<bool> = use_signal(bool::default);
                let is_focused_row = use_signal(|| { false });
                let mut input_focused = Signal::new(false);
                let mut btn_focused = CopyValue::new(true);
                let mut hook_focused = use_hook(|| CopyValue::new(false));
                let mut def_focused = use_signal(|| bool::default());
                // Allowed: non-focus open state & structured non-bool CopyValue
                let mut internal_open = use_signal(|| false);
                let mut trigger_state = use_hook(|| CopyValue::new(TriggerState::default()));
            }

            #[cfg(test)]
            fn test_only_helper() {
                let mut focused = use_signal(|| false);
            }

            #[cfg(test)]
            mod inner_tests {
                fn helper() {
                    let mut has_focus = CopyValue::new(false);
                }
            }
        "#;
        let ast = syn::parse_file(src).expect("parse synthetic");
        let mut out = Vec::new();
        scan_ui_focus_signal_hacks("packages/framework/ui/src/components/fake.rs", src, &ast, &mut out);
        assert_eq!(out.len(), 8, "expected 8 focus-signal violations, got {out:?}");
        for expected in [
            "focused",
            "trigger_focused",
            "has_focus",
            "is_focused_row",
            "input_focused",
            "btn_focused",
            "hook_focused",
            "def_focused",
        ] {
            assert!(
                out.iter().any(|v| v.reason.contains(expected)),
                "expected violation mentioning `{expected}`, got {out:?}"
            );
        }
    }
}
