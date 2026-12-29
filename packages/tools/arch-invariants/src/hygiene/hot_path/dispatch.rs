//! `[INV:zero-overhead-component-dispatch]` AST scanner for Rust backends and host shells.

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{ExprMethodCall, ImplItemFn, ItemFn, ItemMod};

use crate::{RepoIndex, Violation, is_cfg_test_attr, is_self_invariant_file, line_at};

/// Scans production Rust files in `packages/backends/*` and `hosts/*` for linear plugin registry
/// scans (`registry.iter().{any,find,filter,position,for_each}(...)`, `for ... in registry.iter()`
/// probing `has_slot`/`slot()`) and `(NodeId, TableSlot)` hash/tree maps or sets
/// (`[INV:zero-overhead-component-dispatch]`).
pub fn check_zero_overhead_component_dispatch(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    for root in ["packages/backends", "hosts"] {
        for rel in idx.rs_files_under(root) {
            if idx.is_test_tooling(&rel) || is_self_invariant_file(&rel) {
                continue;
            }
            let Some(raw) = idx.read_text_arc(&rel) else {
                continue;
            };
            scanned += 1;
            let hits = crate::source::memo::memo_file_scan(
                "zero_overhead_component_dispatch",
                &rel,
                &raw,
                |r, text| {
                    let ast = syn::parse_file(text)
                        .map_err(|e| format!("{r}:{}:{}: {e}", e.span().start().line, e.span().start().column))
                        .expect("workspace Rust file must parse with syn");
                    let mut local = Vec::new();
                    scan_zero_overhead_component_dispatch_ast(r, text, &ast, &mut local);
                    local
                },
            );
            violations.extend(hits.iter().cloned());
        }
    }
    assert!(
        scanned > 0,
        "zero_overhead_component_dispatch must scan > 0 files under packages/backends/ and hosts/"
    );
    crate::hygiene::component_dispatch::check_non_rust_backend_component_dispatch(idx, &mut violations);
    violations
}

fn is_plugin_registry_ident(name: &str) -> bool {
    const EXACT: &[&str] = &[
        "plugins",
        "systems",
        "registry",
        "table_registry",
        "plugin_registry",
        "skia_registry",
        "web_registry",
        "table_systems",
        "plugin_systems",
    ];
    EXACT.iter().any(|&kw| name.eq_ignore_ascii_case(kw))
        || ((nativeview_abi::contains_ignore_ascii_case(name, "table")
            || nativeview_abi::contains_ignore_ascii_case(name, "plugin"))
            && nativeview_abi::contains_ignore_ascii_case(name, "registry"))
}

fn expr_mentions_plugin_registry(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Path(ep) => ep.path.segments.iter().any(|s| is_plugin_registry_ident(&s.ident.to_string())),
        syn::Expr::Field(ef) => {
            if let syn::Member::Named(id) = &ef.member
                && is_plugin_registry_ident(&id.to_string())
            {
                return true;
            }
            expr_mentions_plugin_registry(&ef.base)
        }
        syn::Expr::MethodCall(mc) => {
            is_plugin_registry_ident(&mc.method.to_string()) || expr_mentions_plugin_registry(&mc.receiver)
        }
        syn::Expr::Reference(r) => expr_mentions_plugin_registry(&r.expr),
        syn::Expr::Paren(p) => expr_mentions_plugin_registry(&p.expr),
        _ => false,
    }
}

fn block_calls_slot_probe(block: &syn::Block) -> bool {
    struct SlotProbeScan(bool);
    impl<'ast> Visit<'ast> for SlotProbeScan {
        fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
            if self.0 {
                return;
            }
            if node.method == "has_slot" || (node.method == "slot" && node.args.is_empty()) {
                self.0 = true;
                return;
            }
            visit::visit_expr_method_call(self, node);
        }
    }
    let mut scan = SlotProbeScan(false);
    scan.visit_block(block);
    scan.0
}

