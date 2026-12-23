//! [INV:docs-site-visual-guidelines]: enforces `docs/design/guidelines.md` across
//! `examples/nativeview-docs-site`:
//! 1. Zero `PillBadge` symbol anywhere in `examples/nativeview-docs-site/src/`.
//! 2. Zero `font_weight(N)` with `N > 600` in `examples/nativeview-docs-site/src/landing/`.
//! 3. Zero `.radius(R)` with `R > 8.0` in `examples/nativeview-docs-site/src/landing/` unless
//!    marked on the same line with `// circular primitive`.
//! 4. Zero promotional hype adjectives or banned internal-plumbing / marketing-jargon literals in
//!    user-facing string literals across `landing/`, `site.rs`, and `playgrounds/mod.rs`.

use std::sync::LazyLock;

use proc_macro2::{TokenStream, TokenTree};
use regex::Regex;
use syn::visit::{self, Visit};

use crate::hygiene::docs_prose::HYPE_ADJECTIVES;
use crate::source::lexer::{Strip, strip_path};
use crate::source_files::{line_in_ranges, rust_cfg_test_ranges};
use crate::{RepoIndex, Violation, is_cfg_test_attr, line_at};

const DOCS_SITE_SRC: &str = "examples/nativeview-docs-site/src/";
const DOCS_SITE_LANDING: &str = "examples/nativeview-docs-site/src/landing/";
const EXTRA_COPY_FILES: &[&str] = &[
    "examples/nativeview-docs-site/src/site.rs",
    "examples/nativeview-docs-site/src/playgrounds/mod.rs",
];
const CIRCULAR_PRIMITIVE_MARKER: &str = "// circular primitive";

static PILL_BADGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bPillBadge\b").expect("PillBadge regex"));

static FONT_WEIGHT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\.font_weight\(\s*(\d+)\s*\)").expect("font_weight regex"));

static RADIUS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\.radius\(\s*(\d+(?:\.\d+)?)\s*\)").expect("radius regex")
});

/// Additional promotional adjectives from `docs/design/guidelines.md` beyond [`HYPE_ADJECTIVES`].
static EXTRA_HYPE_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(ultra-fast|seamless|zero-overhead|powerful|robust)\b")
        .expect("extra hype words regex")
});

/// Internal-plumbing and marketing-jargon phrases banned from user-facing docs-site strings.
static BANNED_JARGON_LITERALS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(\bNvCrdtDelta\b|\bNV_DRAW1\b|\bFenwick\b|\bPortal Bar\b|\bBinary ABI\b|\bFFI inspector\b|\bAether Workspace\b|\bNV Kitchen Sink\b|\bL0[–-]L4\b|\bTracked Packages\b|\bLive Embedded Playgrounds\b)",
    )
    .expect("banned jargon literals regex")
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
    let tests = rust_cfg_test_ranges(rel, raw);
    let stripped = strip_path(rel, raw, Strip::Comments).unwrap_or_else(|| raw.to_owned());

    if rel.starts_with(DOCS_SITE_SRC) {
        scan_no_pill_badge(rel, raw, &stripped, &tests, out);
    }

    let in_landing = rel.starts_with(DOCS_SITE_LANDING);
    if in_landing {
        scan_landing_styles(rel, raw, &stripped, &tests, out);
    }

    if in_landing || EXTRA_COPY_FILES.contains(&rel) {
        scan_user_facing_strings(rel, raw, &tests, out);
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

fn scan_landing_styles(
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
        for cap in FONT_WEIGHT_RE.captures_iter(line) {
            if let Ok(weight) = cap[1].parse::<u32>()
                && weight > 600
            {
                out.push(Violation::at(
                    rel,
                    raw,
                    line_no,
                    format!(
                        "font_weight({weight}) exceeds 600 in landing/ ([INV:docs-site-visual-guidelines]); use weights 400, 500, or 600"
                    ),
                ));
            }
        }
        let raw_line = line_at(raw, line_no);
        for cap in RADIUS_RE.captures_iter(line) {
            if let Ok(radius) = cap[1].parse::<f64>()
                && radius > 8.0
                && !raw_line.contains(CIRCULAR_PRIMITIVE_MARKER)
            {
                out.push(Violation::at(
                    rel,
                    raw,
                    line_no,
                    format!(
                        "radius({radius}) exceeds 8.0 in landing/ ([INV:docs-site-visual-guidelines]); use card_radius (8px) / control_radius (6px) or annotate genuine circles with `{CIRCULAR_PRIMITIVE_MARKER}`"
                    ),
                ));
            }
        }
    }
}

fn scan_user_facing_strings(
    rel: &str,
    raw: &str,
    tests: &[(usize, usize)],
    out: &mut Vec<Violation>,
) {
    let Ok(ast) = syn::parse_file(raw) else {
        return;
    };
    let mut visitor = StringLiteralVisitor { rel, raw, tests, out };
    visitor.visit_file(&ast);
}

