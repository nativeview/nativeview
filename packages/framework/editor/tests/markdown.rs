use nativeview_crdt::text::{MarkExpand, MarkKind};
use nativeview_editor::{Fragment, HtmlBlock, HtmlMark, HtmlRules};
const LEVEL: u16 = 1;
const MARKER: u16 = 2;
const CHECKED: u16 = 3;
const LANGUAGE: u16 = 4;
fn rules() -> HtmlRules {
    let mut r = HtmlRules::new("p")
        .with_level(LEVEL)
        .with_marker(MARKER)
        .with_checked(CHECKED)
        .with_language(LANGUAGE)
        .with_block(HtmlBlock::ListItem { numbered: true }, "ol")
        .with_block(HtmlBlock::ListItem { numbered: false }, "ul")
        .with_block(HtmlBlock::Quote, "quote")
        .with_block(HtmlBlock::Code, "code")
        .with_block(HtmlBlock::Divider, "hr");
    for i in 1..=6 {
        r = r.with_block(HtmlBlock::Heading(i), format!("h{i}"));
    }
    for (i, m) in [
        HtmlMark::Bold,
        HtmlMark::Italic,
        HtmlMark::Strikethrough,
        HtmlMark::Code,
        HtmlMark::Link,
        HtmlMark::Underline,
    ]
    .into_iter()
    .enumerate()
    {
        r = r.with_mark(m, MarkKind::new(i as u16 + 1, MarkExpand::None));
    }
    r
}
fn roundtrip(r: &HtmlRules, s: &str) -> Fragment {
    let f = r.from_markdown(s);
    let out = r.to_markdown(&f);
    let again = r.from_markdown(&out);
    assert_eq!(again, f, "{s:?} -> {out:?}");
    assert_eq!(r.to_markdown(&again), out);
    f
}
#[test]
fn blocks_and_marks() {
    let r = rules();
    let f = roundtrip(
        &r,
        "# a\n## b\n### c\n#### d\n##### e\n###### f\n\n**bold _and_** ~~strike~~ `code` [**中文**](https://a/b_(c))\n\n> مرحبا\n> שלום\n\n---",
    );
    let kinds: Vec<_> = f.blocks.iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(
        kinds,
        ["h1", "h2", "h3", "h4", "h5", "h6", "p", "quote", "hr"]
    );
    let body = &f.blocks[6].text;
    assert_eq!(body.as_str(), "bold and strike code 中文");
    assert_eq!(body.marks().count(), 6);
    assert_eq!(f.blocks[7].text.as_str(), "مرحبا\nשלום");
}
#[test]
fn list_attributes_and_code_fences() {
    let f = roundtrip(
        &rules(),
        "3. one\n   - [x] two\n     * [ ] three\n4. four\n\n````rust\nlet a = \"```\";\n\n````",
    );
    let b = &f.blocks;
    assert_eq!(b.len(), 5);
    assert_eq!(b[0].attributes[&MARKER], "3.");
    assert_eq!(b[1].attributes[&CHECKED], "true");
    assert_eq!(b[2].attributes[&CHECKED], "false");
    assert_eq!(b[2].attributes[&LEVEL], "2");
    assert_eq!(b[3].text.as_str(), "four");
    assert_eq!(b[4].attributes[&LANGUAGE], "rust");
    assert_eq!(b[4].text.as_str(), "let a = \"```\";\n");
}
#[test]
fn table_fallback_and_unsafe_links() {
    let f = roundtrip(
        &rules(),
        "| A | B |\n|:--|--:|\n| **a** | b\\|c |\n\n[keep](JaVaScRiPt:alert(1)) [also](java&#x73;cript:evil)",
    );
    assert_eq!(f.blocks[0].text.as_str(), "A\tB");
    assert_eq!(f.blocks[1].text.as_str(), "a\tb|c");
    assert_eq!(f.blocks[1].text.marks().count(), 1);
    assert_eq!(f.blocks[2].text.as_str(), "keep also");
    assert_eq!(f.blocks[2].text.marks().count(), 0);
}

