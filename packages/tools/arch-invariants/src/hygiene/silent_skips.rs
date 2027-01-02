//! [INV:no-silent-test-skips]: Rust tests must never skip silently via raw
//! `eprintln!("SKIP|skipping|skipped|...")` (or `println!`, including `std::eprintln!`), which
//! `cargo nextest` hides on passing tests. Route every conditional test skip through
//! `nativeview_test_support::skip` (or `nativeview_test_support::skip_required_in_ci`) so
//! `NV_REQUIRE_<TOOL>` / `CI` are enforced and skipped tests are recorded in `NV_SKIP_REPORT` for
//! the verification gate summary.

use proc_macro2::TokenTree;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{Expr, ItemFn, Macro, Stmt};

use crate::source_files::{line_in_ranges, rust_cfg_test_ranges};
use crate::{RepoIndex, Violation, is_self_invariant_file};

/// Canonical implementation of `nativeview_test_support::skip` (exempt from the raw-print ban).
const CANONICAL_SKIP_HELPER: &str = "packages/tools/test-support/src/skip.rs";

pub fn check_no_silent_test_skips(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for rel in &idx.tracked {
        if !rel.ends_with(".rs")
            || is_self_invariant_file(rel)
            || rel == CANONICAL_SKIP_HELPER
            || rel.starts_with(crate::CODEGEN_FIXTURES_DIR)
        {
            continue;
        }
        let whole_file_is_test = is_rust_test_file(rel);
        let Some(content) = idx.read_text(rel) else {
            continue;
        };
        if !content.contains("eprintln!") && !content.contains("println!") {
            continue;
        }
        let cfg_test_ranges = if whole_file_is_test {
            Vec::new()
        } else {
            let ranges = rust_cfg_test_ranges(rel, &content);
            if ranges.is_empty()
                && !content.contains("#[test]")
                && !content.contains("::test]")
                && !content.contains("::test(")
            {
                continue;
            }
            ranges
        };
        scan_rust_source_for_silent_skips(
            rel,
            &content,
            whole_file_is_test,
            &cfg_test_ranges,
            &mut violations,
        );
    }
    violations
}

fn is_rust_test_file(rel: &str) -> bool {
    rel.contains("/tests/")
        || rel.ends_with("/tests.rs")
        || rel.ends_with("_tests.rs")
        || rel.ends_with("_test.rs")
}

fn has_test_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "test")
    })
}

fn is_print_macro(mac: &Macro) -> bool {
    let mut segs = mac.path.segments.iter().map(|s| s.ident.to_string());
    let first = segs.next();
    let second = segs.next();
    let third = segs.next();
    matches!(
        (first.as_deref(), second.as_deref(), third),
        (Some("eprintln" | "println"), None, None)
            | (Some("std"), Some("eprintln" | "println"), None)
    )
}

fn stmt_macro(stmt: &Stmt) -> Option<&Macro> {
    match stmt {
        Stmt::Macro(m) => Some(&m.mac),
        Stmt::Expr(Expr::Macro(m), _) => Some(&m.mac),
        _ => None,
    }
}

/// `expr` without the parentheses and invisible groups around it.
pub(crate) fn peel_parens(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(p) => expr = &p.expr,
            Expr::Group(g) => expr = &g.expr,
            _ => return expr,
        }
    }
}

fn stmt_preserves_tail_return(stmt: &Stmt) -> bool {
    matches!(
        stmt,
        Stmt::Expr(Expr::If(_) | Expr::Match(_) | Expr::Block(_), _)
    )
}

fn is_early_exit_stmt(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Expr(Expr::Return(_) | Expr::Continue(_) | Expr::Break(_), _) => true,
        Stmt::Expr(Expr::Path(p), None) => p.path.is_ident("None"),
        Stmt::Expr(Expr::Lit(syn::ExprLit { lit: syn::Lit::Bool(_), .. }), None) => true,
        Stmt::Expr(Expr::Tuple(t), None) => t.elems.is_empty(),
        Stmt::Expr(Expr::Call(c), None) => {
            if let Expr::Path(p) = &*c.func {
                p.path.is_ident("Ok") || p.path.is_ident("Err")
            } else {
                false
            }
        }
        _ => false,
    }
}

/// True when `stmts[idx]` sits in an early-return / skip branch rather than a diagnostic print
/// preceding normal test assertions (e.g. `if verbose { println!("skipping unchanged rows"); } assert_eq!(...);`).
fn is_skip_exit_context(stmts: &[Stmt], idx: usize, block_is_tail_return: bool) -> bool {
    let rest = &stmts[idx + 1..];
    if rest.is_empty() {
        return block_is_tail_return;
    }
    // Check whether the remaining statements in this block conclude via early return / continue /
    // break or a skip sentinel value (`false` / `None` / `()`), without running assertions first.
    for (offset, st) in rest.iter().enumerate() {
        if let Some(m) = stmt_macro(st)
            && m.path
                .segments
                .last()
                .is_some_and(|s| s.ident.to_string().starts_with("assert"))
        {
            return false;
        }
        if is_early_exit_stmt(st) {
            return offset == rest.len() - 1
                || matches!(st, Stmt::Expr(Expr::Return(_) | Expr::Continue(_) | Expr::Break(_), _));
        }
    }
    false
}

