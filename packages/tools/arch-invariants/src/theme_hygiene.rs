//! Unified-theme source hygiene for every themed UI crate: colors come from `nve_ui::Theme`
//! tokens only, a tone's `solid` is only ever a fill, and themed hosts read the mounted theme mode
//! directly instead of scraping the rendered tree.

use crate::hygiene::collect_cfg_test_line_ranges;
use crate::solid_sinks::solid_misuses;
use crate::{is_test_or_bench_rs, RepoIndex, Violation};

/// Source roots whose colors must all come from `nve_ui::Theme`.
pub const THEMED_SOURCE_DIRS: &[&str] = &[
    "packages/framework/ui/src",
    "packages/framework/docs/src",
    "examples/nve-docs-site/src",
    "examples/studio-workspace/src",
    "examples/kitchen-sink/src",
    "examples/fullstack-issues/client/src",
    "packages/tools/cli/src/docs",
];

/// Files that legitimately hold color literals: the token generator itself and the CSS color
/// parser (named-color table).
const LITERAL_EXEMPT: &[&str] = &["packages/framework/ui/src/theme/", "packages/framework/ui/src/style_buf/typed.rs"];

/// Files allowed to pair `solid` freely: the theme generator and the role table that defines
/// the pairings every component paints through.
const SOLID_EXEMPT: &[&str] = &["packages/framework/ui/src/theme/", "packages/framework/ui/src/components/roles.rs"];

const STALE_THEME_NAMES: &[&str] = &["DocsTheme", "UiTheme", "UiPalette"];

/// Rendered-tree attribute reads (`data_attr_of(..)`, DOM `get_attribute(..)`, `HtmlDataAttrs` /
/// `DataAttrList` row lookups).
const TREE_READS: &[&str] = &["data_attr_of(", "get_attribute(", "HtmlDataAttrs>", "DataAttrList>"];

