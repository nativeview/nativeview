//! Unified-theme source hygiene for every themed UI crate: colors come from `nativeview_ui::Theme`
//! tokens only, a tone's `solid` is only ever a fill, and themed hosts read the mounted theme mode
//! directly instead of scraping the rendered tree.

pub mod solid_sinks;

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::Item;

use crate::{RepoIndex, Violation};

/// Source roots whose colors must all come from `nativeview_ui::Theme`.
pub const THEMED_SOURCE_DIRS: &[&str] = &[
    "packages/framework/ui/src",
    "packages/framework/docs/src",
    "examples/nativeview-docs-site/src",
    "examples/studio-workspace/src",
    "examples/kitchen-sink/src",
    "examples/fullstack-issues/client/src",
    "packages/tools/cli/src/docs",
];

/// Files that legitimately hold color literals: the theme token generator itself, and the
/// standalone GitHub README dark/light SVG exporter (which matches GitHub's fixed Markdown canvas).
const LITERAL_EXEMPT: &[&str] = &[
    "packages/framework/ui/src/theme/",
    "examples/nativeview-docs-site/src/bin/nativeview_docs_site/readme_svgs.rs",
];

/// Files allowed to pair `solid` freely: the theme generator and the role table that defines
/// the pairings every component paints through.
const SOLID_EXEMPT: &[&str] = &[
    "packages/framework/ui/src/theme/",
    "packages/framework/ui/src/components/roles.rs",
];

const STALE_THEME_NAMES: &[&str] = &["DocsTheme", "UiTheme", "UiPalette"];

/// Production `.rs` sources under [`THEMED_SOURCE_DIRS`] as `(path, text)`.
fn themed_sources(idx: &RepoIndex) -> Vec<(String, String)> {
    THEMED_SOURCE_DIRS
        .iter()
        .flat_map(|dir| idx.rs_files_under(dir))
        .filter(|rel| !idx.is_test_tooling(rel))
        .filter_map(|rel| idx.read_text(&rel).map(|text| (rel, text)))
        .collect()
}

/// `line` without a trailing `//` comment (a `//` inside a string literal is kept).
pub fn strip_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_str = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if in_str => i += 1,
            b'"' => in_str = !in_str,
            b'/' if !in_str && bytes.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
        i += 1;
    }
    line
}

/// 1-based inclusive `(start, end)` line ranges of every `#[cfg(test)]` item in `text`.
pub fn cfg_test_line_ranges(text: &str) -> Vec<(usize, usize)> {
    struct CfgTestCollector(Vec<(usize, usize)>);
    impl<'ast> Visit<'ast> for CfgTestCollector {
        fn visit_item(&mut self, item: &'ast Item) {
            if solid_sinks::item_has_cfg_test(item) {
                let sp = item.span();
                self.0.push((sp.start().line, sp.end().line));
                return;
            }
            visit::visit_item(self, item);
        }
    }
    let Ok(file) = syn::parse_file(text) else {
        return Vec::new();
    };
    let mut collector = CfgTestCollector(Vec::new());
    collector.visit_file(&file);
    collector.0
}

fn in_ranges(line: usize, ranges: &[(usize, usize)]) -> bool {
    ranges.iter().any(|&(start, end)| line >= start && line <= end)
}

/// Code lines with 1-based numbers outside `#[cfg(test)]` items: comment-only lines skipped,
/// trailing `//` comments removed.
fn code_lines(text: &str) -> Vec<(usize, &str)> {
    let skip = cfg_test_line_ranges(text);
    text.lines()
        .enumerate()
        .map(|(i, l)| (i + 1, strip_line_comment(l)))
        .filter(|(n, l)| !in_ranges(*n, &skip) && !l.trim().is_empty())
        .collect()
}

/// Joins non-test code lines into `;` / `{` / `}`-delimited statements, keeping each statement's
/// 1-based starting line number.
fn code_statements(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut start_line = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for (line_no, line) in code_lines(text) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        for ch in trimmed.chars() {
            if start_line == 0 && !ch.is_whitespace() {
                start_line = line_no;
            }
            if in_str {
                cur.push(ch);
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                }
                continue;
            }
            match ch {
                '"' => {
                    in_str = true;
                    cur.push(ch);
                }
                ';' | '{' | '}' => {
                    cur.push(ch);
                    if !cur.trim().is_empty() {
                        out.push((start_line, std::mem::take(&mut cur)));
                    } else {
                        cur.clear();
                    }
                    start_line = 0;
                }
                _ => cur.push(ch),
            }
        }
        if !cur.is_empty() && !cur.ends_with(' ') {
            cur.push(' ');
        }
    }
    if !cur.trim().is_empty() {
        out.push((start_line, cur));
    }
    out
}

