//! [INV:docs-site-visual-guidelines]: enforces `docs/design/guidelines.md` across
//! `examples/nativeview-docs-site`:
//! 1. Zero `PillBadge` symbol anywhere in `examples/nativeview-docs-site/src/`.
//! 2. Zero `.font_weight(N)` with `N > 600` (including conditional `if`/`match` branches and
//!    `tw!(...)` heavy weight classes) in `landing/` or `benchmarks/explorer.rs` (AST-checked).
//! 3. Zero `.radius(R)` with `R > 8.0` (including conditional branches and `tw!(...)` oversized
//!    radius classes) in `landing/` or `benchmarks/explorer.rs` unless the enclosing style chain
//!    defines a genuine circle (`width_px(d)` + `height_px(d)` + `radius(d/2)`).
//! 4. Zero promotional hype adjectives, internal engine terms/types (`nativeview-mdx` canonical
//!    tables), `layer N`, or docs-site marketing jargon in user-facing string literals (including
//!    `concat!`) across `landing/`, `site.rs`, `playgrounds/mod.rs`, `playgrounds/modules/mod.rs`,
//!    and `benchmarks/explorer.rs`.

#[cfg(test)]
mod tests;

use std::sync::LazyLock;

use nativeview_mdx::validate::{
    EXTRA_HYPE_ADJECTIVES, FORBIDDEN_INTERNAL_TERMS, FORBIDDEN_INTERNAL_TYPES,
    FORBIDDEN_PROMO_WORDS, contains_internal_type, contains_layer_number, contains_word_phrase,
};
use proc_macro2::{TokenStream, TokenTree};
use regex::Regex;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};

use crate::source::lexer::{Strip, strip_path};
use crate::source_files::{line_in_ranges, rust_cfg_test_ranges};
use crate::{RepoIndex, Violation, is_cfg_test_attr};

const DOCS_SITE_SRC: &str = "examples/nativeview-docs-site/src/";
const DOCS_SITE_LANDING: &str = "examples/nativeview-docs-site/src/landing/";
const EXTRA_STYLE_FILES: &[&str] = &["examples/nativeview-docs-site/src/benchmarks/explorer.rs"];
const EXTRA_COPY_FILES: &[&str] = &[
    "examples/nativeview-docs-site/src/site.rs",
    "examples/nativeview-docs-site/src/playgrounds/mod.rs",
    "examples/nativeview-docs-site/src/playgrounds/modules/mod.rs",
    "examples/nativeview-docs-site/src/benchmarks/explorer.rs",
];

static PILL_BADGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bPillBadge\b").expect("PillBadge regex"));

/// Docs-site specific marketing-jargon / stale-brand phrases beyond the canonical `nativeview-mdx`
/// forbidden internal terms and types.
static BANNED_SITE_PHRASES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(\bNvCrdtDelta\b|\bNV_DRAW1\b|\bFenwick\b|\bPortal Bar\b|\bAether Workspace\b|\bNV Kitchen Sink\b|\bL0[–-]L4\b|\bTracked Packages\b|\bLive Embedded Playgrounds\b)",
    )
    .expect("banned site phrases regex")
});

/// Enforces `[INV:docs-site-visual-guidelines]`.
pub fn check_docs_site_visual_guidelines(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for rel in idx.rs_files_under("examples/nativeview-docs-site/src") {
        let Some(raw) = idx.read_text(&rel) else {
            continue;
        };
        scan_file(&rel, &raw, &mut violations);
    }
    violations
}

