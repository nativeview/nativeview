//! `[INV:origins-reach-the-app]`: what is on screen leads to the app's source, not into the engine.
//!
//! Three things fail without a compile error when they are forgotten:
//!
//! - **A builder that does not pass its caller on.** A method on an element or a style that returns
//!   `Self` sets a value for whoever calls it. Without `#[origins(..)]` on its `impl`, the value
//!   leads into the library that defines the method.
//! - **A view that the engine wraps.** `AnyView::new` notes its caller for what has no place of its
//!   own, such as a string. Called by the engine for a view of the app, it has to pass the caller
//!   on, or be `AnyView::passed_on`.
//! - **An app that does not answer DevTools.** An `impl NvApp` around another app forwards
//!   `apply_hot_patch`; the default of `inspect` answers with nothing.

use syn::visit::{self, Visit};

use crate::{is_cfg_test_attr, line_at, RepoIndex, Violation};

/// Types whose builders write in the name of their caller.
pub const BUILDER_TYPES: [&str; 4] = ["LeafNode", "Node", "TextView", "TypedStyle"];

/// Files that define these types, or read a finished style: what they return is not a write.
pub const NOT_BUILDERS: [&str; 4] = [
    // `merged` / `merge_opt`: the writes of both styles are kept.
    "packages/core/style/src/merge.rs",
    // Defines what a write is.
    "packages/core/style/src/origins/mod.rs",
    "packages/core/style/src/origins/recorded.rs",
    // Children: the child knows its own place.
    "packages/core/view/src/node/mod.rs",
];

fn last_ident(ty: &syn::Type) -> Option<&syn::Ident> {
    match ty {
        syn::Type::Path(p) => p.path.segments.last().map(|s| &s.ident),
        _ => None,
    }
}

/// Whether the item passes the caller of its functions on.
fn records(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| a.path().segments.last().is_some_and(|s| s.ident == "origins"))
}

/// `fn name(self, ..) -> Self`.
fn is_builder(f: &syn::ImplItemFn) -> bool {
    let by_value = matches!(f.sig.inputs.first(), Some(syn::FnArg::Receiver(r)) if r.reference.is_none());
    let returns_self = matches!(&f.sig.output, syn::ReturnType::Type(_, ty) if last_ident(ty).is_some_and(|i| i == "Self"));
    by_value && returns_self
}

/// Reports builders on [`BUILDER_TYPES`] that lose their caller, and app wrappers that do not
/// answer DevTools.
pub fn scan_origins(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    struct Forwards(bool);
    impl<'ast> Visit<'ast> for Forwards {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(p) = &*call.func {
                self.0 |= p.path.segments.last().is_some_and(|s| s.ident == "apply_hot_patch");
            }
            visit::visit_expr_call(self, call);
        }

        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            self.0 |= call.method == "apply_hot_patch";
            visit::visit_expr_method_call(self, call);
        }
    }
    struct Impls<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }
    impl Impls<'_> {
        fn report(&mut self, line: usize, why: String) {
            self.out.push(Violation::new(self.rel, line, line_at(self.raw, line), why));
        }
    }
    impl<'ast> Visit<'ast> for Impls<'_> {
        fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
            if !is_cfg_test_attr(&m.attrs) {
                visit::visit_item_mod(self, m);
            }
        }

        fn visit_item_impl(&mut self, imp: &'ast syn::ItemImpl) {
            let fns = || {
                imp.items.iter().filter_map(|item| match item {
                    syn::ImplItem::Fn(f) => Some(f),
                    _ => None,
                })
            };
            let records = records(&imp.attrs);
            let builds = last_ident(&imp.self_ty).filter(|ty| BUILDER_TYPES.iter().any(|t| *ty == t));
            if let Some(ty) = builds
                && !records
                && let Some(f) = fns().find(|f| is_builder(f))
            {
                self.report(
                    f.sig.ident.span().start().line,
                    format!(
                        "`{ty}::{}` loses its caller ([INV:origins-reach-the-app]): put \
                         `#[nativeview_view::origins(callers)]` (elements) or \
                         `#[nativeview_style::origins(writes)]` (styles) on the `impl`",
                        f.sig.ident
                    ),
                );
            }
            let is_app = imp
                .trait_
                .as_ref()
                .and_then(|(_, path, _)| path.segments.last())
                .is_some_and(|s| s.ident == "NvApp");
            let forwards = is_app
                && fns().filter(|f| f.sig.ident == "apply_hot_patch").any(|f| {
                    let mut call = Forwards(false);
                    call.visit_block(&f.block);
                    call.0
                });
            if forwards && !fns().any(|f| f.sig.ident == "inspect") {
                self.report(
                    imp.impl_token.span.start().line,
                    "App wrapper forwards `apply_hot_patch` but not `inspect` \
                     ([INV:origins-reach-the-app]); the trait default leaves DevTools without \
                     components, places and reactivity"
                        .to_owned(),
                );
            }
            visit::visit_item_impl(self, imp);
        }
    }
    Impls { rel, raw, out }.visit_file(ast);
}