/// `#rgb` / `#rgba` / `#rrggbb` / `#rrggbbaa` followed by a non-identifier character.
pub fn has_css_hex(line: &str) -> bool {
    let bytes = line.as_bytes();
    bytes.iter().enumerate().any(|(i, &b)| {
        if b != b'#' {
            return false;
        }
        let digits = bytes[i + 1..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        let end_ok = bytes
            .get(i + 1 + digits)
            .is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_');
        matches!(digits, 3 | 4 | 6 | 8) && end_ok
    })
}

/// A standalone CSS color function call (`rgb(`, `rgba(`, `hsl(`, `hsla(`, `oklch(`): the name
/// is not the tail of a longer identifier or path (`accent_rgba(`, `ColorRgba::rgb(`).
pub fn has_css_color_fn(line: &str) -> bool {
    ["rgb(", "rgba(", "hsl(", "hsla(", "oklch("].iter().any(|f| {
        line.match_indices(f).any(|(i, _)| {
            line.as_bytes()[..i]
                .last()
                .is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_' && *c != b':')
        })
    })
}

fn ends_with_keyword(s: &str, kw: &str) -> bool {
    s.strip_suffix(kw).is_some_and(|before| {
        before
            .as_bytes()
            .last()
            .is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_')
    })
}

/// Hand-built `ColorRgba` / `Rgba` constructor or struct literal (`ColorRgba::rgb(`, `Rgba::rgb(`,
/// `from_u32(0x`, `ColorRgba { .. }`, `Rgba { .. }`), excluding return types (`-> ColorRgba {`)
/// and type declarations (`struct ColorRgba {`, `impl ColorRgba {`).
pub fn has_rgba_literal(line: &str) -> bool {
    let has_ctor = ["ColorRgba::rgb(", "ColorRgba::rgba(", "Rgba::rgb(", "Rgba::rgba("]
        .iter()
        .any(|pat| {
            line.match_indices(pat).any(|(i, _)| {
                line.as_bytes()[..i]
                    .last()
                    .is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_')
            })
        })
        || line.contains("from_u32(0x");
    if has_ctor {
        return true;
    }
    ["ColorRgba", "Rgba"].iter().any(|ty| {
        line.match_indices(ty).any(|(i, _)| {
            let before_ident = line.as_bytes()[..i]
                .last()
                .is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_');
            if !before_ident {
                return false;
            }
            let after = line[i + ty.len()..].trim_start();
            if !after.starts_with('{') {
                return false;
            }
            // Walk back past any `path::` qualifier preceding the type name.
            let mut prefix = &line[..i];
            while let Some(no_colons) = prefix.strip_suffix("::") {
                prefix = no_colons.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
            }
            let trimmed = prefix.trim_end();
            !(trimmed.ends_with("->")
                || ends_with_keyword(trimmed, "struct")
                || ends_with_keyword(trimmed, "impl")
                || ends_with_keyword(trimmed, "trait")
                || ends_with_keyword(trimmed, "for"))
        })
    })
}

/// What a line does wrong with colors, if anything.
pub fn color_literal_problem(line: &str) -> Option<&'static str> {
    if has_css_hex(line) || has_css_color_fn(line) {
        Some("CSS color literal; use a `Theme` token")
    } else if has_rgba_literal(line) {
        Some("hardcoded `ColorRgba`; use a `Theme` token")
    } else if line.contains(".hex().to_string()") || line.contains(".hex().to_owned()") {
        Some("per-render hex allocation; pass the `ColorRgba` or `Hex` itself")
    } else if STALE_THEME_NAMES.iter().any(|s| line.contains(s)) {
        Some("stale pre-unification theme type")
    } else {
        None
    }
}

