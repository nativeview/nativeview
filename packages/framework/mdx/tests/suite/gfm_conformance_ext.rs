//! Extended GFM conformance tests (URL security, review regressions, and linear-time DoS guards)
//! split out of `gfm_conformance.rs`.

use std::time::Instant;

use nativeview_mdx::ast::{Block, Frontmatter, Inline, SourcePos};
use nativeview_mdx::inline::{is_safe_url, parse_inlines};
use nativeview_mdx::{
    CompileOptions, ComponentRegistry, DiagnosticKind, SiteSource, compile_document, compile_site,
    inline_plain_text, validate_site,
};

#[test]
fn dangerous_url_schemes_are_neutralized_at_parse_time_and_flagged_by_validator() {
    assert!(!is_safe_url("javascript:alert(1)"));
    assert!(!is_safe_url("  JaVa\tScRiPt:alert(1)"));
    assert!(!is_safe_url("vbscript:msgbox(1)"));
    assert!(!is_safe_url("data:text/html,<script>alert(1)</script>"));
    assert!(!is_safe_url("data:image/svg+xml,<svg/>"));
    assert!(is_safe_url("data:image/png;base64,iVBORw0KGgo="));
    assert!(is_safe_url("https://nativeview.org/docs"));
    assert!(is_safe_url("/guides/routing#intro"));
    assert!(is_safe_url("mailto:team@nativeview.org"));

    let doc = r#"---
title: Security
---
[xss1](javascript:alert(1))
[xss2](&#106;avascript:alert(1))
[xss3][badref]
![xss4](data:text/html,<script>1</script>)
<javascript:alert(1)>
[safe](https://nativeview.org)

[badref]: vbscript:evil()
"#;
    let page = compile_document("/sec", "sec.mdx", doc);
    let Block::Paragraph { content, .. } = &page.blocks[0] else {
        panic!("expected paragraph");
    };
    for node in content {
        match node {
            Inline::Link { url, .. }
            | Inline::Image { url, .. }
            | Inline::Autolink { url, .. } => {
                assert!(is_safe_url(url), "unsafe URL leaked into AST: {url:?}");
            }
            _ => {}
        }
    }
    assert!(content.iter().any(|i| matches!(
        i,
        Inline::Link { url, .. } if url == "https://nativeview.org"
    )));

    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        "---\ntitle: Home\n---\n# Home\n\n<Card title=\"Bad\" href=\"javascript:alert(1)\" />\n",
    );
    let mut site = compile_site(&src, &CompileOptions::default());
    site.pages[0].blocks.push(Block::Paragraph {
        content: vec![
            Inline::Link {
                text: vec![Inline::Text("x".into())],
                url: "javascript:void(0)".into(),
                title: None,
                pos: SourcePos::new(10, 1),
            },
            Inline::Autolink {
                url: "vbscript:bad".into(),
                pos: SourcePos::new(11, 1),
            },
            Inline::Image {
                alt: "svg".into(),
                url: "data:image/svg+xml,<svg/>".into(),
                title: None,
                width: None,
                height: None,
                pos: SourcePos::new(12, 1),
            },
        ],
        line: 10,
    });
    let diags = validate_site(&site, &ComponentRegistry::with_default_docs_components());
    let unsafe_diags: Vec<_> = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::UnsafeUrlScheme)
        .collect();
    assert_eq!(
        unsafe_diags.len(),
        4,
        "expected 4 UnsafeUrlScheme diagnostics (Card href + Link + Autolink + Image), got {diags:?}"
    );
}

