//! Active hot-path allocation/UTF-8 guards and repo-wide FNV-1a ban (code + text/docs/scripts).

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{ExprCall, ExprMacro, ExprMethodCall, ImplItemFn, ItemFn, ItemMod, Macro};

use crate::{
    is_binary_ext, is_cfg_test_attr, is_self_invariant_file, line_at,
    RepoIndex, Violation, DOC_EXCLUDES,
};

/// Real existing hot-path production files always scanned today (plus `packages/core/store/src`).
/// Every listed file MUST exist so this scanner can never silently no-op.
pub const EXISTING_HOT_PATH_FILES: &[&str] = &[
    "packages/core/layout/src/engine.rs",
    "packages/core/layout/src/measure.rs",
    "packages/core/wire-core/src/frame.rs",
    "packages/core/store/src/store/mod.rs",
    "packages/core/store/src/tx/mod.rs",
    "packages/core/store/src/span_pool.rs",
    "packages/core/layout/src/taffy_store/mod.rs",
];

fn is_allowlisted_cold_fn(rel: &str, name: &str) -> bool {
    ((rel == "packages/core/store/src/store/mod.rs"
        || rel == "packages/core/layout/src/taffy_store/mod.rs")
        && name == "new")
        || (rel == "packages/core/store/src/span_pool.rs" && name == "try_str")
        || (rel == "packages/core/wire-core/src/frame.rs" && name == "to_owned")
}

/// Scans all `EXISTING_HOT_PATH_FILES` plus hot modules in `packages/core/store/src/` for banned
/// hot-path UTF-8 re-validation (`from_utf8(`) and heap allocations/sorting.
pub fn check_hot_path_perf_and_utf8(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;

    for &candidate in EXISTING_HOT_PATH_FILES {
        let parsed = idx.parse_rust(candidate).unwrap_or_else(|| {
            #[expect(clippy::panic, reason = "hot-path inventory guard must fail loudly if file moved")]
            {
                panic!(
                    "Expected hot-path file `{candidate}` to exist — update EXISTING_HOT_PATH_FILES if moved"
                );
            }
        });
        scanned += 1;
        scan_hot_path_ast(candidate, &parsed.raw, &parsed.ast, true, &mut violations);
    }

    for rel in idx.rs_files_under("packages/core/store/src") {
        if idx.is_test_tooling(&rel) || EXISTING_HOT_PATH_FILES.contains(&rel.as_str()) {
            continue;
        }
        let Some(parsed) = idx.parse_rust(&rel) else {
            continue;
        };
        scanned += 1;
        let is_hot = rel.contains("row_writer")
            || rel.contains("transaction")
            || rel.contains("str_arena")
            || rel.contains("string_arena")
            || rel.contains("span_pool")
            || rel.contains("dirty");
        scan_hot_path_ast(&rel, &parsed.raw, &parsed.ast, is_hot, &mut violations);
    }

    assert!(
        scanned >= EXISTING_HOT_PATH_FILES.len(),
        "hot_path_perf_and_utf8_guards must scan real files"
    );
    violations
}