#[test]
fn hostile_and_truncated_sources_stay_bounded_and_keep_literals() {
    let r = rules();
    for s in [
        "###too many#x\n####### level 7".to_owned(),
        "~~~rust\nlet code = ```;\nnot closed".to_owned(),
        format!("{} title", "#".repeat(100_000)),
        format!("{} text", "> ".repeat(20_000)),
        format!("{}orphan", "[".repeat(20_000)),
        format!("{} *unclosed* 🦀", "_".repeat(50_000)),
        "空\0a\u{1}b \u{2029} <script>keep</script> &amp; &#xD800;".to_owned(),
    ] {
        let f = roundtrip(&r, &s);
        assert!(f.blocks.iter().any(|b| !b.text.as_str().is_empty()));
    }
    let source = (0..128)
        .map(|i| format!("{}- n{i}", "  ".repeat(i)))
        .collect::<Vec<_>>()
        .join("\n");
    let f = roundtrip(&r, &source);
    assert_eq!(f.blocks.len(), 128);
    assert_eq!(f.blocks.last().unwrap().attributes[&LEVEL], "32");
    let lossy = r.from_markdown_utf16(&[0xD800, 0x4E2D, 0xDC00, 0xD83D, 0xDE80]);
    assert_eq!(lossy.blocks[0].text.as_str(), "�中�🚀");
}

#[test]
fn escapes_combining_rtl_crossing_marks_and_embedded_ticks() {
    let r = rules();
    for s in [
        "أهلاً **e\u{301}日🙂 _مرحبا_** שלום",
        "a ***b*** ~~c~~ <u>d</u> __bold__ _em_",
        "a `` a`b `` plus `*` and <code> \\* </code>",
        "Hello\\\n\\# literal\\\n\\- item\\\n1\\. list",
        "Title\n==\n\nSubtitle\n---\n\n***",
        "[a &amp; b](<https://a/b?x=3&amp;f=1>)",
        "> **Hello**\n> world\n\n> repeated",
        "- [x] ok\n  continued\n  2. ordered\n     - text\n- [ ] pending",
        "a \\*literal\\* \\{braces\\} \\[link\\] \\_ \\| \\~ \\! \\# \\\\",
        "&#32;space &#9;tab\n\n<p></p>\n\n# multi<br>line",
        "```\n\n\n```\n\n~~~text\nabc\n~~~",
    ] {
        roundtrip(&r, s);
    }
    let f = roundtrip(&r, "***strong and emphasized***");
    assert_eq!(f.blocks[0].text.marks().count(), 2);
    let f = roundtrip(&r, "`` a`b ``");
    assert_eq!(f.blocks[0].text.as_str(), "a`b");
    assert_eq!(f.blocks[0].text.marks().count(), 1);
}

#[test]
fn preserving_text_even_without_any_schema_extensions() {
    let f = roundtrip(
        &HtmlRules::new("p"),
        "## title\n\n8. **a**\n- [x] done\n\n> 中文\n\n```js\n*literal*\n```\n\n---",
    );
    let text: Vec<_> = f.blocks.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(
        text,
        ["title", "8. a", "• [x] done", "中文", "*literal*", "---"]
    );
}

#[test]
fn custom_rich_text_to_markdown_preserves_whitespace_and_marks() {
    use nativeview_crdt::CrdtValue;
    use nativeview_editor::{FragmentBlock, RichText};
    let r = rules();
    let rich = RichText::new("abc def ghi")
        .with_mark(
            0..7,
            MarkKind::new(1, MarkExpand::None),
            CrdtValue::Bool(true),
        )
        .with_mark(
            4..11,
            MarkKind::new(2, MarkExpand::None),
            CrdtValue::Bool(true),
        );
    let fragment = Fragment {
        blocks: vec![
            FragmentBlock {
                kind: "p".into(),
                text: rich,
                ..Default::default()
            },
            FragmentBlock {
                kind: "p".into(),
                text: "\t  a\n\nb\n".into(),
                ..Default::default()
            },
            FragmentBlock {
                kind: "p".into(),
                ..Default::default()
            },
        ],
    };
    let text = r.to_markdown(&fragment);
    assert_eq!(r.from_markdown(&text), fragment, "{text:?}");
}

