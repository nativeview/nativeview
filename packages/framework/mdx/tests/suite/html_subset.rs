//! Sanitized inline/block HTML subset and adversarial XSS tests for `nativeview-mdx`.

use nativeview_mdx::page_codec::PageCodec;
use nativeview_mdx::to_markdown::{RenderContext, render_page};
use nativeview_mdx::{Block, Frontmatter, Inline, compile_document, parse_markdown_body};

struct PlainLinks;

impl RenderContext for PlainLinks {
    fn link(&self, url: &str) -> String {
        url.to_owned()
    }
    fn asset(&self, url: &str) -> String {
        url.to_owned()
    }
    fn demo(&self, _id: &str, _title: Option<&str>, _code: Option<&str>) -> String {
        String::new()
    }
    fn bento(&self, _id: &str) -> String {
        String::new()
    }
}

fn parse_blocks(md: &str) -> Vec<Block> {
    parse_markdown_body(md, 1, &Frontmatter::default(), "/test").blocks
}

#[test]
fn inline_safe_html_tags_parse_with_nesting_and_strip_unsafe_attrs() {
    let md = concat!(
        "Press <kbd onclick=\"alert(1)\">⌘K</kbd> to ",
        "<u style=\"color:red\" onmouseover=\"x()\">underline</u>, ",
        "<mark data-x=\"1\">highlight **bold**</mark>, ",
        "H<sub>2</sub>O, and E=mc<sup>2</sup>.<br/>Next line."
    );
    let blocks = parse_blocks(md);
    assert_eq!(blocks.len(), 1);
    let Block::Paragraph { content, .. } = &blocks[0] else {
        panic!("expected paragraph, got {blocks:#?}");
    };

    assert!(content.iter().any(|i| matches!(i, Inline::Kbd(c) if matches!(c.as_slice(), [Inline::Text(t)] if t == "⌘K"))));
    assert!(content.iter().any(|i| matches!(i, Inline::Underline(c) if matches!(c.as_slice(), [Inline::Text(t)] if t == "underline"))));
    assert!(content.iter().any(|i| matches!(i, Inline::Highlight(c) if c.len() == 2 && matches!(&c[1], Inline::Strong(_)))));
    assert!(content.iter().any(|i| matches!(i, Inline::Subscript(c) if matches!(c.as_slice(), [Inline::Text(t)] if t == "2"))));
    assert!(content.iter().any(|i| matches!(i, Inline::Superscript(c) if matches!(c.as_slice(), [Inline::Text(t)] if t == "2"))));
    assert!(content.iter().any(|i| matches!(i, Inline::HardBreak)));

    // None of the stripped event handlers or style strings survive anywhere in the AST.
    let debug = format!("{content:?}");
    assert!(!debug.contains("onclick"), "{debug}");
    assert!(!debug.contains("onmouseover"), "{debug}");
    assert!(!debug.contains("alert(1)"), "{debug}");
    assert!(!debug.contains("color:red"), "{debug}");
}