/// Themed sources use `Theme` tokens only: no CSS or `ColorRgba` literals, no per-render hex
/// strings, no stale theme types.
pub fn check_theme_token_hygiene(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    for (rel, text) in themed_sources(idx) {
        if LITERAL_EXEMPT.iter().any(|p| rel.starts_with(p)) {
            continue;
        }
        for (n, line) in code_lines(&text) {
            if let Some(why) = color_literal_problem(line) {
                out.push(Violation::new(&rel, n, line.trim(), why));
            }
        }
    }
    out
}

/// WCAG 1.4.11: a tone's `solid` may fall below 3:1 on surfaces, so it is only ever a fill (with
/// `on_solid` ink). Borders, rails, strokes, dots-as-state, and text use the tone's `text`
/// (`accent_indicator`) or `border`. Judged by the `syn` AST [`solid_sinks`] visitor across Rust
/// expressions, `format!` / `write!` CSS declarations, and `view!` macro token trees.
pub fn check_solid_only_as_fill(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    for (rel, text) in themed_sources(idx) {
        if SOLID_EXEMPT.iter().any(|p| rel.starts_with(p)) {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        match solid_sinks::non_fill_solid_lines(&text) {
            Ok(bad_lines) => {
                for line_no in bad_lines {
                    let snippet = lines.get(line_no.saturating_sub(1)).copied().unwrap_or("").trim();
                    out.push(Violation::new(
                        &rel,
                        line_no,
                        snippet,
                        "`Tone::solid` outside a fill; use `accent_indicator` / tone `.text` / `.border` for non-text indicators",
                    ));
                }
            }
            Err(err) => {
                let line_no = err.span().start().line;
                let snippet = lines.get(line_no.saturating_sub(1)).copied().unwrap_or("").trim();
                out.push(Violation::new(
                    &rel,
                    line_no,
                    snippet,
                    format!("failed to parse themed source for `Tone::solid` sink check: {err}"),
                ));
            }
        }
    }
    out
}

fn contains_ascii_ci(haystack: &str, needle: &[u8]) -> bool {
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

/// A rendered-tree attribute read of a theme value (`data_attr_of(.., "data-theme-mode")`),
/// matched case-insensitively across single- or multi-line statements without allocating.
pub fn is_theme_tree_scrape(stmt: &str) -> bool {
    const CALL: &[u8] = b"data_attr_of";
    let bytes = stmt.as_bytes();
    let has_call = bytes.windows(CALL.len()).enumerate().any(|(i, w)| {
        if !w.eq_ignore_ascii_case(CALL) {
            return false;
        }
        let before_ok = bytes[..i]
            .last()
            .is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_');
        let after = stmt[i + CALL.len()..].trim_start();
        before_ok && after.starts_with('(')
    });
    has_call && contains_ascii_ci(stmt, b"theme")
}

/// Hosts and examples read the mounted docs theme mode from its shared state, never by walking
/// the rendered tree for a `data-theme*` attribute.
pub fn check_no_theme_tree_scraping(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut files = idx.rs_files_under("examples");
    files.extend(idx.rs_files_under("hosts"));
    files.extend(idx.rs_files_under("packages/framework"));
    for rel in files {
        let Some(text) = idx.read_text(&rel) else { continue };
        for (n, stmt) in code_statements(&text) {
            if is_theme_tree_scrape(&stmt) {
                out.push(Violation::new(
                    &rel,
                    n,
                    stmt.trim(),
                    "theme mode scraped from the tree; read the mounted theme state",
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_literals_are_classified_by_kind() {
        let css = Some("CSS color literal; use a `Theme` token");
        let rgba = Some("hardcoded `ColorRgba`; use a `Theme` token");
        let alloc = Some("per-render hex allocation; pass the `ColorRgba` or `Hex` itself");
        assert_eq!(color_literal_problem(r#"style: "color: #0f172a;""#), css);
        assert_eq!(color_literal_problem(r#"style: "color: #0f18;""#), css, "4-digit #rgba");
        assert_eq!(color_literal_problem(r#"style: "color: rgba(0, 0, 0, 0.5);""#), css);
        assert_eq!(color_literal_problem(r#"style: "fill: oklch(0.7 0.1 200);""#), css);
        assert_eq!(color_literal_problem("let c = ColorRgba::rgb(1, 2, 3);"), rgba);
        assert_eq!(color_literal_problem("let c = Rgba::rgb(1, 2, 3);"), rgba);
        assert_eq!(color_literal_problem("let c = Rgba::rgba(1, 2, 3, 255);"), rgba);
        assert_eq!(color_literal_problem("let c = ColorRgba::from_u32(0x0f172aff);"), rgba);
        assert_eq!(color_literal_problem("let c = ColorRgba { r: 1, g: 2, b: 3, a: 255 };"), rgba);
        assert_eq!(color_literal_problem("let c = nativeview_abi::ColorRgba { a: 28, ..t };"), rgba);
        assert_eq!(color_literal_problem("let c = Rgba { r: 1, g: 2, b: 3, a: 255 };"), rgba);
        assert_eq!(color_literal_problem("let s = t.text.hex().to_string();"), alloc);
        assert_eq!(color_literal_problem("let s = t.text.hex().to_owned();"), alloc);
        assert_eq!(color_literal_problem("struct DocsTheme;"), Some("stale pre-unification theme type"));
    }

    #[test]
    fn identifiers_and_return_types_are_not_color_literals() {
        for line in [
            "accent_rgba: accent_rgba(AccentTheme::Cyan),",
            "let x = to_rgb(v);",
            "#[derive(Debug)]",
            "let id = \"#abcdefg\";",
            "let anchor = \"#install\";",
            "pub fn bg() -> ColorRgba {",
            "pub fn bg() -> nativeview_abi::ColorRgba {",
            "pub struct ColorRgba {",
            "impl ColorRgba {",
            "impl From<u32> for Rgba {",
        ] {
            assert_eq!(color_literal_problem(line), None, "{line}");
        }
    }

    #[test]
    fn trailing_comments_are_stripped_outside_string_literals() {
        assert_eq!(strip_line_comment("let c = t.bg; // was #fff"), "let c = t.bg; ");
        assert_eq!(strip_line_comment(r#"let u = "https://x.dev"; // c"#), r#"let u = "https://x.dev"; "#);
        assert_eq!(strip_line_comment(r#"let s = "a \" // b";"#), r#"let s = "a \" // b";"#);
        let code = code_lines("// only\nlet a = 1; // note #fff\n\nlet b = 2;");
        assert_eq!(code, vec![(2, "let a = 1; "), (4, "let b = 2;")]);
    }

    #[test]
    fn cfg_test_items_are_skipped_while_production_code_is_kept() {
        let src = r#"
fn prod_before() {
    let ok = 1;
}

#[cfg(test)]
mod tests {
    fn helper() {
        let c = Rgba::rgb(1, 2, 3);
        let _ = data_attr_of(store, root, "data-theme-mode");
    }
}

#[cfg(all(test, feature = "extra"))]
fn test_only_helper() {
    let c = ColorRgba { r: 0, g: 0, b: 0, a: 255 };
}

fn prod_after() {
    let bad = Rgba::rgb(9, 9, 11);
}
"#;
        let lines = code_lines(src);
        assert!(lines.iter().any(|(_, l)| l.contains("let ok = 1;")));
        assert!(lines.iter().any(|(_, l)| l.contains("Rgba::rgb(9, 9, 11)")));
        assert!(!lines.iter().any(|(_, l)| l.contains("Rgba::rgb(1, 2, 3)")));
        assert!(!lines.iter().any(|(_, l)| l.contains("ColorRgba {")));
        assert!(code_statements(src).iter().all(|(_, s)| !is_theme_tree_scrape(s)));
    }

    #[test]
    fn theme_tree_scrapes_are_detected_multiline_and_case_insensitively() {
        assert!(is_theme_tree_scrape(r#"let mode = data_attr_of(store, root, "data-theme-mode");"#));
        assert!(!is_theme_tree_scrape(r#"let id = data_attr_of(store, root, "data-nv-id");"#));
        assert!(!is_theme_tree_scrape("let mode = site.theme_mode.get();"));

        let multiline = r#"
fn scrape() {
    let mode = data_attr_of(
        store,
        root,
        "DATA-THEME-MODE",
    );
}
"#;
        let hits: Vec<_> = code_statements(multiline)
            .into_iter()
            .filter(|(_, s)| is_theme_tree_scrape(s))
            .collect();
        assert_eq!(hits.len(), 1, "expected 1 multiline scrape hit: {hits:?}");
        assert_eq!(hits[0].0, 3, "start line should point at statement start");
    }
}