#[test]
fn links_are_checked_after_unescaping_and_never_switch_on_at_export() {
    let r = rules();
    for bad in [
        "javascript:alert(1)",
        "JaVaScRiPt:alert(2)",
        "data:text/html,hi",
        "java&#x09;script:hi",
        "&#106;avascript:hi",
        "java&#x73;cript:evil",
        "vbscript:test",
    ] {
        let f = roundtrip(&r, &format!("[safe words](<{bad}>)"));
        assert_eq!(f.blocks[0].text.as_str(), "safe words");
        assert_eq!(f.blocks[0].text.marks().count(), 0);
    }
    let f = roundtrip(
        &r,
        "[a](https://foo.org/a_(b)) [b](mailto:a@example.com) [c](/relative)",
    );
    assert_eq!(f.blocks[0].text.marks().count(), 3);
}

#[test]
fn mixed_unicode_and_punctuation_keep_all_text_across_round_trips() {
    let rules = rules();
    let mut seed = 139u32;
    let alphabet = [
        "A", "🙂", "e\u{301}", "أ", "*", "~~", "**", "_", "_", "\\", "&", "<", "&gt;", "[", "]",
        "(", ")", "\t", " ", "#", "|", "`", "``", "\n", "-", "9.", ">", "𐐒", "中", "<br>", "!",
        "\u{2029}", "\0",
    ];
    for _ in 0..1000 {
        let mut source = String::new();
        for _ in 0..32 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            source.push_str(alphabet[((seed >> 8) as usize) % alphabet.len()]);
        }
        let f = roundtrip(&rules, &source);
        for b in f.blocks {
            for (range, _, _) in b.text.marks() {
                assert!(b.text.as_str().get(range).is_some());
            }
        }
    }
}

#[test]
fn angled_link_destination_rejects_unescaped_open_angle_and_newlines() {
    let r = rules();
    for bad in ["[x](<a<b>)", "[x](<a\nb>)", "[x](<a\rb>)"] {
        let f = r.from_markdown(bad);
        assert_eq!(f.blocks[0].text.marks().count(), 0, "{bad:?}");
    }
    let escaped = r.from_markdown(r"[x](<https://a/b\<c>)");
    assert_eq!(escaped.blocks[0].text.marks().count(), 1);
    let dos = format!("[{}", "](<".repeat(50_000));
    let f = r.from_markdown(&dos);
    assert_eq!(f.blocks[0].text.as_str(), dos);
    assert_eq!(f.blocks[0].text.marks().count(), 0);
}

#[test]
fn gfm_table_rejects_excessive_columns_and_pads_zero_cell_rows() {
    let r = rules();
    // 0-cell "|" row in a 3-column table must emit columns-1 (2) tabs, not columns (3).
    let table = r.from_markdown("| A | B | C |\n|---|---|---|\n|\n| x |");
    assert_eq!(table.blocks.len(), 3);
    assert_eq!(table.blocks[0].text.as_str(), "A\tB\tC");
    assert_eq!(table.blocks[1].text.as_str(), "\t\t");
    assert_eq!(table.blocks[2].text.as_str(), "x\t\t");

    let one_col = r.from_markdown("| A |\n|---|\n|");
    assert_eq!(one_col.blocks.len(), 2);
    assert_eq!(one_col.blocks[1].text.as_str(), "");

    // Wide table exceeding MAX_COLUMNS (256) is rejected as a table to prevent O(N^2) memory DoS.
    let cols = 300;
    let header = format!("{}|", "| a ".repeat(cols));
    let sep = format!("{}|", "| - ".repeat(cols));
    let body = "|\n".repeat(400);
    let src = format!("{header}\n{sep}\n{body}");
    let wide = r.from_markdown(&src);
    let total_bytes: usize = wide.blocks.iter().map(|b| b.text.as_str().len()).sum();
    assert!(
        total_bytes <= src.len() * 2,
        "wide table amplified {total_bytes} bytes from {} bytes",
        src.len()
    );
}

