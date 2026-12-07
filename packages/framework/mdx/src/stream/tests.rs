//! Exhaustive unit & equivalence tests for `StreamingMarkdownParser`.

use crate::ast::{Block, Frontmatter, Inline};
use crate::parser::parse_markdown_body;
use crate::stream::{StreamOptions, StreamingMarkdownParser};

const RICH_DOC: &str = r#"# Streaming Title

Welcome to **incremental** *CommonMark* with ~~strike~~ and `inline_code`.

Setext Subtitle
---------------

> Outer quote
> > Nested quote with [RefLink][ref-1]

| Engine | Mode | Latency |
| :--- | :---: | ---: |
| Skia | Metal | `0.4ms` |
| Web | DOM | `0.5ms` |

```rust title="stream.rs"
pub fn tick(x: u32) -> u32 {
    x + 1
}
```

- [x] First task
  - Nested bullet
- [ ] Second task

    // Indented code block
    let answer = 42;

:::callout{kind="info" title="Streamed"}
Directive content inside a streamed doc.
:::

---

[ref-1]: https://nativeview.org/docs "NativeView"
"#;

#[test]
fn streaming_chunks_of_various_sizes_match_full_parse_bit_for_bit() {
    let fm = Frontmatter::default();
    let expected = parse_markdown_body(RICH_DOC, 1, &fm, "/stream");

    for chunk_size in [1usize, 3, 7, 19, 64, 256, RICH_DOC.len()] {
        let mut parser = StreamingMarkdownParser::with_frontmatter(
            fm.clone(),
            "/stream",
            StreamOptions::default(),
        );
        let mut cursor = 0usize;
        while cursor < RICH_DOC.len() {
            let mut next = (cursor + chunk_size).min(RICH_DOC.len());
            while !RICH_DOC.is_char_boundary(next) {
                next += 1;
            }
            let _ = parser.push_chunk(&RICH_DOC[cursor..next]);
            cursor = next;
        }
        let body = parser.into_parsed_body();
        assert_eq!(body.blocks, expected.blocks, "blocks mismatch for chunk_size={chunk_size}");
        assert_eq!(body.toc, expected.toc, "toc mismatch for chunk_size={chunk_size}");
        assert_eq!(body.live_blocks, expected.live_blocks, "live_blocks mismatch for chunk_size={chunk_size}");
        assert_eq!(body.plain_text, expected.plain_text, "plain_text mismatch for chunk_size={chunk_size}");
    }
}

#[test]
fn committed_prefix_grows_monotonically_without_invalidation_when_no_late_link_defs() {
    let mut parser = StreamingMarkdownParser::new();

    let d1 = parser.push_chunk("# Heading One\n");
    assert_eq!(d1.committed_range, 0..1);
    assert!(!d1.committed_invalidated);
    assert!(parser.tail().is_empty());

    let d2 = parser.push_chunk("Streaming **bold");
    assert_eq!(d2.committed_range, 1..1);
    assert!(!d2.committed_invalidated);
    assert!(d2.tail_changed);
    assert_eq!(parser.tail().len(), 1);
    // Active tail auto-closes `**bold` into `Inline::Strong`!
    match &parser.tail()[0] {
        Block::Paragraph { content, .. } => {
            assert!(content.iter().any(|i| matches!(i, Inline::Strong(_))));
        }
        other => panic!("expected Paragraph tail, got {other:?}"),
    }

    let d3 = parser.push_chunk(" text**.\n\n");
    assert_eq!(d3.committed_range, 1..2);
    assert!(!d3.committed_invalidated);
    assert!(parser.tail().is_empty());

    let d4 = parser.push_chunk("```rust\nfn main() {}\n```\n");
    assert_eq!(d4.committed_range, 2..3);
    assert!(!d4.committed_invalidated);
    assert!(matches!(parser.committed()[2], Block::CodeBlock(_)));

    let df = parser.finish();
    assert_eq!(df.committed_range, 3..3);
    assert!(!df.committed_invalidated);
    assert!(parser.is_finished());
}

#[test]
fn setext_heading_promotion_keeps_paragraph_in_tail_until_underline_or_blank() {
    let mut parser = StreamingMarkdownParser::new();

    // First line ending in `\n` must stay in tail because next line could be `===` or `---`.
    let d1 = parser.push_chunk("Pending Heading\n");
    assert!(d1.committed_range.is_empty());
    assert_eq!(parser.committed().len(), 0);
    assert_eq!(parser.tail().len(), 1);
    assert!(matches!(parser.tail()[0], Block::Paragraph { .. }));

    // Setext underline promotes the pending paragraph to Heading(level = 1) and commits cleanly!
    let d2 = parser.push_chunk("===============\n");
    assert_eq!(d2.committed_range, 0..1);
    assert!(parser.tail().is_empty());
    assert!(matches!(
        parser.committed()[0],
        Block::Heading { level: 1, .. }
    ));
}

#[test]
fn deferred_code_highlighting_skips_tail_until_fence_commits() {
    let mut parser = StreamingMarkdownParser::with_options(StreamOptions {
        close_unclosed_inlines: true,
        highlight_streaming_code: false,
    });

    let _ = parser.push_chunk("```rust\nlet x = 1;\n");
    assert!(parser.committed().is_empty());
    assert_eq!(parser.tail().len(), 1);
    match &parser.tail()[0] {
        Block::CodeBlock(cb) => assert!(cb.highlighted.is_empty(), "tail must skip highlight"),
        other => panic!("expected CodeBlock tail, got {other:?}"),
    }

    let d = parser.push_chunk("```\n");
    assert_eq!(d.committed_range, 0..1);
    match &parser.committed()[0] {
        Block::CodeBlock(cb) => assert!(!cb.highlighted.is_empty(), "committed fence must highlight"),
        other => panic!("expected committed CodeBlock, got {other:?}"),
    }
}

#[test]
fn late_reference_link_definition_re_resolves_earlier_committed_block() {
    let mut parser = StreamingMarkdownParser::new();
    let d1 = parser.push_chunk("Read [Docs][d] now.\n\n");
    assert_eq!(d1.committed_range, 0..1);
    assert!(!d1.committed_invalidated);

    // Late link definition triggers re-resolution so `[Docs][d]` becomes a real Inline::Link.
    let d2 = parser.push_chunk("[d]: https://nativeview.org\n");
    assert!(d2.committed_invalidated);
    let body = parser.into_parsed_body();
    let expected = parse_markdown_body(
        "Read [Docs][d] now.\n\n[d]: https://nativeview.org\n",
        1,
        &Frontmatter::default(),
        "",
    );
    assert_eq!(body.blocks, expected.blocks);
}

#[test]
fn reset_reuses_parser_cleanly_across_multiple_streams() {
    let mut parser = StreamingMarkdownParser::new();
    let _ = parser.push_chunk("# First\n\nBody one.\n");
    let _ = parser.finish();
    assert_eq!(parser.committed().len(), 2);

    parser.reset();
    assert!(parser.committed().is_empty());
    assert!(parser.tail().is_empty());
    assert!(!parser.is_finished());

    let _ = parser.push_chunk("# Second\n");
    let body = parser.into_parsed_body();
    assert_eq!(body.blocks.len(), 1);
    assert_eq!(body.toc.len(), 1);
    assert_eq!(body.toc[0].id, "second");
}
