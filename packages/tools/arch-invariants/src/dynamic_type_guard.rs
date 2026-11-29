//! Mechanical `syn` AST guard enforcing `[INV:dynamic-type-no-fixed-text-height]`:
//! Text-bearing `nve-ui` components under `packages/framework/ui/src/components/` MUST NOT use
//! fixed `.height_px(...)` constraints that clip 150%–300% Dynamic Type labels or glyphs.
//!
//! Only explicitly audited pure-geometric (non-text) primitives are permitted:
//! - `layout.rs::Separator`: 1px hairline divider (`height_px(1.0)` only)
//! - `forms.rs::Switch`: scaled track/thumb geometry (dynamic variable only; numeric literals forbidden)
//! - `split_pane.rs`, `bottom_sheet.rs`, `virtual_list/mod.rs`: viewport/divider/detent geometry

use syn::visit::{self, Visit};

use crate::{is_cfg_test_attr, is_test_or_bench_rs, line_at, RepoIndex, Violation};

const UI_COMPONENTS_DIR: &str = "packages/framework/ui/src/components";

const GEOMETRIC_EXEMPT_FILES: &[&str] = &[
    "packages/framework/ui/src/components/split_pane.rs",
    "packages/framework/ui/src/components/bottom_sheet.rs",
    "packages/framework/ui/src/components/virtual_list/mod.rs",
];

fn is_numeric_literal(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Float(_) | syn::Lit::Int(_),
            ..
        }) => true,
        syn::Expr::Unary(u) => is_numeric_literal(&u.expr),
        syn::Expr::Paren(p) => is_numeric_literal(&p.expr),
        syn::Expr::Group(g) => is_numeric_literal(&g.expr),
        _ => false,
    }
}

fn is_literal_one(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Float(f),
            ..
        }) => f.base10_parse::<f64>().is_ok_and(|v| (v - 1.0).abs() < 1e-6),
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(i),
            ..
        }) => i.base10_parse::<i64>().is_ok_and(|v| v == 1),
        syn::Expr::Paren(p) => is_literal_one(&p.expr),
        syn::Expr::Group(g) => is_literal_one(&g.expr),
        _ => false,
    }
}

pub fn scan_dynamic_type_fixed_height(
    rel: &str,
    raw: &str,
    ast: &syn::File,
    out: &mut Vec<Violation>,
) {
    if is_cfg_test_attr(&ast.attrs) || GEOMETRIC_EXEMPT_FILES.contains(&rel) {
        return;
    }

    struct HeightCallVisitor<'a> {
        rel: &'a str,
        raw: &'a str,
        current_fn: Option<String>,
        out: &'a mut Vec<Violation>,
    }

    impl<'ast> Visit<'ast> for HeightCallVisitor<'_> {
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
            let prev = self.current_fn.replace(f.sig.ident.to_string());
            visit::visit_item_fn(self, f);
            self.current_fn = prev;
        }

        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            if call.method == "height_px" {
                let ln = call.method.span().start().line;
                let arg = call.args.first();
                let fn_name = self.current_fn.as_deref().unwrap_or("");

                let allowed = if self.rel == "packages/framework/ui/src/components/layout.rs"
                    && fn_name == "Separator"
                {
                    arg.is_some_and(is_literal_one)
                } else if self.rel == "packages/framework/ui/src/components/forms.rs"
                    && fn_name == "Switch"
                {
                    arg.is_some_and(|e| !is_numeric_literal(e))
                } else {
                    false
                };

                if !allowed {
                    let reason = if self.rel == "packages/framework/ui/src/components/forms.rs"
                        && fn_name == "Switch"
                    {
                        "Switch track/thumb must scale dynamically via `theme.scaled_control_px(...)`, never raw literal `.height_px(...)` ([INV:dynamic-type-no-fixed-text-height])".to_owned()
                    } else {
                        format!(
                            "Fixed `.height_px(...)` in `{fn_name}` clips 150%–300% Dynamic Type ([INV:dynamic-type-no-fixed-text-height]); use `.min_height_px(theme.scaled_control_px(...))` instead"
                        )
                    };
                    self.out
                        .push(Violation::new(self.rel, ln, line_at(self.raw, ln), reason));
                }
            }
            visit::visit_expr_method_call(self, call);
        }
    }

    let mut visitor = HeightCallVisitor {
        rel,
        raw,
        current_fn: None,
        out,
    };
    visitor.visit_file(ast);
}

pub fn check_dynamic_type_no_fixed_text_height(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let files = idx.rs_files_under(UI_COMPONENTS_DIR);
    assert!(
        !files.is_empty(),
        "expected production component sources under {UI_COMPONENTS_DIR}"
    );
    for rel in files {
        if is_test_or_bench_rs(&rel) {
            continue;
        }
        if let Some(parsed) = idx.parse_rust(&rel) {
            scan_dynamic_type_fixed_height(&rel, &parsed.raw, &parsed.ast, &mut violations);
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_fixed_height_on_text_controls_and_unscaled_switch_while_allowing_geometric_primitives()
    {
        let bad_actions = r#"
            fn IconButton() {
                let s = TypedStyle::new().width_px(36.0).height_px(36.0);
                let ok = TypedStyle::new().min_height_px(36.0);
            }
            #[cfg(test)]
            mod tests {
                fn helper() {
                    let _ = TypedStyle::new().height_px(24.0);
                }
            }
        "#;
        let ast = syn::parse_file(bad_actions).expect("parse synthetic actions");
        let mut out = Vec::new();
        scan_dynamic_type_fixed_height(
            "packages/framework/ui/src/components/actions.rs",
            bad_actions,
            &ast,
            &mut out,
        );
        assert_eq!(out.len(), 1, "expected 1 violation in IconButton, got {out:?}");

        let switch_src = r#"
            fn Switch() {
                let good = TypedStyle::new().height_px(track_h);
                let bad = TypedStyle::new().height_px(24.0);
            }
            fn Checkbox() {
                let bad_cb = TypedStyle::new().height_px(box_dim);
            }
        "#;
        let ast = syn::parse_file(switch_src).expect("parse synthetic forms");
        let mut out = Vec::new();
        scan_dynamic_type_fixed_height(
            "packages/framework/ui/src/components/forms.rs",
            switch_src,
            &ast,
            &mut out,
        );
        assert_eq!(
            out.len(),
            2,
            "expected literal Switch height + Checkbox height violations, got {out:?}"
        );

        let sep_src = r#"
            fn Separator() {
                let ok = TypedStyle::new().height_px(1.0);
                let bad = TypedStyle::new().height_px(12.0);
            }
        "#;
        let ast = syn::parse_file(sep_src).expect("parse synthetic layout");
        let mut out = Vec::new();
        scan_dynamic_type_fixed_height(
            "packages/framework/ui/src/components/layout.rs",
            sep_src,
            &ast,
            &mut out,
        );
        assert_eq!(out.len(), 1, "expected non-1px Separator violation, got {out:?}");
    }
}