#[test]
fn review_regressions_tildes_asterisks_tables_lists_link_defs_entities_and_hosts() {
    let fm = Frontmatter::default();

    let tildes = parse_inlines("~~~a ~~b~~", SourcePos::default(), &fm);
    assert_eq!(
        tildes,
        vec![
            Inline::Text("~~~a ".into()),
            Inline::Strikethrough(vec![Inline::Text("b".into())]),
        ]
    );
    let stars = parse_inlines("***a **b**", SourcePos::default(), &fm);
    assert_eq!(
        stars,
        vec![
            Inline::Text("***a ".into()),
            Inline::Strong(vec![Inline::Text("b".into())]),
        ]
    );

    let hosts = parse_inlines(
        "bad https://() ok https://localhost:8080/a and https://[::1]:3000/b",
        SourcePos::default(),
        &fm,
    );
    let urls: Vec<&str> = hosts
        .iter()
        .filter_map(|i| match i {
            Inline::Autolink { url, .. } => Some(url.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        urls,
        vec!["https://localhost:8080/a", "https://[::1]:3000/b"]
    );

    let table_doc = "| A | B |\n| --- | --- |\n| \\`a | b\\` |\n\n| Single |\n| --- |\nplain_row\n";
    let tpage = compile_document("/treg", "treg.mdx", table_doc);
    let Block::Table { rows, .. } = &tpage.blocks[0] else {
        panic!("expected first table");
    };
    assert_eq!(inline_plain_text(&rows[0][0]), "`a");
    assert_eq!(inline_plain_text(&rows[0][1]), "b`");

    let Block::Table { rows: r2, .. } = &tpage.blocks[1] else {
        panic!("expected single-column table");
    };
    assert_eq!(r2.len(), 1);
    assert_eq!(inline_plain_text(&r2[0][0]), "plain_row");

    let def_doc = "See [after-setext], [in-list], [SS], and [foo][unclosed.\n\nHeading\n---\n[after-setext]: https://setext.example\n\n- item\n\n  [in-list]: https://list.example\n\n[ß]: https://ss.example\n[foo]: https://foo.example\n";
    let dpage = compile_document("/defs", "defs.mdx", def_doc);
    let Block::Paragraph { content, .. } = &dpage.blocks[0] else {
        panic!("expected lead paragraph");
    };
    let resolved: Vec<&str> = content
        .iter()
        .filter_map(|i| match i {
            Inline::Link { url, .. } => Some(url.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        resolved,
        vec![
            "https://setext.example",
            "https://list.example",
            "https://ss.example",
            "https://foo.example",
        ]
    );

    let list_doc = "- ```\n  code\n  ```\noutside\n\n-\t\ttab_code\n";
    let lpage = compile_document("/lreg", "lreg.mdx", list_doc);
    assert!(matches!(&lpage.blocks[0], Block::List { .. }));
    assert!(matches!(
        &lpage.blocks[1],
        Block::Paragraph { content, .. } if inline_plain_text(content) == "outside"
    ));
    let Block::List { items, .. } = &lpage.blocks[2] else {
        panic!("expected tab-indented list, got {:?}", lpage.blocks[2]);
    };
    assert!(
        matches!(items[0].blocks.as_slice(), [Block::CodeBlock(cb)] if cb.code == "tab_code"),
        "expected indented code block from `-\\t\\ttab_code`, got {:?}",
        items[0].blocks
    );

    let ents = parse_inlines(
        "&colon;&lbrace;&rbrace;&hearts;&Aacute;",
        SourcePos::default(),
        &fm,
    );
    assert_eq!(inline_plain_text(&ents), ":{}♥Á");
}

#[test]
fn linear_time_guard_prevents_quadratic_backtracking_on_large_adversarial_inputs() {
    let n = 10_000;
    let cases = [
        "[a".repeat(n),
        "[a](".repeat(n),
        "[a](x \"".repeat(n),
        "*a ".repeat(n),
        "**a ".repeat(n),
        "***a ".repeat(n),
        "~a ".repeat(n),
        "~~a ".repeat(n),
        "_a ".repeat(n),
        "{".repeat(n),
        "<".repeat(n),
        format!("https://a.com/{}", ")".repeat(n)),
        format!("- a\n{}  b\n", "\n".repeat(n)),
    ];
    let t0 = Instant::now();
    for (idx, sample) in cases.iter().enumerate() {
        let page = compile_document(&format!("/lin/{idx}"), &format!("lin/{idx}.mdx"), sample);
        assert!(!page.blocks.is_empty(), "case {idx} produced empty AST");
    }
    let elapsed = t0.elapsed();
    assert!(
        elapsed.as_millis() < 500,
        "adversarial 10k-token suite exceeded linear-time budget: {elapsed:?}"
    );
}
