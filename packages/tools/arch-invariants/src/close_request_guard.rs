//! Mechanical `syn` AST guard enforcing `[INV:close-request-single-path]`: an unconsumed
//! `Escape` / `GoBack` key down closes overlays only through the runtime close request
//! (`ValidatedEvent::is_close_request_key_down` -> `LaidOutScene::close_request_events`), never
//! through a component's own key handler.
//!
//! Close-key string literals in non-test `nve-ui` sources are allowed only in the widget-internal
//! key policies below, where focus stays on a trigger that owns the key (WAI-ARIA combobox /
//! listbox / tooltip patterns) and the handler consumes it, so no close request follows. Every
//! other component closes through its overlay's `onclose`.
//!
//! An app wrapper (`impl NveApp | RuntimeApp | DesktopApp`) whose `dispatch_events` forwards to an
//! inner app or surface must forward `take_close_request` too: the trait default (`false`) would
//! silently drop every close request of the wrapped app.

use syn::visit::{self, Visit};

use crate::{is_cfg_test_attr, is_test_or_bench_rs, line_at, RepoIndex, Violation};

const AUDITED_DIR: &str = "packages/framework/ui/src";

/// Close keys recognized by `ValidatedEvent::is_close_request_key_down`.
pub const CLOSE_KEYS: [&str; 2] = ["Escape", "GoBack"];

/// Widget-internal key policies that consume a close key themselves.
pub const WIDGET_KEY_POLICY_FILES: [&str; 3] = [
    // Collapsible listbox: `Escape` collapses the popup and keeps focus in the input.
    "packages/framework/ui/src/components/combobox_state.rs",
    // Select listbox: `Escape` collapses the popup and keeps focus on the trigger.
    "packages/framework/ui/src/components/select_state.rs",
    // Tooltip trigger: `Escape` hides the hint while focus stays on its trigger.
    "packages/framework/ui/src/components/tooltip.rs",
];

/// Reports every close-key string literal outside test code in `rel`.
pub fn scan_close_key_literals(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    if is_cfg_test_attr(&ast.attrs) {
        return;
    }
    struct CloseKeyVisitor<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }
    impl<'ast> Visit<'ast> for CloseKeyVisitor<'_> {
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

        fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
            let value = lit.value();
            if CLOSE_KEYS.contains(&value.as_str()) {
                let ln = lit.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    format!(
                        "Component handles the close key `{value}` itself ([INV:close-request-single-path]); \
                         flag the overlay `CLOSE_ON_ESCAPE` and close it in `onclose` (the runtime close request)"
                    ),
                ));
            }
        }
    }
    let mut visitor = CloseKeyVisitor { rel, raw, out };
    visitor.visit_file(ast);
}

/// Close-key literals in non-test `nve-ui` sources outside [`WIDGET_KEY_POLICY_FILES`].
pub fn check_close_request_single_path(idx: &RepoIndex) -> Vec<Violation> {
    let files = idx.rs_files_under(AUDITED_DIR);
    assert!(!files.is_empty(), "expected nve-ui sources under {AUDITED_DIR}");
    let mut violations = Vec::new();
    for rel in files {
        if is_test_or_bench_rs(&rel) || WIDGET_KEY_POLICY_FILES.contains(&rel.as_str()) {
            continue;
        }
        if let Some(parsed) = idx.parse_rust(&rel) {
            scan_close_key_literals(&rel, &parsed.raw, &parsed.ast, &mut violations);
        }
    }
    violations
}

/// App traits whose implementors report close requests.
pub const APP_TRAITS: [&str; 3] = ["NveApp", "RuntimeApp", "DesktopApp"];