/// AST-based hot-path scanner skipping `#![cfg(test)]`, `#[cfg(test)]`, and cold helper functions
/// (`fn new`, `fn try_str`, `fn to_owned`).
pub fn scan_hot_path_ast(
    rel: &str,
    raw: &str,
    ast: &syn::File,
    is_hot_file: bool,
    out: &mut Vec<Violation>,
) {
    if is_cfg_test_attr(&ast.attrs) {
        return;
    }
    let check_utf8 = (rel.starts_with("packages/core/store/src/")
        && !rel.contains("wire")
        && !rel.contains("ingress"))
        || is_hot_file;
    if !check_utf8 && !is_hot_file {
        return;
    }

    struct HotScan<'a> {
        rel: &'a str,
        raw: &'a str,
        check_utf8: bool,
        is_hot_file: bool,
        out: &'a mut Vec<Violation>,
    }

    impl HotScan<'_> {
        fn push(&mut self, line: usize, reason: impl Into<String>) {
            self.out.push(Violation::at(self.rel, self.raw, line, reason));
        }

        fn check_macro(&mut self, mac: &Macro) {
            let Some(last) = mac.path.segments.last() else {
                return;
            };
            let name = last.ident.to_string();
            if name.starts_with("debug_assert") {
                return;
            }
            if self.is_hot_file {
                let ln = last.ident.span().start().line;
                match name.as_str() {
                    "format" => self.push(ln, "Hot-path ban `format!(`: allocates String on hot path"),
                    "vec" => self.push(
                        ln,
                        "Hot-path ban `vec![`: heap allocation on hot path; reuse arena/scratch buffer",
                    ),
                    _ => {}
                }
            }
            if let Ok(args) = mac.parse_body_with(
                syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated,
            ) {
                for expr in &args {
                    self.visit_expr(expr);
                }
            }
        }
    }

    impl<'ast> Visit<'ast> for HotScan<'_> {
        fn visit_item_mod(&mut self, node: &'ast ItemMod) {
            if !is_cfg_test_attr(&node.attrs) {
                visit::visit_item_mod(self, node);
            }
        }

        fn visit_item_fn(&mut self, node: &'ast ItemFn) {
            if is_cfg_test_attr(&node.attrs)
                || is_allowlisted_cold_fn(self.rel, &node.sig.ident.to_string())
            {
                return;
            }
            visit::visit_item_fn(self, node);
        }

        fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
            if is_cfg_test_attr(&node.attrs)
                || is_allowlisted_cold_fn(self.rel, &node.sig.ident.to_string())
            {
                return;
            }
            visit::visit_impl_item_fn(self, node);
        }

        fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
            if !is_cfg_test_attr(&node.attrs) {
                visit::visit_item_impl(self, node);
            }
        }

        fn visit_expr_macro(&mut self, node: &'ast ExprMacro) {
            self.check_macro(&node.mac);
        }

        fn visit_stmt_macro(&mut self, node: &'ast syn::StmtMacro) {
            self.check_macro(&node.mac);
        }

        fn visit_expr_call(&mut self, node: &'ast ExprCall) {
            if let syn::Expr::Path(ep) = &*node.func {
                let segs: Vec<String> = ep.path.segments.iter().map(|s| s.ident.to_string()).collect();
                let last = segs.last().map(String::as_str);
                let prev = segs.len().checked_sub(2).map(|i| segs[i].as_str());
                let ln = ep.span().start().line;
                if self.check_utf8 && last == Some("from_utf8") {
                    self.push(
                        ln,
                        "`from_utf8` is banned in hot read/commit/layout paths; seal UTF-8 at ingress and use `from_utf8_unchecked` on reads",
                    );
                }
                if self.is_hot_file && prev == Some("String") && last == Some("new") {
                    self.push(
                        ln,
                        "Hot-path ban `String::new()`: heap String allocation on hot path",
                    );
                }
            }
            visit::visit_expr_call(self, node);
        }

        fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
            if self.is_hot_file {
                let name = node.method.to_string();
                let ln = node.method.span().start().line;
                match name.as_str() {
                    "to_ascii_lowercase" => self.push(
                        ln,
                        "Hot-path ban `.to_ascii_lowercase()`: allocates String on hot path; use `eq_ignore_ascii_case`",
                    ),
                    "to_vec" => self.push(ln, "Hot-path ban `.to_vec()`: heap clone on hot path"),
                    "to_string" => {
                        self.push(ln, "Hot-path ban `.to_string()`: heap String allocation on hot path")
                    }
                    "sort_unstable" => self.push(
                        ln,
                        "Hot-path ban `.sort_unstable(`: sorting dirty list on hot path; use bitset/generation stamp",
                    ),
                    "dedup" => self.push(
                        ln,
                        "Hot-path ban `.dedup(`: deduping dirty list on hot path; use bitset/generation stamp",
                    ),
                    _ => {}
                }
            }
            visit::visit_expr_method_call(self, node);
        }
    }

    HotScan {
        rel,
        raw,
        check_utf8,
        is_hot_file,
        out,
    }
    .visit_file(ast);
}

/// Scans every git-tracked non-binary text file (code, `.md`/`.mdx` docs, scripts, configs) for
/// FNV-1a identifiers (`fnv1a`, `fnv-1a`, `FnvHashMap`, `FnvHasher`) and offset/prime constants.
pub fn check_zero_fnv1a_repo_wide(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;

    for rel in &idx.tracked {
        if is_binary_ext(rel)
            || rel == "Cargo.lock"
            || rel == "AGENTS.md"
            || DOC_EXCLUDES.contains(&rel.as_str())
            || is_self_invariant_file(rel)
        {
            continue;
        }
        let Some(content) = idx.read_text_arc(rel) else {
            continue;
        };
        scanned += 1;
        let hits = crate::source::memo::memo_file_scan("zero_fnv1a_repo_wide", rel, &content, |r, text| {
            let mut out = Vec::new();
            for (line_idx, line) in text.lines().enumerate() {
                if line_has_fnv1a(line) {
                    out.push(Violation::new(
                        r,
                        line_idx + 1,
                        line,
                        "FNV-1a is banned; standardize on `const fn xxh64` (`nativeview-hash` / `nativeview-abi`)",
                    ));
                }
            }
            out
        });
        violations.extend(hits.iter().cloned());
    }
    assert!(scanned > 0, "zero_fnv1a_repo_wide must scan > 0 files");
    violations
}