fn scan_rust_source_for_silent_skips(
    rel: &str,
    src: &str,
    whole_file_is_test: bool,
    cfg_test_ranges: &[(usize, usize)],
    out: &mut Vec<Violation>,
) {
    let Ok(ast) = syn::parse_file(src) else {
        return;
    };
    let mut visitor = SilentSkipVisitor {
        rel,
        src,
        whole_file_is_test,
        cfg_test_ranges,
        in_test_fn: false,
        tail_return: false,
        out,
    };
    visitor.visit_file(&ast);
}

struct SilentSkipVisitor<'a> {
    rel: &'a str,
    src: &'a str,
    whole_file_is_test: bool,
    cfg_test_ranges: &'a [(usize, usize)],
    in_test_fn: bool,
    tail_return: bool,
    out: &'a mut Vec<Violation>,
}

impl SilentSkipVisitor<'_> {
    fn in_test_scope(&self, line: usize) -> bool {
        self.whole_file_is_test || self.in_test_fn || line_in_ranges(line, self.cfg_test_ranges)
    }

    fn report_if_silent_skip(&mut self, mac: &Macro) {
        if !is_print_macro(mac) {
            return;
        }
        let line = mac.span().start().line;
        if !self.in_test_scope(line) {
            return;
        }
        if let Some(first_lit) = first_string_literal(mac.tokens.clone())
            && is_silent_skip_message(&first_lit)
        {
            self.out.push(Violation::at(
                self.rel,
                self.src,
                line,
                "Silent test skip via raw print macro is forbidden; call `nativeview_test_support::skip(tool_env, reason)` (or `skip_required_in_ci`) instead ([INV:no-silent-test-skips])",
            ));
        }
    }
}

impl<'ast> Visit<'ast> for SilentSkipVisitor<'_> {
    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        let prev_in_test = self.in_test_fn;
        let prev_tail = self.tail_return;
        if has_test_attr(&node.attrs) {
            self.in_test_fn = true;
        }
        self.tail_return = true;
        self.visit_block(&node.block);
        self.tail_return = prev_tail;
        self.in_test_fn = prev_in_test;
    }

    fn visit_expr_return(&mut self, node: &'ast syn::ExprReturn) {
        if let Some(expr) = &node.expr {
            if let Expr::Macro(m) = peel_parens(expr) {
                self.report_if_silent_skip(&m.mac);
            }
            let prev_tail = self.tail_return;
            self.tail_return = true;
            syn::visit::visit_expr(self, expr);
            self.tail_return = prev_tail;
        }
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        let parent_tail = self.tail_return;
        if let Some((_, guard)) = &arm.guard {
            self.tail_return = false;
            syn::visit::visit_expr(self, guard);
        }
        self.tail_return = parent_tail;
        if parent_tail
            && let Expr::Macro(m) = peel_parens(&arm.body)
        {
            self.report_if_silent_skip(&m.mac);
        }
        syn::visit::visit_expr(self, &arm.body);
        self.tail_return = parent_tail;
    }

    fn visit_expr_if(&mut self, node: &'ast syn::ExprIf) {
        let parent_tail = self.tail_return;
        self.tail_return = false;
        syn::visit::visit_expr(self, &node.cond);
        self.tail_return = parent_tail;
        self.visit_block(&node.then_branch);
        if let Some((_, else_branch)) = &node.else_branch {
            self.tail_return = parent_tail;
            syn::visit::visit_expr(self, else_branch);
        }
        self.tail_return = parent_tail;
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        let block_is_tail = self.tail_return;
        let len = block.stmts.len();
        for (idx, stmt) in block.stmts.iter().enumerate() {
            if let Some(mac) = stmt_macro(stmt)
                && is_skip_exit_context(&block.stmts, idx, block_is_tail)
            {
                self.report_if_silent_skip(mac);
                continue;
            }
            self.tail_return =
                block_is_tail && (idx + 1 == len) && stmt_preserves_tail_return(stmt);
            syn::visit::visit_stmt(self, stmt);
        }
        self.tail_return = block_is_tail;
    }
}

fn first_string_literal(tokens: proc_macro2::TokenStream) -> Option<String> {
    let first = tokens.into_iter().next()?;
    let TokenTree::Literal(lit) = first else {
        return None;
    };
    let parsed: syn::LitStr = syn::parse2(TokenTree::Literal(lit).into()).ok()?;
    Some(parsed.value())
}