#[test]
fn sanitized_img_keeps_allowlisted_attrs_and_drops_unsafe_attrs_and_schemes() {
    let md = concat!(
        "<img src=\"https://example.com/logo.png\" alt=\"Logo &amp; Co\" ",
        "width=\"240\" height=\"120px\" title=\"Brand\" onerror=\"alert(1)\" style=\"width:9999px\" />"
    );
    let blocks = parse_blocks(md);
    let Block::Paragraph { content, .. } = &blocks[0] else {
        panic!("expected paragraph");
    };
    assert_eq!(content.len(), 1);
    match &content[0] {
        Inline::Image {
            alt,
            url,
            title,
            width,
            height,
            ..
        } => {
            assert_eq!(alt, "Logo & Co");
            assert_eq!(url, "https://example.com/logo.png");
            assert_eq!(title.as_deref(), Some("Brand"));
            assert_eq!(*width, Some(240));
            assert_eq!(*height, Some(120));
        }
        other => panic!("expected Image, got {other:?}"),
    }

    // Unsafe `src` schemes (including HTML-entity obfuscation, control chars, SVG data URLs)
    // and out-of-range/CSS dimensions are strictly rejected.
    let bad_imgs = [
        "<img src=\"javascript:alert(1)\" alt=\"bad\" />",
        "<img src=\"&#106;avascript:alert(1)\" alt=\"entity\" />",
        "<img src=\"&#x6a;avascript:alert(1)\" alt=\"hex\" />",
        "<img src=\"java\tscript:alert(1)\" alt=\"tab\" />",
        "<img src=\"vbscript:msgbox(1)\" alt=\"vb\" />",
        "<img src=\"data:text/html,<script>alert(1)</script>\" alt=\"html\" />",
        "<img src=\"data:image/svg+xml,<svg onload=alert(1)>\" alt=\"svg\" />",
        "<img onerror=\"alert(1)\" />",
    ];
    for payload in bad_imgs {
        let blocks = parse_blocks(&format!("before {payload} after"));
        let debug = format!("{blocks:?}");
        assert!(
            !debug.contains("Image {"),
            "unsafe img must not produce Inline::Image for {payload}: {debug}"
        );
        assert!(
            !debug.contains("alert(1)") && !debug.contains("onerror"),
            "unsafe payload leaked for {payload}: {debug}"
        );
    }

    // Invalid dimension strings are ignored rather than panicking or injecting CSS.
    let weird_dims = parse_blocks(
        "<img src=\"/ok.png\" width=\"0\" height=\"expression(alert(1))\" />",
    );
    let Block::Paragraph { content, .. } = &weird_dims[0] else {
        panic!("expected paragraph");
    };
    assert!(matches!(
        &content[0],
        Inline::Image {
            width: None,
            height: None,
            ..
        }
    ));
}

#[test]
fn details_and_nested_details_parse_with_code_fences_and_strip_handlers() {
    let md = r#"<details open ontoggle="alert(1)">
<summary onclick="alert(2)">Outer **summary**</summary>

Outer paragraph with <kbd>Esc</kbd>.

```html
<details><summary>Literal in code</summary></details>
```

<details>
<summary>Inner details</summary>

- Nested item 1
- Nested item 2

</details>
</details>"#;

    let blocks = parse_blocks(md);
    assert_eq!(blocks.len(), 1, "single top-level details: {blocks:#?}");
    let Block::Details {
        summary,
        blocks: inner,
        open,
        ..
    } = &blocks[0]
    else {
        panic!("expected Details, got {blocks:#?}");
    };
    assert!(*open);
    assert_eq!(summary.len(), 2);
    assert_eq!(inner.len(), 3, "paragraph + code block + nested details");
    assert!(matches!(inner[0], Block::Paragraph { .. }));
    assert!(matches!(inner[1], Block::CodeBlock(_)));
    let Block::Details {
        summary: inner_summary,
        blocks: inner_body,
        open: inner_open,
        ..
    } = &inner[2]
    else {
        panic!("expected nested Details, got {:?}", inner[2]);
    };
    assert!(!*inner_open);
    assert!(matches!(inner_summary.as_slice(), [Inline::Text(s)] if s == "Inner details"));
    assert!(matches!(inner_body.as_slice(), [Block::List { .. }]));

    let debug = format!("{blocks:?}");
    assert!(!debug.contains("ontoggle") && !debug.contains("onclick") && !debug.contains("alert("));
}

#[test]
fn details_without_summary_uses_default_label() {
    let blocks = parse_blocks("<details>\nHidden body.\n</details>");
    let Block::Details {
        summary,
        blocks: inner,
        open,
        ..
    } = &blocks[0]
    else {
        panic!("expected Details");
    };
    assert!(!*open);
    assert!(matches!(summary.as_slice(), [Inline::Text(t)] if t == "Details"));
    assert_eq!(inner.len(), 1);
}