/// Scans a single Rust source file under `examples/nativeview-docs-site/src/`.
pub fn scan_file(rel: &str, raw: &str, out: &mut Vec<Violation>) {
    let in_landing = rel.starts_with(DOCS_SITE_LANDING);
    let check_styles = in_landing || EXTRA_STYLE_FILES.contains(&rel);
    let check_copy = in_landing || EXTRA_COPY_FILES.contains(&rel);

    let parsed = if check_styles || check_copy {
        match syn::parse_file(raw) {
            Ok(ast) => Some(ast),
            Err(err) => {
                let line_no = err.span().start().line.max(1);
                out.push(Violation::at(
                    rel,
                    raw,
                    line_no,
                    format!(
                        "failed to parse Rust file for [INV:docs-site-visual-guidelines]: {err}"
                    ),
                ));
                return;
            }
        }
    } else {
        None
    };

    let tests = rust_cfg_test_ranges(rel, raw);
    let stripped = strip_path(rel, raw, Strip::Comments).unwrap_or_else(|| raw.to_owned());

    if rel.starts_with(DOCS_SITE_SRC) {
        scan_no_pill_badge(rel, raw, &stripped, &tests, out);
    }

    if let Some(ast) = parsed {
        let mut visitor = DocsSiteAstVisitor {
            rel,
            raw,
            tests: &tests,
            check_styles,
            check_copy,
            out,
        };
        visitor.visit_file(&ast);
    }
}

fn scan_no_pill_badge(
    rel: &str,
    raw: &str,
    stripped: &str,
    tests: &[(usize, usize)],
    out: &mut Vec<Violation>,
) {
    for (idx, line) in stripped.lines().enumerate() {
        let line_no = idx + 1;
        if line_in_ranges(line_no, tests) {
            continue;
        }
        if PILL_BADGE_RE.is_match(line) {
            out.push(Violation::at(
                rel,
                raw,
                line_no,
                "`PillBadge` is deleted ([INV:docs-site-visual-guidelines]); badges are restricted to `beta` and version numbers",
            ));
        }
    }
}

fn unwrap_expr(mut expr: &syn::Expr) -> &syn::Expr {
    loop {
        match expr {
            syn::Expr::Group(g) => expr = &g.expr,
            syn::Expr::Paren(p) => expr = &p.expr,
            _ => return expr,
        }
    }
}

fn parse_f64_lit(expr: &syn::Expr) -> Option<f64> {
    match unwrap_expr(expr) {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Float(f),
            ..
        }) => f.base10_parse::<f64>().ok(),
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(i),
            ..
        }) => i.base10_parse::<u64>().ok().map(|v| v as f64),
        _ => None,
    }
}

fn collect_u32_lits(expr: &syn::Expr, out: &mut Vec<(u32, usize)>) {
    match unwrap_expr(expr) {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(i),
            ..
        }) => {
            if let Ok(v) = i.base10_parse::<u32>() {
                out.push((v, i.span().start().line));
            }
        }
        syn::Expr::Block(b) => {
            if let Some(syn::Stmt::Expr(e, None)) = b.block.stmts.last() {
                collect_u32_lits(e, out);
            }
        }
        syn::Expr::If(i) => {
            if let Some(syn::Stmt::Expr(e, None)) = i.then_branch.stmts.last() {
                collect_u32_lits(e, out);
            }
            if let Some((_, else_expr)) = &i.else_branch {
                collect_u32_lits(else_expr, out);
            }
        }
        syn::Expr::Match(m) => {
            for arm in &m.arms {
                collect_u32_lits(&arm.body, out);
            }
        }
        _ => {}
    }
}

fn collect_f64_lits(expr: &syn::Expr, out: &mut Vec<(f64, usize)>) {
    match unwrap_expr(expr) {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Float(f),
            ..
        }) => {
            if let Ok(v) = f.base10_parse::<f64>() {
                out.push((v, f.span().start().line));
            }
        }
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(i),
            ..
        }) => {
            if let Ok(v) = i.base10_parse::<u64>() {
                out.push((v as f64, i.span().start().line));
            }
        }
        syn::Expr::Block(b) => {
            if let Some(syn::Stmt::Expr(e, None)) = b.block.stmts.last() {
                collect_f64_lits(e, out);
            }
        }
        syn::Expr::If(i) => {
            if let Some(syn::Stmt::Expr(e, None)) = i.then_branch.stmts.last() {
                collect_f64_lits(e, out);
            }
            if let Some((_, else_expr)) = &i.else_branch {
                collect_f64_lits(else_expr, out);
            }
        }
        syn::Expr::Match(m) => {
            for arm in &m.arms {
                collect_f64_lits(&arm.body, out);
            }
        }
        _ => {}
    }
}

