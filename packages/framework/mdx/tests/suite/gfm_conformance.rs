//! Comprehensive CommonMark + GFM conformance test suite for `nativeview-mdx`.

use nativeview_mdx::{
    Block, DirectiveBlock, Frontmatter, Inline, MdxTableAlign, SourcePos, compile_document,
    inline_plain_text, parse_inlines,
};

#[test]
fn reference_style_links_and_images_support_full_collapsed_shortcut_and_forward_defs() {
    let doc = r#"---
title: Refs
---

See [NativeView][NV   Docs], [Collapsed][], [Shortcut], and ![App *Logo*][brand].

Unmatched [literal bracket] stays text.

> Quoted [forward ref][QREF] works too.
>
> [qref]: <https://quote.example/a b> 'Quoted Title'

```markdown
[nv docs]: https://wrong.example "Inside fence must be ignored"
```

    [shortcut]: https://indented.example "Inside indented code must be ignored"

[nv docs]: https://nativeview.org/docs "NV &amp; Docs"
[nv docs]: https://duplicate-ignored.example "Second definition must lose"
[collapsed]: https://example.org/collapsed
  "Next-line title"
[shortcut]: https://example.org/short (Paren Title)
[brand]: /assets/logo.svg "Brand Logo"
---
"#;

    let page = compile_document("/refs", "refs.mdx", doc);

    // First paragraph should contain 3 links and 1 image.
    let Block::Paragraph { content, .. } = &page.blocks[0] else {
        panic!("expected first paragraph, got {:?}", page.blocks[0]);
    };
    let links: Vec<(&str, &str, Option<&str>)> = content
        .iter()
        .filter_map(|i| match i {
            Inline::Link {
                text, url, title, ..
            } => Some((
                match text.first() {
                    Some(Inline::Text(s)) => s.as_str(),
                    _ => "",
                },
                url.as_str(),
                title.as_deref(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        links,
        vec![
            ("NativeView", "https://nativeview.org/docs", Some("NV & Docs")),
            ("Collapsed", "https://example.org/collapsed", Some("Next-line title")),
            ("Shortcut", "https://example.org/short", Some("Paren Title")),
        ]
    );

    let img = content
        .iter()
        .find_map(|i| match i {
            Inline::Image { alt, url, title, .. } => Some((alt.as_str(), url.as_str(), title.as_deref())),
            _ => None,
        })
        .expect("reference image");
    assert_eq!(img, ("App Logo", "/assets/logo.svg", Some("Brand Logo")));

    // Unmatched bracket remains plain text.
    let Block::Paragraph {
        content: p2_content, ..
    } = &page.blocks[1]
    else {
        panic!("expected second paragraph");
    };
    assert_eq!(
        inline_plain_text(p2_content),
        "Unmatched [literal bracket] stays text."
    );

    // Blockquote forward ref resolved and link def inside blockquote consumed silently.
    let bq = page
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::Blockquote { blocks, .. } => Some(blocks),
            _ => None,
        })
        .expect("blockquote");
    assert_eq!(bq.len(), 1);
    let Block::Paragraph { content: q_inlines, .. } = &bq[0] else {
        panic!("expected paragraph in blockquote");
    };
    assert!(q_inlines.iter().any(|i| matches!(
        i,
        Inline::Link { url, title, .. }
            if url == "https://quote.example/a b" && title.as_deref() == Some("Quoted Title")
    )));

    // Trailing `---` after link reference definitions must be ThematicBreak (NOT Setext H2!).
    assert!(matches!(
        page.blocks.last(),
        Some(Block::ThematicBreak { .. })
    ));
}

#[test]
fn link_def_next_line_title_rollback_and_paragraph_non_interruption() {
    let doc = r#"A paragraph line
[not-a-def]: https://ignored.example

[ok]: https://ok.example
"Not a title" trailing text

Use [ok] and [not-a-def].
"#;

    let page = compile_document("/rollback", "rollback.mdx", doc);
    // Paragraph 1 contains `[not-a-def]: ...` as literal text (defs cannot interrupt paragraphs).
    assert!(matches!(page.blocks[0], Block::Paragraph { .. }));
    // `"Not a title" trailing text` rolled back into its own paragraph after `[ok]`.
    let Block::Paragraph { content: rolled, .. } = &page.blocks[1] else {
        panic!("expected rolled-back paragraph, got {:?}", page.blocks);
    };
    assert_eq!(inline_plain_text(rolled), "\"Not a title\" trailing text");

    // `[ok]` resolves with `title: None`; `[not-a-def]` stays text.
    let Block::Paragraph { content: last, .. } = &page.blocks[2] else {
        panic!("expected final paragraph");
    };
    assert!(last.iter().any(|i| matches!(
        i,
        Inline::Link { url, title: None, .. } if url == "https://ok.example"
    )));
    assert!(!last.iter().any(|i| matches!(
        i,
        Inline::Link { url, .. } if url == "https://ignored.example"
    )));
}

#[test]
fn setext_headings_respect_frontmatter_thematic_breaks_and_multiline_text() {
    let doc = r#"---
title: Frontmatter Title
---

Main Heading
============

Sub
Heading
---

---

Paragraph before break
- - -

Not setext
    ===
"#;

    let page = compile_document("/setext", "setext.mdx", doc);
    assert_eq!(page.title, "Frontmatter Title");

    assert!(matches!(
        &page.blocks[0],
        Block::Heading { level: 1, text, id, .. } if text == "Main Heading" && id == "main-heading"
    ));
    assert!(matches!(
        &page.blocks[1],
        Block::Heading { level: 2, text, id, .. } if text == "Sub\nHeading" && id == "sub-heading"
    ));
    assert!(matches!(&page.blocks[2], Block::ThematicBreak { .. }));
    assert!(matches!(&page.blocks[3], Block::Paragraph { .. }));
    assert!(matches!(&page.blocks[4], Block::ThematicBreak { .. }));
    // `    ===` is 4-space indented so it is a lazy paragraph line, not a Setext underline.
    assert!(matches!(&page.blocks[5], Block::Paragraph { .. }));

    assert_eq!(page.toc.len(), 2);
    assert_eq!(page.toc[0].level, 1);
    assert_eq!(page.toc[1].level, 2);
}

#[test]
fn indented_code_blocks_and_nested_lists_coexist_per_commonmark() {
    let doc = r#"    # Not a heading
    let a = 1;

        let b = 2;

Paragraph continues
    not an indented code block

- outer item
  - nested level 2
    - nested level 3

      second paragraph inside level 3

          indented code inside level 3

- sibling after blank line

  ```rust
  fn inside_list() {

      let keep_blank = true;
  }
  ```

* new list because delimiter changed

5. ordered starting at five
6. sixth

7) new ordered list with paren delimiter

The year was
1986. Not a list interruption.
"#;

    let page = compile_document("/indented", "indented.mdx", doc);

    // Block 0: indented code block preserving extra 4 spaces and internal blank line.
    let Block::CodeBlock(cb) = &page.blocks[0] else {
        panic!("expected indented CodeBlock, got {:?}", page.blocks[0]);
    };
    assert_eq!(cb.lang, None);
    assert_eq!(cb.code, "# Not a heading\nlet a = 1;\n\n    let b = 2;");

    // Block 1: paragraph with 4-space continuation line (not interrupted).
    assert!(matches!(page.blocks[1], Block::Paragraph { .. }));

    // Block 2: `-` list with 3 levels of nesting, indented code inside level 3, and fenced code with blank line.
    let Block::List {
        ordered: false,
        items,
        ..
    } = &page.blocks[2]
    else {
        panic!("expected unordered list at blocks[2], got {:?}", page.blocks[2]);
    };
    assert_eq!(items.len(), 2);
    let level2 = items[0]
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::List { items, .. } => Some(items),
            _ => None,
        })
        .expect("level 2 list");
    let level3 = level2[0]
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::List { items, .. } => Some(items),
            _ => None,
        })
        .expect("level 3 list");
    assert!(
        level3[0].blocks.iter().any(|b| matches!(
            b,
            Block::Paragraph { content, .. }
                if inline_plain_text(content) == "second paragraph inside level 3"
        )),
        "expected second paragraph at col 6 inside level 3 item, got {:?}",
        level3[0].blocks
    );
    assert!(
        level3[0]
            .blocks
            .iter()
            .any(|b| matches!(b, Block::CodeBlock(c) if c.code == "indented code inside level 3")),
        "expected indented code at col 10 inside level 3 item, got {:?}",
        level3[0].blocks
    );
    assert!(
        items[1]
            .blocks
            .iter()
            .any(|b| matches!(b, Block::CodeBlock(c) if c.code.contains("keep_blank"))),
        "expected fenced code block with internal blank line inside list item"
    );

    // Block 3: `*` list separated from `-` list.
    assert!(matches!(
        &page.blocks[3],
        Block::List { ordered: false, items, .. } if items.len() == 1
    ));

    // Block 4: `5.` ordered list with `start == 5`.
    assert!(matches!(
        &page.blocks[4],
        Block::List { ordered: true, start: 5, items, .. } if items.len() == 2
    ));

    // Block 5: `7)` ordered list separated by delimiter change.
    assert!(matches!(
        &page.blocks[5],
        Block::List { ordered: true, start: 7, items, .. } if items.len() == 1
    ));

    // Block 6: `1986.` does NOT interrupt paragraph.
    assert!(matches!(&page.blocks[6], Block::Paragraph { .. }));
}