#[test]
fn adversarial_xss_payloads_are_neutralized_while_rust_generics_survive() {
    let payloads = [
        "<script>alert('xss')</script>",
        "<SCRIPT SRC=https://evil.example/x.js></SCRIPT>",
        "<iframe src=\"javascript:alert(1)\"></iframe>",
        "<svg/onload=alert(1)>",
        "<object data=\"javascript:alert(1)\"></object>",
        "<embed src=\"https://evil.example/x.swf\">",
        "<style>body{background:url(javascript:alert(1))}</style>",
        "<div onclick=\"alert(1)\">safe text</div>",
        "<a href=\"javascript:alert(1)\">click me</a>",
        "<!-- <script>alert(1)</script> -->",
    ];
    for payload in payloads {
        let blocks = parse_blocks(&format!("Lead {payload} tail"));
        let debug = format!("{blocks:?}");
        assert!(
            !debug.contains("alert(") && !debug.contains("onclick") && !debug.contains("onload"),
            "XSS payload leaked for {payload}: {debug}"
        );
    }

    // Multi-line block-level script/iframe/comment are completely stripped.
    let multiline = "Safe intro.\n\n<script>\nwindow.pwned = true;\n</script>\n\nSafe outro.";
    let blocks = parse_blocks(multiline);
    assert_eq!(blocks.len(), 2, "{blocks:#?}");
    assert!(!format!("{blocks:?}").contains("pwned"));

    // Plain prose angle brackets / generics stay intact as literal text.
    let prose = "Use Option<T> and packages/modules/<cap>/ without loss.";
    let blocks = parse_blocks(prose);
    let Block::Paragraph { content, .. } = &blocks[0] else {
        panic!("expected paragraph");
    };
    let text: String = content
        .iter()
        .filter_map(|i| match i {
            Inline::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert!(text.contains("Option<T>"), "{text}");
    assert!(text.contains("<cap>"), "{text}");
}

#[test]
fn page_codec_and_to_markdown_roundtrip_sanitized_html_subset() {
    let md = concat!(
        "---\ntitle: HTML Subset\n---\n\n",
        "Use <u>under</u>, <mark>hi</mark>, <kbd>Cmd</kbd>, x<sub>i</sub>, y<sup>2</sup>, ",
        "<img src=\"/img.png\" alt=\"pic\" width=\"120\" height=\"60\" />.\n\n",
        "<details open>\n<summary>More info</summary>\n\nBody paragraph.\n</details>\n"
    );
    let page = compile_document("/html", "html.mdx", md);
    let encoded = PageCodec::encode(&page).expect("encode");
    let decoded = PageCodec::decode(&encoded).expect("decode");
    assert_eq!(decoded.blocks, page.blocks);

    let rendered = render_page(&page, None, &PlainLinks);
    assert!(rendered.contains("<u>under</u>"), "{rendered}");
    assert!(rendered.contains("<mark>hi</mark>"), "{rendered}");
    assert!(rendered.contains("<kbd>Cmd</kbd>"), "{rendered}");
    assert!(rendered.contains("<sub>i</sub>"), "{rendered}");
    assert!(rendered.contains("<sup>2</sup>"), "{rendered}");
    assert!(rendered.contains("width=\"120\""), "{rendered}");
    assert!(rendered.contains("height=\"60\""), "{rendered}");
    assert!(rendered.contains("<details open>"), "{rendered}");
    assert!(rendered.contains("<summary>More info</summary>"), "{rendered}");
}

#[test]
fn self_closing_and_malformed_details_attributes_terminate_cleanly() {
    let md = concat!(
        "<details open />\n\n",
        "<details />\n\n",
        "<details = \"x\" / open>\n<summary>Title</summary>\n\nBody.\n</details>\n\n",
        "After paragraph.\n"
    );
    let page = compile_document("/details-edge", "details-edge.mdx", md);
    assert!(
        page.blocks.iter().any(|b| match b {
            Block::Paragraph { content, .. } => {
                nativeview_mdx::inline_plain_text(content).contains("After paragraph.")
            }
            _ => false,
        }),
        "self-closing <details open /> must terminate and not swallow trailing content: {:?}",
        page.blocks
    );
}