struct StringLiteralVisitor<'a> {
    rel: &'a str,
    raw: &'a str,
    tests: &'a [(usize, usize)],
    out: &'a mut Vec<Violation>,
}

impl StringLiteralVisitor<'_> {
    fn check_lit(&mut self, lit: &syn::LitStr) {
        let line_no = lit.span().start().line;
        if line_in_ranges(line_no, self.tests) {
            return;
        }
        let val = lit.value();
        let trimmed = val.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('/')
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("nv://")
            || trimmed.starts_with("data-")
        {
            return;
        }
        if let Some(m) = HYPE_ADJECTIVES.find(trimmed).or_else(|| EXTRA_HYPE_WORDS.find(trimmed)) {
            self.out.push(Violation::at(
                self.rel,
                self.raw,
                line_no,
                format!(
                    "promotional adjective `{}` in docs-site user-facing copy ([INV:docs-site-visual-guidelines])",
                    m.as_str()
                ),
            ));
        }
        if let Some(m) = BANNED_JARGON_LITERALS.find(trimmed) {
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

    fn scan_tokens(&mut self, tokens: TokenStream) {
        for tt in tokens {
            match tt {
                TokenTree::Group(g) => self.scan_tokens(g.stream()),
                TokenTree::Literal(lit) => {
                    if let Ok(lit_str) = syn::parse2::<syn::LitStr>(TokenTree::Literal(lit).into()) {
                        self.check_lit(&lit_str);
                    }
                }
                _ => {}
            }
        }
    }
}

impl<'ast> Visit<'ast> for StringLiteralVisitor<'_> {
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

    fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
        self.check_lit(lit);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        let skip = mac.path.segments.last().is_some_and(|seg| {
            matches!(
                seg.ident.to_string().as_str(),
                "include" | "include_bytes" | "include_str" | "env" | "concat"
            )
        });
        if !skip {
            self.scan_tokens(mac.tokens.clone());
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
                let puck = style.width_px(24.0).height_px(24.0).radius(12.0); // circular primitive
                let switch_track = style.radius(999.0); // circular primitive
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
        assert!(scan("examples/nativeview-docs-site/src/landing/examples.rs", landing).is_empty());

        let site = r#"
            const TITLE: &str = "Examples — Native View Engine";
            const DESC: &str = "Run standalone example applications or try components inline.";
        "#;
        assert!(scan("examples/nativeview-docs-site/src/site.rs", site).is_empty());

        let pg = r#"
            const META: (&str, &str) = ("Offline sync", "Edit two peers while offline and merge concurrent changes.");
        "#;
        assert!(scan("examples/nativeview-docs-site/src/playgrounds/mod.rs", pg).is_empty());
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
    fn catches_heavy_font_weights_and_oversized_radii_in_landing() {
        let src = r#"
            fn card() {
                let a = style.font_weight(650).radius(10.0);
                let b = style.font_weight(700).radius(14.0);
                let c = style.font_weight(800).radius(999.0);
            }
        "#;
        let v = scan("examples/nativeview-docs-site/src/landing/strip.rs", src);
        assert_eq!(v.len(), 6, "{v:?}");
        assert!(v.iter().any(|r| r.contains("font_weight(650)")));
        assert!(v.iter().any(|r| r.contains("font_weight(700)")));
        assert!(v.iter().any(|r| r.contains("font_weight(800)")));
        assert!(v.iter().any(|r| r.contains("radius(10)")));
        assert!(v.iter().any(|r| r.contains("radius(14)")));
        assert!(v.iter().any(|r| r.contains("radius(999)")));
    }

    #[test]
    fn catches_hype_adjectives_and_banned_jargon_in_literals_and_macros() {
        let src = r#"
            fn copy() {
                let _ = "Flagship engine with seamless, ultra-fast, robust rendering";
                let _ = "Aether Workspace with NV_DRAW1 and NvCrdtDelta";
                let _ = "100k Fenwick VirtualList and Portal Bar";
                let _ = "NV Kitchen Sink Binary ABI FFI inspector";
                let _ = format!("{} Tracked Packages · L0–L4 · Live Embedded Playgrounds", 10);
            }
        "#;
        let v = scan("examples/nativeview-docs-site/src/landing/examples.rs", src);
        assert!(v.iter().any(|r| r.contains("Flagship")), "{v:?}");
        assert!(v.iter().any(|r| r.contains("Aether Workspace")), "{v:?}");
        assert!(v.iter().any(|r| r.contains("Fenwick")), "{v:?}");
        assert!(v.iter().any(|r| r.contains("NV Kitchen Sink")), "{v:?}");
        assert!(v.iter().any(|r| r.contains("Tracked Packages")), "{v:?}");

        let extra_hype = r#"
            const A: &str = "A seamless experience";
            const B: &str = "Zero-overhead architecture";
            const C: &str = "Powerful and robust toolkit";
        "#;
        let v2 = scan("examples/nativeview-docs-site/src/site.rs", extra_hype);
        assert_eq!(v2.len(), 3, "{v2:?}");
    }
}
