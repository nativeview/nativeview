//! [INV:docs-site-visual-guidelines]: enforces `docs/design/guidelines.md` across
//! `examples/nativeview-docs-site`:
//! 1. Zero `PillBadge` symbol anywhere in `examples/nativeview-docs-site/src/`.
//! 2. Zero `.font_weight(N)` with `N > 600` in `landing/` or `benchmarks/explorer.rs` (AST-checked).
//! 3. Zero `.radius(R)` with `R > 8.0` in `landing/` or `benchmarks/explorer.rs` unless the
//!    enclosing style chain defines a genuine circle (`width_px(d)` + `height_px(d)` + `radius(d/2)`).
//! 4. Zero promotional hype adjectives, internal engine terms/types (`nativeview-mdx` canonical
//!    tables), `layer N`, or docs-site marketing jargon in user-facing string literals (including
//!    `concat!`) across `landing/`, `site.rs`, `playgrounds/mod.rs`, `playgrounds/modules/mod.rs`,
//!    and `benchmarks/explorer.rs`.

use std::sync::LazyLock;

use nativeview_mdx::validate::{
    EXTRA_HYPE_ADJECTIVES, FORBIDDEN_INTERNAL_TERMS, FORBIDDEN_INTERNAL_TYPES,
    FORBIDDEN_PROMO_WORDS, contains_internal_type, contains_layer_number, contains_word_phrase,
};
use proc_macro2::{TokenStream, TokenTree};
use regex::Regex;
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

