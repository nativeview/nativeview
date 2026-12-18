//! `syn` AST inspection verifying `impl WebBackend { pub fn new(...) }` never auto-registers
//! optional module symbols or feature-gates `camera` / `motion` module wiring.

use syn::visit::{self, Visit};

use crate::{is_cfg_test_attr, line_at, RepoIndex, Violation};

pub fn check_web_backend_new_auto_reg(idx: &RepoIndex) -> Vec<Violation> {
    let web_files = idx.rs_files_under("packages/backends/web/src");
    assert!(
        !web_files.is_empty(),
        "expected Rust sources under packages/backends/web/src"
    );

    let mut found_new = false;
    let mut violations = Vec::new();
    for rel in web_files {
        let Some(parsed) = idx.parse_rust_if_contains(&rel, "WebBackend") else {
            continue;
        };
        if scan_web_backend_ast(&rel, &parsed.raw, &parsed.ast, &mut violations) {
            found_new = true;
        }
    }
    assert!(
        found_new,
        "Could not locate `impl WebBackend {{ pub fn new(...) }}` under packages/backends/web/src"
    );
    violations
}

fn cfg_meta_has_banned_module_feature(meta: &syn::Meta) -> Option<&'static str> {
    match meta {
        syn::Meta::NameValue(nv) if nv.path.is_ident("feature") => {
            if let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            }) = &nv.value
            {
                match s.value().as_str() {
                    "camera" => return Some("camera"),
                    "motion" => return Some("motion"),
                    _ => {}
                }
            }
            None
        }
        syn::Meta::List(list) => list
            .parse_args_with(
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
            )
            .ok()
            .and_then(|items| items.iter().find_map(cfg_meta_has_banned_module_feature)),
        _ => None,
    }
}

pub fn scan_web_backend_ast(
    rel: &str,
    raw: &str,
    ast: &syn::File,
    out: &mut Vec<Violation>,
) -> bool {
    if is_cfg_test_attr(&ast.attrs) {
        return false;
    }

    struct NewBodyScan<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }
    const BANNED: &[&str] = &[
        "register_module",
        "register_extension",
        "nativeview_camera",
        "nativeview_motion",
        "CameraPreview",
        "MotionDriver",
    ];
    impl<'ast> Visit<'ast> for NewBodyScan<'_> {
        fn visit_ident(&mut self, i: &'ast syn::Ident) {
            let s = i.to_string();
            if BANNED.contains(&s.as_str()) {
                let ln = i.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    format!("WebBackend::new() must not auto-register optional module symbol `{s}`"),
                ));
            }
        }

        fn visit_attribute(&mut self, attr: &'ast syn::Attribute) {
            if attr.path().is_ident("cfg")
                && let Ok(meta) = attr.parse_args::<syn::Meta>()
                && let Some(feat) = cfg_meta_has_banned_module_feature(&meta)
            {
                let ln = attr.pound_token.span.start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    format!(
                        "WebBackend::new() must not feature-gate optional module auto-registration (`feature = \"{feat}\"`)"
                    ),
                ));
            }
            visit::visit_attribute(self, attr);
        }
    }

    let mut found = false;
    for item in &ast.items {
        if let syn::Item::Impl(imp) = item
            && imp.trait_.is_none()
            && !is_cfg_test_attr(&imp.attrs)
            && matches!(&*imp.self_ty, syn::Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "WebBackend"))
        {
            for ii in &imp.items {
                if let syn::ImplItem::Fn(func) = ii
                    && func.sig.ident == "new"
                    && !is_cfg_test_attr(&func.attrs)
                {
                    found = true;
                    let mut scanner = NewBodyScan { rel, raw, out };
                    for attr in &func.attrs {
                        scanner.visit_attribute(attr);
                    }
                    scanner.visit_block(&func.block);
                }
            }
        }
    }
    found
}