fn is_node_slot_tuple(ty: &syn::Type) -> bool {
    let syn::Type::Tuple(tup) = ty else {
        return false;
    };
    if tup.elems.len() != 2 {
        return false;
    }
    let last_ident = |t: &syn::Type| -> Option<String> {
        let syn::Type::Path(tp) = t else { return None };
        tp.path.segments.last().map(|s| s.ident.to_string())
    };
    matches!(
        (last_ident(&tup.elems[0]).as_deref(), last_ident(&tup.elems[1]).as_deref()),
        (Some("NodeId"), Some("TableSlot")) | (Some("TableSlot"), Some("NodeId"))
    )
}

/// AST visitor enforcing `[INV:zero-overhead-component-dispatch]` in backend & host production code.
pub fn scan_zero_overhead_component_dispatch_ast(
    rel: &str,
    raw: &str,
    ast: &syn::File,
    out: &mut Vec<Violation>,
) {
    if is_cfg_test_attr(&ast.attrs) {
        return;
    }
    struct DispatchScan<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }
    impl<'ast> Visit<'ast> for DispatchScan<'_> {
        fn visit_item_mod(&mut self, node: &'ast ItemMod) {
            if !is_cfg_test_attr(&node.attrs) {
                visit::visit_item_mod(self, node);
            }
        }
        fn visit_item_fn(&mut self, node: &'ast ItemFn) {
            if !is_cfg_test_attr(&node.attrs) {
                visit::visit_item_fn(self, node);
            }
        }
        fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
            if !is_cfg_test_attr(&node.attrs) {
                visit::visit_impl_item_fn(self, node);
            }
        }
        fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
            if !is_cfg_test_attr(&node.attrs) {
                visit::visit_item_impl(self, node);
            }
        }
        fn visit_expr_for_loop(&mut self, node: &'ast syn::ExprForLoop) {
            if let syn::Expr::MethodCall(mc) = &*node.expr
                && mc.method == "iter"
                && expr_mentions_plugin_registry(&mc.receiver)
                && block_calls_slot_probe(&node.body)
            {
                let ln = node.for_token.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    "Linear `for ... in registry.iter()` loop probing `has_slot`/`slot()` is banned ([INV:zero-overhead-component-dispatch]); use precomputed u128 bitmasks + slot indexing",
                ));
            }
            visit::visit_expr_for_loop(self, node);
        }
        fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
            let method = node.method.to_string();
            if matches!(method.as_str(), "any" | "find" | "filter" | "position" | "for_each")
                && let syn::Expr::MethodCall(inner) = &*node.receiver
                && inner.method == "iter"
                && expr_mentions_plugin_registry(&inner.receiver)
            {
                let ln = node.method.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    format!(
                        "Linear `registry.iter().{method}(...)` scan is banned ([INV:zero-overhead-component-dispatch]); use precomputed u128 bitmasks + slot indexing"
                    ),
                ));
            }
            visit::visit_expr_method_call(self, node);
        }
        fn visit_type_path(&mut self, node: &'ast syn::TypePath) {
            if let Some(seg) = node.path.segments.last()
                && matches!(
                    seg.ident.to_string().as_str(),
                    "HashMap" | "BTreeMap" | "FxHashMap" | "HashSet" | "BTreeSet" | "FxHashSet"
                )
                && let syn::PathArguments::AngleBracketed(ab) = &seg.arguments
                && let Some(syn::GenericArgument::Type(first_ty)) = ab.args.first()
                && is_node_slot_tuple(first_ty)
            {
                let ln = seg.ident.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    format!(
                        "`{}<(NodeId, TableSlot), ...>` is banned ([INV:zero-overhead-component-dispatch]); use dense `NodeIndex`/slot-indexed storage or `u128` bitmasks",
                        seg.ident
                    ),
                ));
            }
            visit::visit_type_path(self, node);
        }
    }
    DispatchScan { rel, raw, out }.visit_file(ast);
}