fn collect_string_literals(tokens: TokenStream, out: &mut Vec<(String, usize)>) {
    for tt in tokens {
        match tt {
            TokenTree::Group(g) => collect_string_literals(g.stream(), out),
            TokenTree::Literal(lit) => {
                if let Ok(lit_str) = syn::parse2::<syn::LitStr>(TokenTree::Literal(lit).into()) {
                    out.push((lit_str.value(), lit_str.span().start().line));
                }
            }
            _ => {}
        }
    }
}

fn is_fixed_tw_size(sz: &str) -> bool {
    !sz.is_empty() && !matches!(sz, "auto" | "full" | "screen" | "min" | "max" | "fit")
}

fn has_tw_square_circle(tokens: &[&str]) -> bool {
    let mut w: Option<&str> = None;
    let mut h: Option<&str> = None;
    for &tok in tokens {
        if tok.contains(':') {
            continue;
        }
        if let Some(sz) = tok.strip_prefix("size-")
            && is_fixed_tw_size(sz)
        {
            w = Some(sz);
            h = Some(sz);
        } else if let Some(sz) = tok.strip_prefix("w-") {
            w = is_fixed_tw_size(sz).then_some(sz);
        } else if let Some(sz) = tok.strip_prefix("h-") {
            h = is_fixed_tw_size(sz).then_some(sz);
        }
    }
    matches!((w, h), (Some(a), Some(b)) if a == b)
}

fn tw_oversized_radius_suffix(util: &str) -> Option<&str> {
    let rest = util.strip_prefix("rounded-")?;
    let suffix = match rest.split_once('-') {
        Some((
            "t" | "r" | "b" | "l" | "s" | "e" | "tl" | "tr" | "br" | "bl" | "ss" | "se" | "ee" | "es",
            sz,
        )) => sz,
        None => rest,
        _ => return None,
    };
    matches!(suffix, "xl" | "2xl" | "3xl" | "full").then_some(suffix)
}

struct DocsSiteAstVisitor<'a> {
    rel: &'a str,
    raw: &'a str,
    tests: &'a [(usize, usize)],
    check_styles: bool,
    check_copy: bool,
    out: &'a mut Vec<Violation>,
}