/// Production `.rs` sources under [`THEMED_SOURCE_DIRS`] as `(path, text)`.
fn themed_sources(idx: &RepoIndex) -> Vec<(String, String)> {
    THEMED_SOURCE_DIRS
        .iter()
        .flat_map(|dir| idx.rs_files_under(dir))
        .filter(|rel| !is_test_or_bench_rs(rel))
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

/// Production code lines with 1-based numbers: `#[cfg(test)]` items, comment-only lines, and
/// trailing `//` comments removed.
pub fn production_lines(text: &str) -> Vec<(usize, &str)> {
    let tests = syn::parse_file(text).map(|f| collect_cfg_test_line_ranges(&f.items)).unwrap_or_default();
    text.lines()
        .enumerate()
        .map(|(i, l)| (i + 1, strip_line_comment(l)))
        .filter(|(n, l)| !l.trim().is_empty() && !tests.iter().any(|(a, b)| (a..=b).contains(&n)))
        .collect()
}

/// `#rgb` / `#rgba` / `#rrggbb` / `#rrggbbaa` followed by a non-identifier character.
pub fn has_css_hex(line: &str) -> bool {
    let bytes = line.as_bytes();
    bytes.iter().enumerate().any(|(i, &b)| {
        if b != b'#' {
            return false;
        }
        let digits = bytes[i + 1..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        let end_ok = bytes.get(i + 1 + digits).is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_');
        matches!(digits, 3 | 4 | 6 | 8) && end_ok
    })
}

/// A standalone CSS color function call (`rgb(`, `rgba(`, `hsl(`, `hsla(`, `oklch(`): the name
/// is not the tail of a longer identifier or path (`accent_rgba(`, `ColorRgba::rgb(`).
pub fn has_css_color_fn(line: &str) -> bool {
    ["rgb(", "rgba(", "hsl(", "hsla(", "oklch("].iter().any(|f| {
        line.match_indices(f).any(|(i, _)| {
            line.as_bytes()[..i].last().is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_' && *c != b':')
        })
    })
}

/// A hand-built color value: `Rgba::rgb(..)` / `ColorRgba::rgba(..)`, a `ColorRgba { .. }`
/// literal, or `from_u32(0x..)`.
pub fn has_rgba_literal(line: &str) -> bool {
    let struct_literal = line.match_indices("ColorRgba {").any(|(i, m)| {
        let fields = line[i + m.len()..].trim_start();
        fields.starts_with("..")
            || matches!(fields.as_bytes(), [b'r' | b'g' | b'b' | b'a', b':' | b',' | b' ', ..])
    });
    struct_literal || line.contains("Rgba::rgb(") || line.contains("Rgba::rgba(") || line.contains("from_u32(0x")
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
        for (n, line) in production_lines(&text) {
            if let Some(why) = color_literal_problem(line) {
                out.push(Violation::new(&rel, n, line.trim(), why));
            }
        }
    }
    out
}

/// WCAG 1.4.11: a tone's `solid` may fall below 3:1 on surfaces, so it is only ever a fill (with
/// `on_solid` ink). Borders, rails, strokes, dots-as-state, and text use the tone's `text`
/// (`accent_indicator`) or `border`. Each read is judged by its real sink
/// ([`crate::solid_sinks`]).
pub fn check_solid_only_as_fill(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    for (rel, text) in themed_sources(idx) {
        if SOLID_EXEMPT.iter().any(|p| rel.starts_with(p)) {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        let tests = syn::parse_file(&text).map(|f| collect_cfg_test_line_ranges(&f.items)).unwrap_or_default();
        for misuse in solid_misuses(&text) {
            if tests.iter().any(|(a, b)| (*a..=*b).contains(&misuse.line)) {
                continue;
            }
            let snippet = lines.get(misuse.line.saturating_sub(1)).map_or("", |l| l.trim());
            out.push(Violation::new(
                &rel,
                misuse.line,
                snippet,
                format!(
                    "`Tone::solid` lands in `{}`, not a fill; use `accent_indicator` / tone `.text` / `.border` for non-text indicators",
                    misuse.sink
                ),
            ));
        }
    }
    out
}

/// A rendered-tree attribute read of a theme value: a [`TREE_READS`] call in a statement whose
/// string literals name a theme attribute (`data-theme*`, `theme-mode`; any case).
pub fn is_theme_tree_scrape(statement: &str) -> bool {
    TREE_READS.iter().any(|r| statement.contains(r))
        && statement.split('"').skip(1).step_by(2).any(|lit| {
            ["data-theme", "theme-mode", "theme_mode"].iter().any(|n| contains_ignore_ascii_case(lit, n))
        })
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack.as_bytes().windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Hosts and examples read the mounted docs theme mode from its shared state, never by walking
/// the rendered tree for a `data-theme*` attribute. Statements may span lines.
pub fn check_no_theme_tree_scraping(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut files = idx.rs_files_under("examples");
    files.extend(idx.rs_files_under("hosts"));
    files.extend(idx.rs_files_under("packages/framework"));
    for rel in files.into_iter().filter(|rel| !is_test_or_bench_rs(rel)) {
        let Some(text) = idx.read_text(&rel) else { continue };
        let mut statement = String::new();
        let mut start = 0;
        for (n, line) in production_lines(&text) {
            if statement.is_empty() {
                start = n;
            }
            statement.push_str(line);
            statement.push('\n');
            if line.trim_end().ends_with([';', '{', '}']) {
                if is_theme_tree_scrape(&statement) {
                    out.push(Violation::new(&rel, start, statement.trim(), "theme mode scraped from the tree; read the mounted theme state"));
                }
                statement.clear();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solid_sinks::{declaration_property, solid_misuses, SolidMisuse};

    fn sinks(src: &str) -> Vec<String> {
        solid_misuses(src).into_iter().map(|m| m.sink).collect()
    }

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
        assert_eq!(color_literal_problem("let c = Rgba::rgba(1, 2, 3, 4);"), rgba);
        assert_eq!(color_literal_problem("let c = ColorRgba { r: 1, g: 2, b: 3, a: 255 };"), rgba);
        assert_eq!(color_literal_problem("let c = ColorRgba::from_u32(0x0f172aff);"), rgba);
        assert_eq!(color_literal_problem("pub const fn ring(t: &Theme) -> ColorRgba {"), None, "return type");
        assert_eq!(color_literal_problem("let s = t.text.hex().to_string();"), alloc);
        assert_eq!(color_literal_problem("let s = t.text.hex().to_owned();"), alloc);
        assert_eq!(color_literal_problem("struct DocsTheme;"), Some("stale pre-unification theme type"));
    }

    #[test]
    fn identifiers_ending_in_a_color_function_name_are_not_literals() {
        for line in [
            "accent_rgba: accent_rgba(AccentTheme::Cyan),",
            "let x = to_rgb(v);",
            "#[derive(Debug)]",
            "let id = \"#abcdefg\";",
            "let anchor = \"#install\";",
        ] {
            assert_eq!(color_literal_problem(line), None, "{line}");
        }
    }

    #[test]
    fn trailing_comments_and_cfg_test_items_are_not_production_code() {
        assert_eq!(strip_line_comment(r#"let a = 1; // #fff"#), "let a = 1; ");
        assert_eq!(strip_line_comment(r#"let u = "https://x"; // c"#), r#"let u = "https://x"; "#);
        let src = "fn a() {}\n#[cfg(test)]\nmod tests {\n    const C: &str = \"#fff\";\n}\n// #000\nfn b() {} // #111\n";
        let lines: Vec<_> = production_lines(src).into_iter().map(|(n, l)| (n, l.trim().to_owned())).collect();
        assert_eq!(lines, [(1, "fn a() {}".to_owned()), (7, "fn b() {}".to_owned())]);
    }

    #[test]
    fn theme_tree_scrapes_are_detected_across_lines_and_cases() {
        assert!(is_theme_tree_scrape(r#"let mode = data_attr_of(store, root, "data-theme-mode");"#));
        assert!(is_theme_tree_scrape("let m = el\n    .get_attribute(\"Data-Theme\")\n    .unwrap_or_default();"));
        assert!(is_theme_tree_scrape(
            "let m = store.try_row::<HtmlDataAttrs>(root)\n  .and_then(|a| a.find(|(k, _)| k == \"theme-mode\"));"
        ));
        assert!(!is_theme_tree_scrape(r#"let id = data_attr_of(store, root, "data-nve-id");"#));
        assert!(!is_theme_tree_scrape(r#"let a = DataAttrList::from_pairs(vec![("theme-mode".into(), m)]);"#));
        assert!(!is_theme_tree_scrape(r#"root.set_attribute("data-theme-mode", m);"#));
        assert!(!is_theme_tree_scrape("let mode = site.theme_mode.get();"));
    }

    #[test]
    fn solid_reads_are_judged_by_their_real_sink() {
        let field = "impl C { fn new(tone: Tone) -> Self { Self { bg: tone.solid, fg: tone.on_solid, border_width: 1.0, border: tone.solid } } }";
        assert_eq!(sinks(field), ["border"], "struct field sink");
        let css = r#"fn v(tone: Tone, bg: Hex) -> Element { rsx! { view { style: "background: {bg}; border-color: {tone.solid.hex()};" } } }"#;
        assert_eq!(sinks(css), ["border-color"], "rsx declaration sink");
        assert_eq!(sinks("fn f(tone: Tone) { let bg = tone.solid;\nlet border = tone.solid; }"), ["border"], "let sink");
        assert_eq!(sinks("fn f(t: Theme) { let c = (t.status.accent.solid, 1); }"), ["c"]);
        assert_eq!(sinks("fn f(s: &mut S, t: Tone) { s.border = t.solid; s.active_bg = t.solid; }"), ["border"]);
        assert_eq!(sinks("fn f(b: B, t: Tone) { b.bg(t.solid).border(t.solid); }"), ["border"], "method argument sink");
        assert_eq!(sinks("fn f(t: Tone) { let x = format!(\"a{{background:{}}}b{{border:1px solid {}}}\", t.solid.hex(), t.solid.hex()); }"), ["border"]);
        assert_eq!(sinks("fn f(t: Tone) { let x = format!(\"{{background:{fill};outline:{ring}}}\", fill = t.solid.hex(), ring = t.solid.hex()); }"), ["outline"]);
        assert_eq!(sinks("fn f(t: Tone) { let label = t.solid(); let fg = t.on_solid; }"), Vec::<String>::new());
        assert_eq!(sinks("fn accent_fill(t: Tone) -> ColorRgba { t.solid }"), Vec::<String>::new(), "fill-named fn");
        assert_eq!(solid_misuses("fn f(t: Tone) {\n  let ring =\n    t.solid;\n}")[0], SolidMisuse { line: 3, sink: "ring".to_owned() });
    }

    #[test]
    fn declaration_properties_come_from_the_enclosing_declaration() {
        let tpl = "html body{background:{bg};color:{ink}} a{{outline:2px solid {focus};}}";
        let at = |p: &str| tpl.find(p).expect("placeholder");
        assert_eq!(declaration_property(tpl, at("{bg}")).as_deref(), Some("background"));
        assert_eq!(declaration_property(tpl, at("{ink}")).as_deref(), Some("color"));
        assert_eq!(declaration_property(tpl, at("{focus}")).as_deref(), Some("outline"));
        assert_eq!(declaration_property("{}", 0), None);
    }
}