pub fn line_has_fnv1a(line: &str) -> bool {
    const NEEDLES: &[&str] = &[
        "fnv1a",
        "fnv-1a",
        "fnvhashmap",
        "fnvhasher",
        "cbf29ce484222325",
        "00000100000001b3",
        "0x100000001b3",
        "811c9dc5",
        "01000193",
        "14695981039346656037",
        "1099511628211",
        "2166136261",
        "16777619",
    ];
    let compact: Vec<u8> = line
        .bytes()
        .filter(|&b| b != b'_')
        .map(|b| b.to_ascii_lowercase())
        .collect();
    NEEDLES
        .iter()
        .any(|needle| compact.windows(needle.len()).any(|w| w == needle.as_bytes()))
}

fn is_per_node_downcast_scope(rel: &str) -> bool {
    rel.starts_with("packages/backends/")
        || rel.starts_with("packages/core/abi/")
        || rel.starts_with("packages/core/tables/")
        || rel.starts_with("packages/core/layout/")
        || rel.starts_with("packages/core/runtime/")
        || matches!(
            rel,
            "packages/core/store/src/store/mod.rs"
                | "packages/core/store/src/tx/mod.rs"
                | "packages/core/store/src/table.rs"
                | "packages/core/store/src/commit.rs"
                | "packages/core/store/src/view.rs"
                | "packages/core/store/src/span_pool.rs"
        )
}

/// Scans production Rust files in per-node hot scopes (`backends/**`, `core/{abi,tables,layout}`,
/// and hot store files) for banned `Any::downcast_ref` / `.downcast_ref`.
pub fn check_zero_per_node_downcast_ref(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    for rel in idx.rs_files_under("packages") {
        if idx.is_test_tooling(&rel)
            || is_self_invariant_file(&rel)
            || !is_per_node_downcast_scope(&rel)
        {
            continue;
        }
        let Some(raw) = idx.read_text_arc(&rel) else {
            continue;
        };
        scanned += 1;
        if !raw.contains("downcast_ref") {
            continue;
        }
        let hits = crate::source::memo::memo_file_scan("zero_per_node_downcast_ref", &rel, &raw, |r, text| {
            let ast = syn::parse_file(text)
                .map_err(|e| format!("{r}:{}:{}: {e}", e.span().start().line, e.span().start().column))
                .expect("workspace Rust file must parse with syn");
            let mut out = Vec::new();
            scan_downcast_ref_ast(r, text, &ast, &mut out);
            out
        });
        violations.extend(hits.iter().cloned());
    }
    assert!(
        scanned > 0,
        "zero_per_node_downcast_ref must scan > 0 files in per-node scope"
    );
    violations
}

/// AST visitor catching `.downcast_ref(...)`, `.downcast_ref::<T>(...)`, and `Any::downcast_ref(...)`
/// while skipping `#![cfg(test)]` and `#[cfg(test)]` items.
pub fn scan_downcast_ref_ast(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    if is_cfg_test_attr(&ast.attrs) {
        return;
    }
    struct DowncastScan<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }
    impl<'ast> Visit<'ast> for DowncastScan<'_> {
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
        fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
            if node.method == "downcast_ref" {
                let ln = node.method.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    "Per-node `Any::downcast_ref` is banned; use typed tables/handles",
                ));
            }
            visit::visit_expr_method_call(self, node);
        }
        fn visit_expr_call(&mut self, node: &'ast ExprCall) {
            if let syn::Expr::Path(ep) = &*node.func
                && ep
                    .path
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "downcast_ref")
            {
                let ln = ep.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    "Per-node `Any::downcast_ref` is banned; use typed tables/handles",
                ));
            }
            visit::visit_expr_call(self, node);
        }
    }
    DowncastScan { rel, raw, out }.visit_file(ast);
}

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
    super::component_dispatch::check_non_rust_backend_component_dispatch(idx, &mut violations);
    violations
}

fn contains_ascii_ci(haystack: &str, needle: &[u8]) -> bool {
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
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
        || ((contains_ascii_ci(name, b"table") || contains_ascii_ci(name, b"plugin"))
            && contains_ascii_ci(name, b"registry"))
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
                let ln = node.for_token.span.start().line;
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