impl DocsSiteAstVisitor<'_> {
    fn check_text(&mut self, text: &str, line_no: usize) {
        if line_in_ranges(line_no, self.tests) {
            return;
        }
        let trimmed = text.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('/')
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("nv://")
            || trimmed.starts_with("data-")
        {
            return;
        }

        #[expect(clippy::disallowed_methods, reason = "repository check, not a runtime path")]
        let lower = trimmed.to_ascii_lowercase();

        for &word in FORBIDDEN_PROMO_WORDS
            .iter()
            .chain(EXTRA_HYPE_ADJECTIVES.iter())
        {
            if contains_word_phrase(&lower, word) {
                self.out.push(Violation::at(
                    self.rel,
                    self.raw,
                    line_no,
                    format!(
                        "promotional adjective `{word}` in docs-site user-facing copy ([INV:docs-site-visual-guidelines])"
                    ),
                ));
            }
        }

        for &term in FORBIDDEN_INTERNAL_TERMS {
            if contains_word_phrase(&lower, term) {
                self.out.push(Violation::at(
                    self.rel,
                    self.raw,
                    line_no,
                    format!(
                        "banned internal term `{term}` in docs-site user-facing copy ([INV:docs-site-visual-guidelines])"
                    ),
                ));
            }
        }

        for &ty in FORBIDDEN_INTERNAL_TYPES {
            if contains_internal_type(&lower, ty) {
                self.out.push(Violation::at(
                    self.rel,
                    self.raw,
                    line_no,
                    format!(
                        "banned internal type `{ty}` in docs-site user-facing copy ([INV:docs-site-visual-guidelines])"
                    ),
                ));
            }
        }

        if contains_layer_number(&lower) {
            self.out.push(Violation::at(
                self.rel,
                self.raw,
                line_no,
                "banned internal `layer N` reference in docs-site user-facing copy ([INV:docs-site-visual-guidelines])",
            ));
        }

        for m in BANNED_SITE_PHRASES.find_iter(trimmed) {
            self.out.push(Violation::at(
                self.rel,
                self.raw,
                line_no,
                format!(
                    "banned internal-plumbing or marketing-jargon phrase `{}` in docs-site user-facing copy ([INV:docs-site-visual-guidelines])",
                    m.as_str()
                ),
            ));
        }
    }

    fn check_lit(&mut self, lit: &syn::LitStr) {
        self.check_text(&lit.value(), lit.span().start().line);
    }

    fn check_tw_classes(&mut self, classes: &str, line_no: usize) {
        if line_in_ranges(line_no, self.tests) {
            return;
        }
        let tokens: Vec<&str> = classes.split_whitespace().collect();
        let is_square_circle = has_tw_square_circle(&tokens);
        for tok in tokens {
            let util = tok.rsplit(':').next().unwrap_or(tok);
            let heavy_weight = matches!(util, "font-bold" | "font-extrabold" | "font-black")
                || util
                    .strip_prefix("font-[")
                    .and_then(|s| s.strip_suffix(']'))
                    .and_then(|n| n.parse::<u32>().ok())
                    .is_some_and(|w| w > 600);
            if heavy_weight {
                self.out.push(Violation::at(
                    self.rel,
                    self.raw,
                    line_no,
                    format!(
                        "tw! class `{tok}` exceeds font_weight 600 ([INV:docs-site-visual-guidelines]); use font-normal, font-medium, or font-semibold"
                    ),
                ));
            } else if let Some(suffix) = tw_oversized_radius_suffix(util)
                && (suffix != "full" || !is_square_circle)
            {
                self.out.push(Violation::at(
                    self.rel,
                    self.raw,
                    line_no,
                    format!(
                        "tw! class `{tok}` exceeds 8px radius ([INV:docs-site-visual-guidelines]); use rounded-md / rounded-lg or a square circular primitive"
                    ),
                ));
            }
        }
    }

    fn scan_tokens_for_copy(&mut self, tokens: TokenStream) {
        let mut lits = Vec::new();
        collect_string_literals(tokens, &mut lits);
        for (val, line_no) in lits {
            self.check_text(&val, line_no);
        }
    }

    fn check_method_chain<'ast>(&mut self, outer: &'ast syn::ExprMethodCall) {
        let mut calls: Vec<&'ast syn::ExprMethodCall> = Vec::new();
        let mut cur = outer;
        let base_receiver: &'ast syn::Expr = loop {
            calls.push(cur);
            match unwrap_expr(&cur.receiver) {
                syn::Expr::MethodCall(prev) => cur = prev,
                other => break other,
            }
        };

        if self.check_styles {
            // Walk inner-to-outer so last-writer-wins applies accurately to width_px / height_px.
            let mut width_px: Option<f64> = None;
            let mut height_px: Option<f64> = None;
            for call in calls.iter().rev() {
                let name = call.method.to_string();
                if name == "width_px" {
                    width_px = call.args.first().and_then(parse_f64_lit);
                } else if name == "height_px" {
                    height_px = call.args.first().and_then(parse_f64_lit);
                }
            }
            let circle_diameter = match (width_px, height_px) {
                (Some(w), Some(h)) if w > 0.0 && (w - h).abs() < 0.01 => Some(w),
                _ => None,
            };

            let mut u32_lits = Vec::new();
            let mut f64_lits = Vec::new();
            for call in calls.iter().rev() {
                let call_line = call.method.span().start().line;
                if line_in_ranges(call_line, self.tests) {
                    continue;
                }
                let name = call.method.to_string();
                if name == "font_weight"
                    && let Some(arg) = call.args.first()
                {
                    u32_lits.clear();
                    collect_u32_lits(arg, &mut u32_lits);
                    for &(weight, lit_line) in &u32_lits {
                        if weight > 600 && !line_in_ranges(lit_line, self.tests) {
                            self.out.push(Violation::at(
                                self.rel,
                                self.raw,
                                lit_line,
                                format!(
                                    "font_weight({weight}) exceeds 600 ([INV:docs-site-visual-guidelines]); use weights 400, 500, or 600"
                                ),
                            ));
                        }
                    }
                } else if name == "radius"
                    && let Some(arg) = call.args.first()
                {
                    f64_lits.clear();
                    collect_f64_lits(arg, &mut f64_lits);
                    for &(radius, lit_line) in &f64_lits {
                        if radius > 8.0 && !line_in_ranges(lit_line, self.tests) {
                            let is_genuine_circle =
                                circle_diameter.is_some_and(|d| (radius - d / 2.0).abs() < 0.01);
                            if !is_genuine_circle {
                                self.out.push(Violation::at(
                                    self.rel,
                                    self.raw,
                                    lit_line,
                                    format!(
                                        "radius({radius}) exceeds 8.0 ([INV:docs-site-visual-guidelines]); use card_radius (8px) / control_radius (6px) or a genuine square circle (`width_px(d).height_px(d).radius(d / 2.0)`)"
                                    ),
                                ));
                            }
                        }
                    }
                }
            }
        }

        // Recurse into the base receiver and all call arguments (so nested builder chains and
        // string literals inside arguments are still visited without double-visiting this chain).
        self.visit_expr(base_receiver);
        for call in calls.iter().rev() {
            for arg in &call.args {
                self.visit_expr(arg);
            }
        }
    }
}