/// Reports every app-trait impl in `ast` whose `dispatch_events` forwards to another
/// `.dispatch_events(..)` call but that does not define `take_close_request`.
pub fn scan_close_request_forwarding(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    struct ForwardCall(bool);
    impl<'ast> Visit<'ast> for ForwardCall {
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            self.0 |= call.method == "dispatch_events";
            visit::visit_expr_method_call(self, call);
        }
    }
    struct ImplVisitor<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }
    impl<'ast> Visit<'ast> for ImplVisitor<'_> {
        fn visit_item_impl(&mut self, imp: &'ast syn::ItemImpl) {
            let is_app = imp
                .trait_
                .as_ref()
                .and_then(|(_, path, _)| path.segments.last())
                .is_some_and(|seg| APP_TRAITS.iter().any(|t| seg.ident == t));
            if is_app {
                let fns = || {
                    imp.items.iter().filter_map(|item| match item {
                        syn::ImplItem::Fn(f) => Some(f),
                        _ => None,
                    })
                };
                let forwards = fns().filter(|f| f.sig.ident == "dispatch_events").any(|f| {
                    let mut call = ForwardCall(false);
                    call.visit_block(&f.block);
                    call.0
                });
                if forwards && !fns().any(|f| f.sig.ident == "take_close_request") {
                    let ln = imp.impl_token.span.start().line;
                    self.out.push(Violation::new(
                        self.rel,
                        ln,
                        line_at(self.raw, ln),
                        "App wrapper forwards `dispatch_events` but not `take_close_request` \
                         ([INV:close-request-single-path]); the trait default drops every close request"
                            .to_owned(),
                    ));
                }
            }
            visit::visit_item_impl(self, imp);
        }
    }
    ImplVisitor { rel, raw, out }.visit_file(ast);
}

/// App wrappers anywhere in the tracked workspace that drop close requests.
pub fn check_close_request_forwarding(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for rel in idx.tracked.iter().filter(|p| p.ends_with(".rs")) {
        if let Some(parsed) = idx.parse_rust_if_contains(rel, "fn dispatch_events") {
            scan_close_request_forwarding(rel, &parsed.raw, &parsed.ast, &mut violations);
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_app_wrappers_that_drop_close_requests() {
        let src = r#"
            impl NveApp for Dropping {
                fn dispatch_events(&mut self, e: ValidatedEvents<'_>) -> bool { self.surface.dispatch_events(e) }
            }
            impl nve_runtime::RuntimeApp for Forwarding {
                fn dispatch_events(&mut self, e: ValidatedEvents<'_>) -> bool { self.app.dispatch_events(e) }
                fn take_close_request(&mut self) -> bool { self.app.take_close_request() }
            }
            impl DesktopApp for Leaf {
                fn dispatch_events(&mut self, e: ValidatedEvents<'_>) -> bool { self.count += e.len(); true }
            }
            impl Other for NotAnApp {
                fn dispatch_events(&mut self, e: ValidatedEvents<'_>) -> bool { self.inner.dispatch_events(e) }
            }
        "#;
        let ast = syn::parse_file(src).expect("parse");
        let mut out = Vec::new();
        scan_close_request_forwarding("fake.rs", src, &ast, &mut out);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].snippet.contains("Dropping"), "{out:?}");
    }

    fn scan(src: &str) -> Vec<Violation> {
        let ast = syn::parse_file(src).expect("parse");
        let mut out = Vec::new();
        scan_close_key_literals("fake.rs", src, &ast, &mut out);
        out
    }

    #[test]
    fn flags_component_close_key_handlers_and_skips_tests_and_other_keys() {
        let bad = scan(
            r#"
            fn Dialog() {
                let on_key = |key: &str| match key {
                    "Escape" | "Esc" => close(),
                    "GoBack" => close(),
                    "Tab" | "Enter" => {}
                    _ => {}
                };
            }
            #[cfg(test)]
            mod tests { fn t() { let _ = "Escape"; } }
            "#,
        );
        assert_eq!(bad.len(), 2, "`Esc` is no close key: {bad:?}");
        assert!(bad.iter().all(|v| v.reason.contains("[INV:close-request-single-path]")));
        assert!(scan(r#"fn f() { let _ = ("Tab", "Escaped", "esc"); }"#).is_empty());
    }
}
