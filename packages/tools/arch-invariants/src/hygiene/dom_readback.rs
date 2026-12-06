//! `[INV:web-no-dom-readback]`: the web backend's live DOM sync never reads DOM state back.
//!
//! The backend owns the elements it mounts; what it last wrote is recorded in its `DomShadow`,
//! so comparing before a write needs no DOM getter (each read is a JS call plus a JS -> wasm
//! string copy). The sync files below may call no DOM getter outside the functions in
//! [`ALLOWED_READS`]. Hydration (`hydrate/`) adopts SSR markup by reading it once; focus, scroll
//! and event code read browser-owned state; neither is in scope.

use syn::visit::{self, Visit};
use syn::{ExprMethodCall, ImplItemFn, ItemFn, ItemMod};

use crate::{is_cfg_test_attr, line_at, RepoIndex, Violation};

/// The live sync: commit orchestration, per-element attribute / text / ARIA writes, the plugin
/// commit context and the shadow itself.
pub const SYNC_FILES: &[&str] = &[
    "packages/backends/web/src/aria.rs",
    "packages/backends/web/src/table/ctx.rs",
    "packages/backends/web/src/table/shadow.rs",
    "packages/backends/web/src/wasm/anchors.rs",
    "packages/backends/web/src/wasm/dom.rs",
    "packages/backends/web/src/wasm/element.rs",
    "packages/backends/web/src/wasm/inline.rs",
];

/// `(file, function, why)`: reads outside the per-frame sync.
pub const ALLOWED_READS: &[(&str, &str, &str)] = &[(
    "packages/backends/web/src/wasm/dom.rs",
    "attach_into",
    "reads the host-authored surface scope attribute once at mount, before any sync",
)];

/// DOM getters by `(method, argument count)`; the count tells them from same-named Rust methods
/// (`slot_data.inner_html(node)`, `sys.tag_name(store, node)`).
pub const DOM_READS: &[(&str, usize)] = &[
    ("get_attribute", 1),
    ("get_attribute_ns", 2),
    ("get_attribute_names", 0),
    ("has_attribute", 1),
    ("has_attribute_ns", 2),
    ("has_attributes", 0),
    ("text_content", 0),
    ("node_value", 0),
    ("data", 0),
    ("whole_text", 0),
    ("tag_name", 0),
    ("local_name", 0),
    ("class_name", 0),
    ("class_list", 0),
    ("inner_html", 0),
    ("outer_html", 0),
    ("inner_text", 0),
    ("get_property_value", 1),
    ("css_text", 0),
];

/// Every DOM getter call in `ast` outside `#[cfg(test)]` items and `allowed` functions.
pub fn scan_dom_readback(rel: &str, raw: &str, ast: &syn::File, allowed: &[&str], out: &mut Vec<Violation>) {
    struct Scan<'a> {
        rel: &'a str,
        raw: &'a str,
        allowed: &'a [&'a str],
        out: &'a mut Vec<Violation>,
    }

    impl Scan<'_> {
        fn skip(&self, attrs: &[syn::Attribute], name: &syn::Ident) -> bool {
            is_cfg_test_attr(attrs) || self.allowed.iter().any(|a| name == a)
        }
    }

    impl<'ast> Visit<'ast> for Scan<'_> {
        fn visit_item_mod(&mut self, node: &'ast ItemMod) {
            if !is_cfg_test_attr(&node.attrs) {
                visit::visit_item_mod(self, node);
            }
        }

        fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
            if !is_cfg_test_attr(&node.attrs) {
                visit::visit_item_impl(self, node);
            }
        }

        fn visit_item_fn(&mut self, node: &'ast ItemFn) {
            if !self.skip(&node.attrs, &node.sig.ident) {
                visit::visit_item_fn(self, node);
            }
        }

        fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
            if !self.skip(&node.attrs, &node.sig.ident) {
                visit::visit_impl_item_fn(self, node);
            }
        }

        fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
            let name = node.method.to_string();
            if DOM_READS.iter().any(|&(m, argc)| m == name && argc == node.args.len()) {
                let line = node.method.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    line,
                    line_at(self.raw, line),
                    format!("DOM read-back `.{name}()` in the live sync: compare against the `DomShadow` record of the backend's own writes instead ([INV:web-no-dom-readback])"),
                ));
            }
            visit::visit_expr_method_call(self, node);
        }
    }

    Scan { rel, raw, allowed, out }.visit_file(ast);
}

pub fn check_web_no_dom_readback(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    for &rel in SYNC_FILES {
        let Some(raw) = idx.read_text(rel) else {
            out.push(Violation::new(rel, 0, "", "sync file missing: update SYNC_FILES"));
            continue;
        };
        let ast = match syn::parse_file(&raw) {
            Ok(ast) => ast,
            Err(e) => {
                out.push(Violation::new(rel, 0, "", format!("unparseable: {e}")));
                continue;
            }
        };
        let allowed: Vec<&str> = ALLOWED_READS.iter().filter(|(f, ..)| *f == rel).map(|&(_, func, _)| func).collect();
        scan_dom_readback(rel, &raw, &ast, &allowed, &mut out);
    }
    out
}