#[test]
fn escaped_backtick_before_code_span_and_trailing_backslash_roundtrip() {
    use nativeview_crdt::CrdtValue;
    use nativeview_editor::{FragmentBlock, RichText};
    let r = rules();
    let code = MarkKind::new(4, MarkExpand::None);

    let f = roundtrip(&r, r"\``code`");
    assert_eq!(f.blocks[0].text.as_str(), "`code");
    let marks: Vec<_> = f.blocks[0].text.marks().collect();
    assert_eq!(marks, [(1..5, code, &CrdtValue::Bool(true))]);

    let fragment = Fragment {
        blocks: vec![
            FragmentBlock {
                kind: "p".into(),
                text: RichText::new("`a").with_mark(1..2, code, CrdtValue::Bool(true)),
                ..Default::default()
            },
            FragmentBlock {
                kind: "p".into(),
                text: RichText::new(r"foo\").with_mark(0..4, code, CrdtValue::Bool(true)),
                ..Default::default()
            },
        ],
    };
    let md = r.to_markdown(&fragment);
    assert_eq!(r.from_markdown(&md), fragment, "{md:?}");

    let literal = r.from_markdown(r"\`a`");
    assert_eq!(literal.blocks[0].text.as_str(), "`a`");
    assert_eq!(literal.blocks[0].text.marks().count(), 0);
}

#[test]
fn heading_trailing_whitespace_and_marks_roundtrip_losslessly() {
    use nativeview_crdt::CrdtValue;
    use nativeview_editor::{FragmentBlock, RichText};
    let r = rules();
    let bold = MarkKind::new(1, MarkExpand::None);
    for text in [
        RichText::new("hello "),
        RichText::new("hello   "),
        RichText::new("hello\t"),
        RichText::new("hello \t "),
        RichText::new("  "),
        RichText::new("hello ").with_mark(0..5, bold, CrdtValue::Bool(true)),
        RichText::new("hello ").with_mark(0..6, bold, CrdtValue::Bool(true)),
        RichText::new("hello ").with_mark(5..6, bold, CrdtValue::Bool(true)),
    ] {
        let fragment = Fragment {
            blocks: vec![FragmentBlock {
                kind: "h1".into(),
                text,
                ..Default::default()
            }],
        };
        let md = r.to_markdown(&fragment);
        let parsed = r.from_markdown(&md);
        assert_eq!(parsed, fragment, "{md:?}");
        assert_eq!(r.to_markdown(&parsed), md);
    }
}

#[test]
fn link_url_trims_outer_whitespace_and_rejects_scheme_control_or_whitespace() {
    use nativeview_crdt::CrdtValue;
    let r = rules();
    let link = MarkKind::new(5, MarkExpand::None);

    let trimmed = roundtrip(&r, "[x](<  https://example.com  >)");
    assert_eq!(trimmed.blocks[0].text.as_str(), "x");
    let marks: Vec<_> = trimmed.blocks[0].text.marks().collect();
    assert_eq!(
        marks,
        [(
            0..1,
            link,
            &CrdtValue::Utf8("https://example.com".to_owned())
        )]
    );

    for bad in [
        "[x](<ht&#x09;tps://example.com>)",
        "[x](<ht tps://example.com>)",
        "[x](<&#x00;https://example.com>)",
        "[x](<  javascript:alert(1)>)",
        "[x](<java&#x09;script:alert(1)>)",
    ] {
        let f = r.from_markdown(bad);
        assert_eq!(f.blocks[0].text.as_str(), "x", "{bad:?}");
        assert_eq!(f.blocks[0].text.marks().count(), 0, "{bad:?}");
    }
}

#[test]
fn nested_literal_brackets_inside_markdown_link_text() {
    use nativeview_crdt::CrdtValue;
    let r = rules();
    let link = MarkKind::new(5, MarkExpand::None);
    let url = CrdtValue::Utf8("https://example.com".to_owned());

    for (src, expected) in [
        ("[a [b] c](https://example.com)", "a [b] c"),
        ("[a [b] [c] d](https://example.com)", "a [b] [c] d"),
        ("[a [b [c] d] e](https://example.com)", "a [b [c] d] e"),
    ] {
        let f = roundtrip(&r, src);
        assert_eq!(f.blocks[0].text.as_str(), expected, "{src:?}");
        let marks: Vec<_> = f.blocks[0].text.marks().collect();
        assert_eq!(marks, [(0..expected.len(), link, &url)], "{src:?}");
    }

    // Overflowed `[` inside a closed emphasis scope must not leak excess_links into a later link.
    let overflow = format!("*a {} b* [ok](https://example.com)", "[".repeat(35));
    let f = roundtrip(&r, &overflow);
    let ok_start = f.blocks[0].text.as_str().rfind("ok").unwrap();
    assert!(
        f.blocks[0]
            .text
            .marks()
            .any(|(range, kind, val)| range == (ok_start..ok_start + 2) && kind == link && val == &url),
        "expected [ok] link after truncated excess brackets: {:?}",
        f.blocks[0].text
    );
}