pub fn is_silent_skip_message(msg: &str) -> bool {
    let trimmed = msg.trim();
    let stripped = trimmed.strip_prefix('[').unwrap_or(trimmed);
    let starts_with_skip = stripped.len() >= 4
        && stripped.as_bytes()[..4].eq_ignore_ascii_case(b"skip")
        && stripped
            .as_bytes()
            .get(4)
            .is_none_or(|b| matches!(b.to_ascii_lowercase(), b':' | b'(' | b' ' | b']' | b'p'));
    let no_punct = trimmed.trim_end_matches(['.', '!', ';', ')']);
    let ends_with_skipped = no_punct.len() >= 7
        && no_punct.as_bytes()[no_punct.len() - 7..].eq_ignore_ascii_case(b"skipped")
        && (no_punct.len() == 7 || !no_punct.as_bytes()[no_punct.len() - 8].is_ascii_alphanumeric());
    let contains_skip_test_phrase =
        nativeview_abi::contains_ignore_ascii_case(trimmed, "skipping test")
            || nativeview_abi::contains_ignore_ascii_case(trimmed, "skip test")
            || nativeview_abi::contains_ignore_ascii_case(trimmed, "test skipped")
            || nativeview_abi::contains_ignore_ascii_case(trimmed, "skipped test");
    starts_with_skip || ends_with_skipped || contains_skip_test_phrase
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(rel: &str, src: &str) -> Vec<Violation> {
        let whole = is_rust_test_file(rel);
        let ranges = if whole {
            Vec::new()
        } else {
            rust_cfg_test_ranges(rel, src)
        };
        let mut out = Vec::new();
        scan_rust_source_for_silent_skips(rel, src, whole, &ranges, &mut out);
        out
    }

    #[test]
    fn flags_raw_skip_prints_in_test_files_and_cfg_test_blocks() {
        let src = r#"
#[test]
fn t1() {
    if !has("clang") { eprintln!("SKIP: clang not found"); return; }
    if !has("vk") { std::eprintln!("SKIP(foo): vulkan unavailable"); return; }
    if !has("tool") {
        eprintln!(
            "skipping multiline: tool missing"
        );
        return;
    }
    if !has("zstd") { eprintln!("skipped: zstd not installed"); return; }
    if !has("cmake") { eprintln!("cmake not on PATH; skipped"); return; }
    if !has("v6") { eprintln!("[skip] ipv6 unavailable"); return; }
    if !has("gpu") { ::std::println!("no gpu; skipping test"); return; }
    if !has("ret") { return std::eprintln!("SKIP: missing tool via return expr"); }
    if !has("paren") { return (std::eprintln!("SKIP: missing tool via paren return")); }
    if !has("blk") { return { std::eprintln!("SKIP: missing tool via block return"); }; }
}
fn helper() -> bool {
    if !has("foo") { eprintln!("SKIP: foo missing"); false } else { true }
}
"#;
        let v = scan("packages/foo/tests/bar.rs", src);
        assert_eq!(v.len(), 11, "expected 11 violations, got: {v:?}");
    }

    #[test]
    fn ignores_production_warnings_comments_and_diagnostic_prints_before_assertions() {
        let prod = r#"
fn build() {
    eprintln!("skipping optional step in CLI");
    // eprintln!("SKIP: commented out");
}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {
        let verbose = true;
        if verbose {
            println!("skipping unchanged rows");
        }
        println!("skipping unchanged rows");
        eprintln!("diagnostic value = 42");
        assert_eq!(1 + 1, 2);
        // eprintln!("SKIP: comment inside test");
    }
}
"#;
        let v = scan("packages/tools/cli/src/build/mod.rs", prod);
        assert!(v.is_empty(), "unexpected violations: {v:?}");
    }

    #[test]
    fn flags_cfg_test_and_standalone_test_fn_in_non_test_source_file() {
        let src = r#"
fn prod() {}
#[test]
fn standalone_bad() {
    if true {
        std::eprintln!("skipping test: missing fixture");
        return;
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn bad() {
        if true {
            eprintln!("skipping: missing env var");
            return;
        }
    }
}
"#;
        let v = scan("packages/foo/src/lib.rs", src);
        assert_eq!(v.len(), 2, "expected 2 violations, got: {v:?}");
    }

    #[test]
    fn flags_bare_match_arm_skip_and_ignores_if_cond_and_match_guard() {
        let src = r#"
#[tokio::test(flavor = "multi_thread")]
async fn bare_match_and_punct() {
    match probe() {
        None => eprintln!("tool missing; skipped."),
        Some(v) if { eprintln!("SKIP: guard log"); v > 0 } => {
            if { eprintln!("SKIP: cond log"); v > 1 } {
                assert_eq!(v, 2);
            }
        }
        _ => {}
    }
}
"#;
        let v = scan("packages/foo/src/lib.rs", src);
        assert_eq!(v.len(), 1, "expected only the bare match-arm skip, got: {v:?}");
    }
}