#[test]
fn nested_blockquotes_tabs_and_lazy_continuation() {
    let doc = "> Outer line 1\nlazy continuation\n>\n> > Nested quote\n> > - item in nested quote\n";
    let page = compile_document("/quotes", "quotes.mdx", doc);
    assert_eq!(page.blocks.len(), 1);
    let Block::Blockquote { blocks, .. } = &page.blocks[0] else {
        panic!("expected outer blockquote");
    };
    assert_eq!(blocks.len(), 2);
    let Block::Paragraph { content, .. } = &blocks[0] else {
        panic!("expected paragraph in outer quote");
    };
    assert_eq!(inline_plain_text(content), "Outer line 1\nlazy continuation");

    let Block::Blockquote { blocks: inner, .. } = &blocks[1] else {
        panic!("expected nested blockquote");
    };
    assert!(inner.iter().any(|b| matches!(b, Block::List { .. })));
}

#[test]
fn gfm_tables_handle_pipes_in_code_spans_escapes_ragged_rows_and_column_mismatch() {
    let doc = r#"| Expr | Escaped | Note |
| :--- | :---: | ---: |
| `a | b` | foo \| bar | ok |
| `` a | `b` `` | `x \| y` | multi |
| path \\| split | extra | ignored |
| short |

| Mismatch A | Mismatch B |
| --- |
"#;

    let page = compile_document("/tables", "tables.mdx", doc);
    let Block::Table {
        alignments,
        headers,
        rows,
        ..
    } = &page.blocks[0]
    else {
        panic!("expected GFM table, got {:?}", page.blocks[0]);
    };
    assert_eq!(
        alignments,
        &vec![MdxTableAlign::Left, MdxTableAlign::Center, MdxTableAlign::Right]
    );
    assert_eq!(headers.len(), 3);
    assert_eq!(rows.len(), 4);

    // Row 0: `` `a | b` `` stays in cell 0, `foo \| bar` unescapes to `foo | bar` in cell 1.
    assert_eq!(rows[0][0], vec![Inline::Code("a | b".to_string())]);
    assert_eq!(inline_plain_text(&rows[0][1]), "foo | bar");
    assert_eq!(inline_plain_text(&rows[0][2]), "ok");

    // Row 1: multi-backtick `` ``a | `b` `` `` and escaped pipe inside code span `` `x \| y` ``.
    assert_eq!(rows[1][0], vec![Inline::Code("a | `b`".to_string())]);
    assert_eq!(rows[1][1], vec![Inline::Code("x | y".to_string())]);

    // Row 2: `\\|` produces backslash in cell 0 and splits into cell 1 (`split`), truncating excess cell 3.
    assert_eq!(rows[2].len(), 3);
    assert_eq!(inline_plain_text(&rows[2][0]), "path \\");
    assert_eq!(inline_plain_text(&rows[2][1]), "split");
    assert_eq!(inline_plain_text(&rows[2][2]), "extra");

    // Row 3: short row padded to 3 columns with empty inline vectors.
    assert_eq!(rows[3].len(), 3);
    assert_eq!(inline_plain_text(&rows[3][0]), "short");
    assert!(rows[3][1].is_empty());
    assert!(rows[3][2].is_empty());

    // Mismatched header/delimiter column count MUST NOT parse as a Table.
    assert!(matches!(page.blocks[1], Block::Paragraph { .. }));
}

