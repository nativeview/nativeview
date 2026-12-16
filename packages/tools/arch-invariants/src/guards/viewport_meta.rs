//! [INV:canonical-viewport-meta]: every NV web page declares the same `<head>` metadata,
//! single-sourced in `nativeview_tables::document_head`:
//!
//! - every tracked `.html` page with a `<meta name="viewport">` carries exactly
//!   [`VIEWPORT_META_CONTENT`] and a `<meta name="color-scheme">` with
//!   [`COLOR_SCHEME_META_CONTENT`];
//! - Rust generators (SSR / SSG / streaming shells, `nv new`, examples) never spell either tag
//!   themselves: they emit `DOCUMENT_HEAD_META`.

use std::sync::LazyLock;

use nativeview_tables::document_head::{COLOR_SCHEME_META_CONTENT, VIEWPORT_META_CONTENT};
use regex::Regex;

use crate::{is_self_invariant_file, RepoIndex, Violation};

/// The single home of the literal tags.
const SOURCE_OF_TRUTH: &str = "packages/core/tables/src/document_head.rs";

/// `<meta name="viewport|color-scheme" content="...">`, also with `\"` escapes inside Rust strings.
static META: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<meta\s+name=\\?"(viewport|color-scheme)\\?"(?:\s+content=\\?"([^"\\]*))?"#).expect("meta regex")
});

/// Violations of one `.html` page.
pub fn check_html_page(rel: &str, content: &str) -> Vec<Violation> {
    let mut v = Vec::new();
    let (mut viewport_line, mut has_color_scheme) = (None, false);
    for (i, line) in content.lines().enumerate() {
        for m in META.captures_iter(line) {
            let found = m.get(2).map_or("", |c| c.as_str());
            let (name, want) = match &m[1] {
                "viewport" => {
                    viewport_line.get_or_insert(i + 1);
                    ("viewport", VIEWPORT_META_CONTENT)
                }
                _ => {
                    has_color_scheme = true;
                    ("color-scheme", COLOR_SCHEME_META_CONTENT)
                }
            };
            if found != want {
                v.push(Violation::new(
                    rel,
                    i + 1,
                    line.trim(),
                    format!("`<meta name=\"{name}\">` must carry content=\"{want}\" (nativeview_tables::document_head)"),
                ));
            }
        }
    }
    if let Some(line) = viewport_line
        && !has_color_scheme
    {
        v.push(Violation::new(
            rel,
            line,
            "",
            format!("page declares a viewport but no `<meta name=\"color-scheme\" content=\"{COLOR_SCHEME_META_CONTENT}\">`"),
        ));
    }
    v
}

/// Violations of one Rust source: any literal viewport / color-scheme meta tag.
pub fn check_rust_source(rel: &str, content: &str) -> Vec<Violation> {
    content
        .lines()
        .enumerate()
        .filter(|(_, line)| META.is_match(line))
        .map(|(i, line)| {
            Violation::new(rel, i + 1, line.trim(), "spelled-out viewport/color-scheme meta tag: emit `nativeview_tables::document_head::DOCUMENT_HEAD_META`")
        })
        .collect()
}

pub fn check_canonical_viewport_meta(idx: &RepoIndex) -> Vec<Violation> {
    let mut v = Vec::new();
    for rel in &idx.tracked {
        if rel == SOURCE_OF_TRUTH || is_self_invariant_file(rel) {
            continue;
        }
        let html = rel.ends_with(".html");
        if !html && !rel.ends_with(".rs") {
            continue;
        }
        let Some(content) = idx.read_text(rel) else { continue };
        v.extend(if html { check_html_page(rel, &content) } else { check_rust_source(rel, &content) });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical_page(close: &str) -> String {
        format!(
            "<head>\n  <meta name=\"viewport\" content=\"{VIEWPORT_META_CONTENT}\"{close}>\n  <meta name=\"color-scheme\" content=\"{COLOR_SCHEME_META_CONTENT}\"{close}>\n</head>"
        )
    }

    #[test]
    fn canonical_pages_pass_in_both_tag_styles() {
        assert!(check_html_page("a.html", &canonical_page("")).is_empty());
        assert!(check_html_page("a.html", &canonical_page(" /")).is_empty());
        assert!(check_html_page("a.html", nativeview_tables::document_head::DOCUMENT_HEAD_META).is_empty());
        // Pages without a viewport (fragments, research notes) are not NV app pages.
        assert!(check_html_page("a.html", "<p>no head</p>").is_empty());
    }

    #[test]
    fn drifted_or_missing_tags_fail() {
        let old = "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"color-scheme\" content=\"light dark\">";
        let v = check_html_page("a.html", old);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].line, 1);

        let missing_scheme = format!("<meta name=\"viewport\" content=\"{VIEWPORT_META_CONTENT}\">");
        assert_eq!(check_html_page("a.html", &missing_scheme).len(), 1);

        let dark_only = canonical_page("").replace("light dark", "dark");
        assert_eq!(check_html_page("a.html", &dark_only).len(), 1);

        let no_content = format!("<meta name=\"viewport\">\n<meta name=\"color-scheme\" content=\"{COLOR_SCHEME_META_CONTENT}\">");
        assert_eq!(check_html_page("a.html", &no_content).len(), 1);

        // A second, conflicting viewport tag is caught too.
        let doubled = format!("{}\n<meta name=\"viewport\" content=\"width=device-width\">", canonical_page(""));
        assert_eq!(check_html_page("a.html", &doubled).len(), 1);
    }

    #[test]
    fn rust_sources_may_not_spell_the_tags() {
        for line in [
            r#"doc.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");"#,
            r#"  <meta name="viewport" content="width=device-width, initial-scale=1" />"#,
            r#"out.push_str("<meta name=\"color-scheme\" content=\"dark\">");"#,
        ] {
            assert_eq!(check_rust_source("x.rs", line).len(), 1, "{line}");
        }
        for line in ["doc.push_str(DOCUMENT_HEAD_META);", "{head_meta}", "// the viewport meta comes from document_head"] {
            assert!(check_rust_source("x.rs", line).is_empty(), "{line}");
        }
    }
}