/// Reports calls of `AnyView::new` in the view layer that note a place in the engine.
pub fn scan_wrapped_views(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    struct Wraps<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
        /// The code that is visited passes its caller on. A closure never does.
        records: bool,
    }
    impl Wraps<'_> {
        fn within(&mut self, records: bool, visit: impl FnOnce(&mut Self)) {
            let outer = std::mem::replace(&mut self.records, records);
            visit(self);
            self.records = outer;
        }
    }
    impl<'ast> Visit<'ast> for Wraps<'_> {
        fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
            if !is_cfg_test_attr(&m.attrs) {
                visit::visit_item_mod(self, m);
            }
        }

        fn visit_item_impl(&mut self, imp: &'ast syn::ItemImpl) {
            self.within(records(&imp.attrs), |v| visit::visit_item_impl(v, imp));
        }

        fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
            self.within(self.records || records(&f.attrs), |v| visit::visit_impl_item_fn(v, f));
        }

        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            self.within(records(&f.attrs), |v| visit::visit_item_fn(v, f));
        }

        fn visit_expr_closure(&mut self, c: &'ast syn::ExprClosure) {
            self.within(false, |v| visit::visit_expr_closure(v, c));
        }

        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(p) = &*call.func
                && !self.records
                && p.path.segments.iter().rev().map(|s| s.ident.to_string()).take(2).eq(["new", "AnyView"])
            {
                let line = p.path.segments[0].ident.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    line,
                    line_at(self.raw, line),
                    "`AnyView::new` notes a place in the engine ([INV:origins-reach-the-app]): use \
                     `AnyView::passed_on` for a view that the app made, or put `#[crate::origins(callers)]` \
                     on the function"
                        .to_owned(),
                ));
            }
            visit::visit_expr_call(self, call);
        }
    }
    Wraps { rel, raw, out, records: false }.visit_file(ast);
}

/// Every production source of the repository.
pub fn check_origins_reach_the_app(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for rel in idx.tracked.iter().filter(|p| p.ends_with(".rs")) {
        if idx.is_test_tooling(rel) || NOT_BUILDERS.contains(&rel.as_str()) {
            continue;
        }
        if let Some(parsed) = idx.parse_rust_if_contains(rel, "impl") {
            scan_origins(rel, &parsed.raw, &parsed.ast, &mut violations);
            // DevTools are an app of their own: their places lead to them.
            if rel.starts_with("packages/core/view/src/") && !rel.starts_with("packages/core/view/src/devtools/") {
                scan_wrapped_views(rel, &parsed.raw, &parsed.ast, &mut violations);
            }
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(src: &str) -> Vec<String> {
        let ast = syn::parse_file(src).expect("test source parses");
        let mut out = Vec::new();
        scan_origins("x.rs", src, &ast, &mut out);
        out.into_iter().map(|v| v.reason).collect()
    }

    #[test]
    fn builders_without_the_attribute_are_reported() {
        for ty in BUILDER_TYPES {
            let found = scan(&format!("impl GlowExt for {ty} {{ fn glow(self) -> Self {{ self }} }}"));
            assert_eq!(found.len(), 1, "{ty}");
            assert!(found[0].contains(&format!("`{ty}::glow`")), "{found:?}");
        }
        assert_eq!(scan("impl TypedStyle { pub fn gap(mut self, v: f32) -> Self { self } }").len(), 1);
    }

    #[test]
    fn builders_with_the_attribute_and_other_methods_pass() {
        for src in [
            "#[origins(callers)] impl GlowExt for Node { fn glow(self) -> Self { self } }",
            "#[nativeview_style::origins(writes)] impl TypedStyle { fn gap(self) -> Self { self } }",
            "impl Node { fn count(&self) -> usize { 0 } fn new() -> Self { Node } }",
            "impl Read for Node { fn into_parts(self) -> Parts { todo() } }",
            "impl GlowExt for Other { fn glow(self) -> Self { self } }",
            "#[cfg(test)] mod t { impl GlowExt for Node { fn glow(self) -> Self { self } } }",
        ] {
            assert!(scan(src).is_empty(), "{src}: {:?}", scan(src));
        }
    }

    #[test]
    fn wrapped_views_pass_their_caller_on() {
        let scan = |src: &str| {
            let ast = syn::parse_file(src).expect("test source parses");
            let mut out = Vec::new();
            scan_wrapped_views("x.rs", src, &ast, &mut out);
            out.len()
        };
        for (src, violations) in [
            ("fn child(c: C) -> AnyView { AnyView::new(c) }", 1),
            ("#[crate::origins(callers)] fn child(c: C) -> AnyView { AnyView::new(c) }", 0),
            ("impl Node { #[origins(callers)] fn child(c: C) -> AnyView { AnyView::new(c) } }", 0),
            ("#[origins(callers)] impl Node { fn child(c: C) -> AnyView { crate::view::AnyView::new(c) } }", 0),
            ("#[origins(callers)] fn later(c: C) -> F { move || AnyView::new(c()) }", 1),
            ("fn later(c: C) -> F { move || AnyView::passed_on(c()) }", 0),
            ("#[cfg(test)] mod t { fn child(c: C) -> AnyView { AnyView::new(c) } }", 0),
        ] {
            assert_eq!(scan(src), violations, "{src}");
        }
    }

    #[test]
    fn app_wrappers_forward_inspect() {
        let forwards = "fn apply_hot_patch(&mut self, p: &P) -> bool { self.app.apply_hot_patch(p) }";
        let path = "fn apply_hot_patch(&mut self, p: &P) -> bool { RuntimeApp::apply_hot_patch(&mut self.app, p) }";
        let inspect = "fn inspect(&self, q: &[u8]) -> Vec<u8> { self.app.inspect(q) }";
        assert_eq!(scan(&format!("impl NvApp for A {{ {forwards} }}")).len(), 1);
        assert_eq!(scan(&format!("impl nativeview_engine::NvApp for A {{ {path} }}")).len(), 1);
        assert!(scan(&format!("impl NvApp for A {{ {forwards} {inspect} }}")).is_empty());
        assert!(scan("impl NvApp for A { fn apply_hot_patch(&mut self, p: &P) -> bool { false } }").is_empty());
    }
}