#[test]
fn gfm_task_lists_work_on_unordered_and_ordered_lists() {
    let doc = "- [ ] todo\n- [x] done\n- [X] ALSO DONE\n\n1. [x] ordered done\n2. [ ] ordered todo\n";
    let page = compile_document("/tasks", "tasks.mdx", doc);
    let Block::List {
        ordered: false,
        items: ul,
        ..
    } = &page.blocks[0]
    else {
        panic!("expected unordered task list");
    };
    assert_eq!(
        ul.iter().map(|i| i.checked).collect::<Vec<_>>(),
        vec![Some(false), Some(true), Some(true)]
    );

    let Block::List {
        ordered: true,
        items: ol,
        ..
    } = &page.blocks[1]
    else {
        panic!("expected ordered task list");
    };
    assert_eq!(
        ol.iter().map(|i| i.checked).collect::<Vec<_>>(),
        vec![Some(true), Some(false)]
    );
}

#[test]
fn gfm_autolink_literals_strikethrough_emphasis_escapes_and_html_entities() {
    let fm = Frontmatter::default();
    let src = concat!(
        "Visit (https://en.wikipedia.org/wiki/Rust_(programming_language)) and www.example.com/path. ",
        "Email hello@nativeview.org or <team@nativeview.org>! ",
        "~one~ and ~~two~~ and ~~~three~~~ plus ***bold italic*** and *a **b** c* and foo_bar_baz. ",
        "Entities: &amp; &lt; &gt; &quot; &apos; &nbsp; &mdash; &#65; &#x1F600; &#0; `&amp;` ",
        "Escaped \\*star\\* line1   \nline2"
    );
    let inlines = parse_inlines(src, SourcePos::default(), &fm);

    let autolinks: Vec<&str> = inlines
        .iter()
        .filter_map(|i| match i {
            Inline::Autolink { url, .. } => Some(url.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        autolinks,
        vec![
            "https://en.wikipedia.org/wiki/Rust_(programming_language)",
            "http://www.example.com/path",
            "mailto:hello@nativeview.org",
            "mailto:team@nativeview.org",
        ]
    );

    let strikes: Vec<String> = inlines
        .iter()
        .filter_map(|i| match i {
            Inline::Strikethrough(c) => Some(inline_plain_text(c)),
            _ => None,
        })
        .collect();
    assert_eq!(strikes, vec!["one", "two"]);

    assert!(inlines.iter().any(|i| matches!(
        i,
        Inline::Strong(inner) if matches!(inner.as_slice(), [Inline::Emphasis(_)])
    )));
    assert!(inlines.iter().any(|i| matches!(
        i,
        Inline::Emphasis(inner) if inner.iter().any(|c| matches!(c, Inline::Strong(_)))
    )));
    assert!(inlines.iter().any(|i| matches!(i, Inline::HardBreak)));
    assert!(inlines.iter().any(|i| matches!(i, Inline::Code(c) if c == "&amp;")));

    let plain = inline_plain_text(&inlines);
    assert!(plain.contains("~~~three~~~"));
    assert!(plain.contains("foo_bar_baz"));
    assert!(plain.contains("& < > \" ' \u{00A0} — A 😀 \u{FFFD}"));
    assert!(plain.contains("Escaped *star*"));
}

#[test]
fn utf8_backslash_inside_emphasis_strikethrough_and_links_never_panics() {
    let fm = Frontmatter::default();
    let inlines = parse_inlines(
        r#"*\é* **\🚀** ~\é~ ~~\🚀~~ [\é](https://example.org/\é "\🚀")"#,
        SourcePos::default(),
        &fm,
    );
    assert!(inlines.iter().any(|i| matches!(i, Inline::Emphasis(c) if inline_plain_text(c) == "\\é")));
    assert!(inlines.iter().any(|i| matches!(i, Inline::Strong(c) if inline_plain_text(c) == "\\🚀")));
    assert!(inlines.iter().any(|i| matches!(i, Inline::Strikethrough(c) if inline_plain_text(c) == "\\é")));
    assert!(inlines.iter().any(|i| matches!(i, Inline::Strikethrough(c) if inline_plain_text(c) == "\\🚀")));
    assert!(inlines.iter().any(|i| matches!(
        i,
        Inline::Link { text, url, title, .. }
            if inline_plain_text(text) == "\\é"
                && url == "https://example.org/\\é"
                && title.as_deref() == Some("\\🚀")
    )));

    // `<...>` destination must reject `\\\n` newline per CommonMark §6.3.
    let bad_nl = parse_inlines("[a](<https://example.org/\\\nb>)", SourcePos::default(), &fm);
    assert!(!bad_nl.iter().any(|i| matches!(i, Inline::Link { .. })));
}

#[test]
fn indented_mdx_components_and_directives_preserve_children_without_turning_into_code_blocks() {
    let doc = r#"<Card title="Outer">
    <Badge label="FourSpaceChild" />
</Card>

<Outer>
  <Inner>
    <Badge label="NestedChild" />
  </Inner>
</Outer>

<Card title="WithRealCode">
    Regular paragraph.

        intentional_indented_code()
</Card>

:::callout{kind="info"}
    Indented directive paragraph.
:::
"#;
    let page = compile_document("/jsx-indent", "jsx-indent.mdx", doc);

    // 4-space child inside <Card> parses as Component("Badge"), NOT CodeBlock.
    let Block::Component(card) = &page.blocks[0] else {
        panic!("expected Card component, got {:?}", page.blocks[0]);
    };
    assert!(
        matches!(card.children.as_slice(), [Block::Component(b)] if b.name == "Badge"),
        "expected Badge child, got {:?}",
        card.children
    );

    // 2-level 2-space nested JSX (<Outer> -> <Inner> -> <Badge />).
    let Block::Component(outer) = &page.blocks[1] else {
        panic!("expected Outer component");
    };
    let [Block::Component(inner)] = outer.children.as_slice() else {
        panic!("expected Inner component, got {:?}", outer.children);
    };
    assert_eq!(inner.name, "Inner");
    assert!(
        matches!(inner.children.as_slice(), [Block::Component(b)] if b.name == "Badge"),
        "expected nested Badge, got {:?}",
        inner.children
    );

    // Deeper relative indentation inside a 4-space component still produces CodeBlock.
    let Block::Component(with_code) = &page.blocks[2] else {
        panic!("expected WithRealCode component");
    };
    assert!(matches!(with_code.children[0], Block::Paragraph { .. }));
    assert!(matches!(
        &with_code.children[1],
        Block::CodeBlock(cb) if cb.code == "intentional_indented_code()"
    ));

    // Indented directive body parses as Paragraph, NOT CodeBlock.
    let Block::Directive(DirectiveBlock::Callout { blocks, .. }) = &page.blocks[3] else {
        panic!("expected Callout directive");
    };
    assert!(matches!(
        blocks.as_slice(),
        [Block::Paragraph { content, .. }] if inline_plain_text(content) == "Indented directive paragraph."
    ));
}