fn parse_u32_lit(expr: &syn::Expr) -> Option<u32> {
    match unwrap_expr(expr) {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(i),
            ..
        }) => i.base10_parse::<u32>().ok(),
        _ => None,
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

    fn scan_tokens(&mut self, tokens: TokenStream, concat_buf: Option<&mut String>) {
        let mut concat_buf = concat_buf;
        for tt in tokens {
            match tt {
                TokenTree::Group(g) => {
                    self.scan_tokens(g.stream(), concat_buf.as_deref_mut());
                }
                TokenTree::Literal(lit) => {
                    if let Ok(lit_str) = syn::parse2::<syn::LitStr>(TokenTree::Literal(lit).into())
                    {
                        self.check_lit(&lit_str);
                        if let Some(buf) = concat_buf.as_deref_mut() {
                            buf.push_str(&lit_str.value());
                        }
                    }
                }
                _ => {}
            }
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
            let mut width_px: Option<f64> = None;
            let mut height_px: Option<f64> = None;
            for call in &calls {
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

            for call in calls.iter().rev() {
                let line_no = call.method.span().start().line;
                if line_in_ranges(line_no, self.tests) {
                    continue;
                }
                let name = call.method.to_string();
                if name == "font_weight"
                    && let Some(arg) = call.args.first()
                    && let Some(weight) = parse_u32_lit(arg)
                    && weight > 600
                {
                    self.out.push(Violation::at(
                        self.rel,
                        self.raw,
                        line_no,
                        format!(
                            "font_weight({weight}) exceeds 600 ([INV:docs-site-visual-guidelines]); use weights 400, 500, or 600"
                        ),
                    ));
                } else if name == "radius"
                    && let Some(arg) = call.args.first()
                    && let Some(radius) = parse_f64_lit(arg)
                    && radius > 8.0
                {
                    let is_genuine_circle =
                        circle_diameter.is_some_and(|d| (radius - d / 2.0).abs() < 0.01);
                    if !is_genuine_circle {
                        self.out.push(Violation::at(
                            self.rel,
                            self.raw,
                            line_no,
                            format!(
                                "radius({radius}) exceeds 8.0 ([INV:docs-site-visual-guidelines]); use card_radius (8px) / control_radius (6px) or a genuine square circle (`width_px(d).height_px(d).radius(d / 2.0)`)"
                            ),
                        ));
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
        if !self.check_copy {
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
            let mut joined = String::new();
            let before = self.out.len();
            self.scan_tokens(mac.tokens.clone(), Some(&mut joined));
            if self.out.len() == before && !joined.is_empty() {
                let line_no = mac
                    .path
                    .segments
                    .last()
                    .map_or(1, |s| s.ident.span().start().line);
                self.check_text(&joined, line_no);
            }
        } else {
            self.scan_tokens(mac.tokens.clone(), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::scan_file;

    fn scan(rel: &str, src: &str) -> Vec<String> {
        let mut out = Vec::new();
        scan_file(rel, src, &mut out);
        out.into_iter().map(|v| v.reason).collect()
    }

    #[test]
    fn clean_landing_site_and_playgrounds_produce_zero_violations() {
        let landing = r#"
            /// Comments mentioning PillBadge, NvCrdtDelta, or seamless are ignored.
            fn hero() {
                let s = style.font_weight(600).radius(8.0);
                let c = style.font_weight(500).radius(6.0);
                let puck = style.width_px(24.0).height_px(24.0).radius(12.0).bg(accent);
                let route = "/docs/guides/canvas-draw1";
                let label = "Run standalone example applications or try components inline.";
            }

            #[cfg(test)]
            mod tests {
                fn allowed_in_tests() {
                    let _ = PillBadge::new("flagship NvCrdtDelta");
                    let _ = style.font_weight(800).radius(14.0);
                }
            }
        "#;
        let v = scan("examples/nativeview-docs-site/src/landing/examples.rs", landing);
        assert!(v.is_empty(), "{v:?}");

        let site = r#"
            const TITLE: &str = "Examples — Native View Engine";
            const DESC: &str = "Run standalone example applications or try components inline.";
        "#;
        assert!(scan("examples/nativeview-docs-site/src/site.rs", site).is_empty());

        let pg = r#"
            const META: (&str, &str) = ("Offline sync", "Edit two peers while offline and merge concurrent changes.");
        "#;
        assert!(scan("examples/nativeview-docs-site/src/playgrounds/mod.rs", pg).is_empty());
        assert!(
            scan("examples/nativeview-docs-site/src/playgrounds/modules/mod.rs", pg).is_empty()
        );
    }

    #[test]
    fn catches_pill_badge_anywhere_in_docs_site_src() {
        let src = r#"
            fn bar() {
                let _ = PillBadge::new("WASM");
            }
        "#;
        let v = scan("examples/nativeview-docs-site/src/other.rs", src);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("PillBadge"), "{v:?}");
    }

    #[test]
    fn catches_heavy_font_weights_and_oversized_radii_via_ast_including_loopholes() {
        let src = r#"
            fn card() {
                let a = style.font_weight (650).radius(10.);
                let b = style.font_weight(700u16).radius(
                    14.0_f32
                );
                let c = style.font_weight(800).width_px(32.0).height_px(18.0).radius(999.0); // circular primitive
                let d = style.at(mq, RowPatch::new().radius(12.0));
            }
        "#;
        let v = scan("examples/nativeview-docs-site/src/landing/strip.rs", src);
        assert_eq!(v.len(), 7, "{v:?}");
        assert!(v.iter().any(|r| r.contains("font_weight(650)")), "{v:?}");
        assert!(v.iter().any(|r| r.contains("font_weight(700)")), "{v:?}");
        assert!(v.iter().any(|r| r.contains("font_weight(800)")), "{v:?}");
        assert!(v.iter().any(|r| r.contains("radius(10)")), "{v:?}");
        assert!(v.iter().any(|r| r.contains("radius(14)")), "{v:?}");
        assert!(v.iter().any(|r| r.contains("radius(999)")), "{v:?}");
        assert!(v.iter().any(|r| r.contains("radius(12)")), "{v:?}");

        let explorer = r#"
            fn bench() {
                let _ = style.font_weight(700).radius(14.0);
            }
        "#;
        let ve = scan(
            "examples/nativeview-docs-site/src/benchmarks/explorer.rs",
            explorer,
        );
        assert_eq!(ve.len(), 2, "{ve:?}");
    }

    #[test]
    fn catches_hype_adjectives_internal_terms_concat_and_multiple_violations_per_literal() {
        let src = r#"
            fn copy() {
                let _ = "Flagship engine with seamless, ultra-fast, blazingly robust rendering";
                let _ = "Aether Workspace with NV_DRAW1 and NvCrdtDelta";
                let _ = "100k Fenwick VirtualList and Portal Bar";
                let _ = "Zero-copy binary FFI and ABI over NvSceneView NodeStore layer 2";
                let _ = concat!("Seamlessly ", "built");
                let _ = concat!("Command", "Buffer");
                let _ = format!("{} Tracked Packages · L0–L4 · Live Embedded Playgrounds", 10);
            }
        "#;
        let v = scan("examples/nativeview-docs-site/src/landing/examples.rs", src);
        for needle in [
            "flagship",
            "seamless",
            "ultra-fast",
            "blazingly",
            "robust",
            "Aether Workspace",
            "NV_DRAW1",
            "NvCrdtDelta",
            "Fenwick",
            "Portal Bar",
            "zero-copy",
            "ffi",
            "abi",
            "sceneview",
            "nodestore",
            "layer N",
            "seamlessly",
            "commandbuffer",
            "Tracked Packages",
            "L0–L4",
            "Live Embedded Playgrounds",
        ] {
            assert!(
                v.iter().any(|r| r.contains(needle)),
                "expected violation mentioning `{needle}`, got:\n{v:#?}"
            );
        }
    }

    #[test]
    fn reports_parse_error_instead_of_silently_passing_invalid_rust() {
        let broken = "fn nope( { let _ = \"flagship\";";
        let v = scan("examples/nativeview-docs-site/src/landing/hero.rs", broken);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("failed to parse Rust file"), "{v:?}");
    }
}
