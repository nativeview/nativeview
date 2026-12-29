//! AST path-escape scanners (`build.rs`, `include_str!`, `include_bytes!`, `#[path = "..."]`)
//! for `[INV:publish-closure-clean]`.

use std::path::{Component, Path};

use syn::visit::{self, Visit};

use crate::Violation;

/// Returns `true` when joining `literal_path` onto `file_rel_in_crate`'s parent escapes the crate root.
pub fn relative_path_escapes_crate(file_rel_in_crate: &str, literal_path: &str) -> bool {
    let lit = Path::new(literal_path);
    if lit.is_absolute() {
        return true;
    }
    let parent = Path::new(file_rel_in_crate).parent().unwrap_or(Path::new(""));
    let mut depth: isize = 0;
    for comp in parent.components().chain(lit.components()) {
        match comp {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            Component::RootDir | Component::Prefix(_) => return true,
        }
    }
    false
}

/// Scans `build.rs` string literals for `..` parent-directory traversal outside the crate root.
pub fn scan_build_rs_escapes(rel: &str, src: &str, violations: &mut Vec<Violation>) {
    if !src.contains("..") {
        return;
    }
    let Ok(ast) = syn::parse_file(src) else {
        return;
    };
    struct BuildEscapeScan<'a> {
        rel: &'a str,
        violations: &'a mut Vec<Violation>,
    }
    impl<'ast> Visit<'ast> for BuildEscapeScan<'_> {
        fn visit_lit_str(&mut self, node: &'ast syn::LitStr) {
            let val = node.value();
            let has_parent_segment = Path::new(&val)
                .components()
                .any(|c| matches!(c, Component::ParentDir));
            if has_parent_segment {
                self.violations.push(Violation::new(
                    self.rel,
                    node.span().start().line,
                    val,
                    "Publishable crate `build.rs` must not reference parent (`..`) paths outside its crate root",
                ));
            }
        }
    }
    let mut scan = BuildEscapeScan { rel, violations };
    scan.visit_file(&ast);
}

/// Memoized wrapper around [`scan_rust_include_and_path_escapes`] keyed by `(rel, rel_in_crate, src)`.
pub(super) fn scan_rust_escapes_memoized(
    rel: &str,
    rel_in_crate: &str,
    src: &str,
) -> std::sync::Arc<[Violation]> {
    crate::source::memo::memo_file_scan_ctx(
        "publish_closure_escapes",
        rel,
        rel_in_crate,
        src,
        |r, s| {
            let mut local = Vec::new();
            scan_rust_include_and_path_escapes(r, rel_in_crate, s, &mut local);
            local
        },
    )
}

/// Scans a Rust file for `include_str!(...)`, `include_bytes!(...)`, or `#[path = "..."]`
/// literals that resolve outside the crate directory.
pub fn scan_rust_include_and_path_escapes(
    rel: &str,
    rel_in_crate: &str,
    src: &str,
    violations: &mut Vec<Violation>,
) {
    if !src.contains("include_str") && !src.contains("include_bytes") && !src.contains("path") {
        return;
    }
    let Ok(ast) = syn::parse_file(src) else {
        return;
    };
    struct EscapeScan<'a> {
        rel: &'a str,
        rel_in_crate: &'a str,
        violations: &'a mut Vec<Violation>,
    }
    impl<'ast> Visit<'ast> for EscapeScan<'_> {
        fn visit_attribute(&mut self, attr: &'ast syn::Attribute) {
            if attr.path().is_ident("path")
                && let syn::Meta::NameValue(nv) = &attr.meta
                && let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(s),
                    ..
                }) = &nv.value
                && relative_path_escapes_crate(self.rel_in_crate, &s.value())
            {
                self.violations.push(Violation::new(
                    self.rel,
                    s.span().start().line,
                    format!("#[path = \"{}\"]", s.value()),
                    "Publishable crate `#[path = ...]` attribute escapes crate directory",
                ));
            }
            visit::visit_attribute(self, attr);
        }

        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            let is_include = mac
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident == "include_str" || s.ident == "include_bytes");
            if is_include
                && let Ok(lit) = syn::parse2::<syn::LitStr>(mac.tokens.clone())
                && relative_path_escapes_crate(self.rel_in_crate, &lit.value())
            {
                let name = mac
                    .path
                    .segments
                    .last()
                    .map(|s| s.ident.to_string())
                    .unwrap_or_default();
                self.violations.push(Violation::new(
                    self.rel,
                    lit.span().start().line,
                    format!("{name}!(\"{}\")", lit.value()),
                    "Publishable crate `include_str!`/`include_bytes!` escapes crate directory (breaks `cargo package`)",
                ));
            }
            visit::visit_macro(self, mac);
        }
    }
    let mut scan = EscapeScan {
        rel,
        rel_in_crate,
        violations,
    };
    scan.visit_file(&ast);
}