impl<'ast> Visit<'ast> for DocsSiteAstVisitor<'_> {
    fn visit_attribute(&mut self, _attr: &'ast syn::Attribute) {
        // Ignore doc comments (`#[doc = "..."]`), `#[cfg(...)]`, and other attributes.
    }

    fn visit_item(&mut self, item: &'ast syn::Item) {
        let attrs = match item {
            syn::Item::Const(i) => Some(&i.attrs),
            syn::Item::Enum(i) => Some(&i.attrs),
            syn::Item::Fn(i) => Some(&i.attrs),
            syn::Item::Impl(i) => Some(&i.attrs),
            syn::Item::Mod(i) => Some(&i.attrs),
            syn::Item::Static(i) => Some(&i.attrs),
            syn::Item::Struct(i) => Some(&i.attrs),
            syn::Item::Trait(i) => Some(&i.attrs),
            syn::Item::Type(i) => Some(&i.attrs),
            _ => None,
        };
        if attrs.is_some_and(|a| is_cfg_test_attr(a)) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        self.check_method_chain(call);
    }

    fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
        if self.check_copy {
            self.check_lit(lit);
        }
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if !self.check_copy && !self.check_styles {
            return;
        }
        let macro_name = mac
            .path
            .segments
            .last()
            .map(|seg| seg.ident.to_string())
            .unwrap_or_default();
        if matches!(
            macro_name.as_str(),
            "include" | "include_bytes" | "include_str" | "env"
        ) {
            return;
        }
        if macro_name == "concat" {
            if self.check_copy {
                let mut parts = Vec::new();
                collect_string_literals(mac.tokens.clone(), &mut parts);
                let joined: String = parts.iter().map(|(s, _)| s.as_str()).collect();
                if !joined.is_empty() {
                    let line_no = mac
                        .path
                        .segments
                        .last()
                        .map_or(1, |s| s.ident.span().start().line);
                    self.check_text(&joined, line_no);
                }
            }
            return;
        }
        if macro_name == "tw" {
            if self.check_styles {
                let mut lits = Vec::new();
                collect_string_literals(mac.tokens.clone(), &mut lits);
                for (classes, line_no) in lits {
                    self.check_tw_classes(&classes, line_no);
                }
            }
            return;
        }
        if let Ok(exprs) =
            Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated.parse2(mac.tokens.clone())
        {
            for expr in &exprs {
                self.visit_expr(expr);
            }
            return;
        }
        if let Ok(stmts) = syn::Block::parse_within.parse2(mac.tokens.clone()) {
            for stmt in &stmts {
                self.visit_stmt(stmt);
            }
            return;
        }
        if self.check_copy {
            self.scan_tokens_for_copy(mac.tokens.clone());
        }
    }
}
