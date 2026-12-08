//! Comprehensive tests for display (`$$...$$`) and inline (`$...$`) LaTeX math in `nativeview-mdx`.

use nativeview_mdx::{
    Block, CompileOptions, ComponentRegistry, Frontmatter, Inline, SiteSource,
    compile_document, compile_site_with_validation, inline_plain_text, parse_inlines,
    parse_markdown_body,
};
use nativeview_mdx::ast::SourcePos;

fn parse_body(src: &str) -> Vec<Block> {
    parse_markdown_body(src, 1, &Frontmatter::default(), "/math").blocks
}

fn parse_inline(src: &str) -> Vec<Inline> {
    parse_inlines(src, SourcePos::default(), &Frontmatter::default())
}

#[test]
fn parses_single_line_and_multiline_display_math_blocks() {
    let src = "\
$$ E = mc^2 $$

$$
\\int_0^\\infty e^{-x^2} \\, dx = \\frac{\\sqrt{\\pi}}{2}
$$

   $$
   a^2 + b^2 = c^2
   $$
";
    let blocks = parse_body(src);
    assert_eq!(blocks.len(), 3);
    assert_eq!(
        blocks[0],
        Block::Math {
            latex: "E = mc^2".to_string(),
            line: 1,
        }
    );
    assert_eq!(
        blocks[1],
        Block::Math {
            latex: r"\int_0^\infty e^{-x^2} \, dx = \frac{\sqrt{\pi}}{2}".to_string(),
            line: 3,
        }
    );
    assert_eq!(
        blocks[2],
        Block::Math {
            latex: "a^2 + b^2 = c^2".to_string(),
            line: 7,
        }
    );
}

#[test]
fn ignores_display_math_inside_code_blocks_and_indented_code() {
    let src = "\
```tex
$$
E = mc^2
$$
```

    $$
    E = mc^2
    $$

    $$ E = mc^2 $$
";
    let blocks = parse_body(src);
    assert_eq!(blocks.len(), 2);
    assert!(matches!(blocks[0], Block::CodeBlock(_)));
    assert!(matches!(blocks[1], Block::CodeBlock(_)));
}

#[test]
fn unclosed_display_math_block_recovers_gracefully_at_eof() {
    let src = "Before.\n\n$$\n\\sum_{k=1}^n k = \\frac{n(n+1)}{2}";
    let blocks = parse_body(src);
    assert_eq!(blocks.len(), 2);
    assert!(matches!(blocks[0], Block::Paragraph { .. }));
    assert_eq!(
        blocks[1],
        Block::Math {
            latex: r"\sum_{k=1}^n k = \frac{n(n+1)}{2}".to_string(),
            line: 3,
        }
    );
}

#[test]
fn display_math_interrupts_paragraph_and_nests_in_blockquotes_and_lists() {
    let src = "\
Paragraph before:
$$
x = 1
$$

> Quoted formula:
> $$
> y = 2
> $$

- List item with math:
  $$
  a + b = c
  $$
- Next item with $x^2$
";
    let blocks = parse_body(src);
    assert_eq!(blocks.len(), 4);
    assert!(matches!(blocks[0], Block::Paragraph { .. }));
    assert_eq!(
        blocks[1],
        Block::Math {
            latex: "x = 1".to_string(),
            line: 2,
        }
    );
    match &blocks[2] {
        Block::Blockquote { blocks: inner, .. } => {
            assert_eq!(inner.len(), 2);
            assert!(matches!(inner[0], Block::Paragraph { .. }));
            assert_eq!(
                inner[1],
                Block::Math {
                    latex: "y = 2".to_string(),
                    line: 7,
                }
            );
        }
        other => panic!("expected Blockquote, got {other:?}"),
    }
    match &blocks[3] {
        Block::List { items, .. } => {
            assert_eq!(items.len(), 2);
            assert!(matches!(
                items[0].blocks.last(),
                Some(Block::Math { latex, .. }) if latex == "a + b = c"
            ));
            match &items[1].blocks[0] {
                Block::Paragraph { content, .. } => {
                    assert!(content.contains(&Inline::Math("x^2".to_string())));
                }
                other => panic!("expected Paragraph in list item 2, got {other:?}"),
            }
        }
        other => panic!("expected List, got {other:?}"),
    }
}

#[test]
fn parses_inline_math_and_avoids_currency_false_positives() {
    assert_eq!(
        parse_inline("Pythagoras: $x^2 + y^2 = z^2$."),
        vec![
            Inline::Text("Pythagoras: ".to_string()),
            Inline::Math("x^2 + y^2 = z^2".to_string()),
            Inline::Text(".".to_string()),
        ]
    );

    // Currency false positives must stay literal text.
    assert_eq!(
        parse_inline("$5 and $10"),
        vec![Inline::Text("$5 and $10".to_string())]
    );
    assert_eq!(
        parse_inline("Item A ($5) and Item B ($10)"),
        vec![Inline::Text("Item A ($5) and Item B ($10)".to_string())]
    );
    assert_eq!(
        parse_inline("$ 5 + 5 $"),
        vec![Inline::Text("$ 5 + 5 $".to_string())]
    );
    assert_eq!(
        parse_inline("costs $100"),
        vec![Inline::Text("costs $100".to_string())]
    );
    assert_eq!(
        parse_inline("5 $ is literal"),
        vec![Inline::Text("5 $ is literal".to_string())]
    );
    assert_eq!(
        parse_inline("Value $x$5 is not math"),
        vec![Inline::Text("Value $x$5 is not math".to_string())]
    );
    // Mixing unescaped currency with later valid inline math in the same paragraph.
    assert_eq!(
        parse_inline("Price is $5, formula is $x^2$"),
        vec![
            Inline::Text("Price is $5, formula is ".to_string()),
            Inline::Math("x^2".to_string()),
        ]
    );
}

#[test]
fn inline_math_respects_escapes_code_spans_and_double_dollars() {
    // Escaped `\$` outside math stays literal `$`.
    assert_eq!(
        parse_inline(r"\$x + y\$"),
        vec![Inline::Text("$x + y$".to_string())]
    );

    // Escaped `\$` inside math does not close the span.
    assert_eq!(
        parse_inline(r"$\text{price } \$5$"),
        vec![Inline::Math(r"\text{price } \$5".to_string())]
    );

    // Escaped backslash `\\` followed by `$` DOES close the span.
    assert_eq!(
        parse_inline(r"$a \\$"),
        vec![Inline::Math(r"a \\".to_string())]
    );

    // Code spans win over `$...$`.
    assert_eq!(
        parse_inline("Use `$x$` literally"),
        vec![
            Inline::Text("Use ".to_string()),
            Inline::Code("$x$".to_string()),
            Inline::Text(" literally".to_string()),
        ]
    );

    // Unclosed `$` and `$$` remain literal text without creating empty math.
    assert_eq!(
        parse_inline("Single $ unclosed"),
        vec![Inline::Text("Single $ unclosed".to_string())]
    );
    assert_eq!(
        parse_inline("Use $$ for display math"),
        vec![Inline::Text("Use $$ for display math".to_string())]
    );
    assert_eq!(
        parse_inline("Empty $$$$ stays literal"),
        vec![Inline::Text("Empty $$$$ stays literal".to_string())]
    );
    assert_eq!(
        parse_inline("Inline $$a$$ and $$b$$ work"),
        vec![
            Inline::Text("Inline ".to_string()),
            Inline::Math("a".to_string()),
            Inline::Text(" and ".to_string()),
            Inline::Math("b".to_string()),
            Inline::Text(" work".to_string()),
        ]
    );

    // Bold/italic wrapping inline math with `*` or `_` inside LaTeX.
    assert_eq!(
        parse_inline("**$a_1 * b_2$**"),
        vec![Inline::Strong(vec![Inline::Math("a_1 * b_2".to_string())])]
    );
}

#[test]
fn inline_math_pipes_work_inside_gfm_tables_and_search_validator() {
    let md = "\
---
title: Math Guide
---

# Math Guide

| Formula | Meaning |
| :--- | :--- |
| $|x| \\ge 0$ | Absolute value |
| $5 | $10 |

$$
\\nabla \\cdot E = \\frac{\\rho}{\\varepsilon_0}
$$
";
    let page = compile_document("/math", "math.mdx", md);
    assert!(page.plain_text.contains(r"\nabla"));
    assert!(page.plain_text.contains("|x|"));

    let mut source = SiteSource::new();
    source.insert("math.mdx", md);
    let (site, diags) = compile_site_with_validation(
        &source,
        &CompileOptions::default(),
        &ComponentRegistry::with_default_docs_components(),
    );
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:#?}");
    assert!(!site.search_index.query("nabla", 5).is_empty());

    // Table cell with `$|x| \ge 0$` stays a single cell, while `$5 | $10` splits across two cells.
    let table = page
        .blocks
        .iter()
        .find(|b| matches!(b, Block::Table { .. }))
        .expect("expected table block");
    match table {
        Block::Table { rows, .. } => {
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0][0], vec![Inline::Math(r"|x| \ge 0".to_string())]);
            assert_eq!(inline_plain_text(&rows[0][1]), "Absolute value");
            assert_eq!(inline_plain_text(&rows[1][0]), "$5");
            assert_eq!(inline_plain_text(&rows[1][1]), "$10");
        }
        _ => unreachable!(),
    }
}

#[test]
fn linear_time_guard_handles_many_unclosed_math_delimiters() {
    let repeated_single = "$a ".repeat(4_000);
    let repeated_double = "$$ ".repeat(4_000);
    let t0 = std::time::Instant::now();
    let inlines1 = parse_inline(&repeated_single);
    let inlines2 = parse_inline(&repeated_double);
    assert!(!inlines1.is_empty());
    assert!(!inlines2.is_empty());
    assert!(
        t0.elapsed().as_millis() < 250,
        "unclosed `$`/`$$` scanning took {:?}",
        t0.elapsed()
    );
}

#[test]
fn linear_time_guard_handles_long_dollar_runs_in_delimiters_and_tables() {
    let dollars_50k = "$".repeat(50_000);
    let emph = format!("*{dollars_50k}");
    let strike = format!("~{dollars_50k}");
    let table_doc = format!("| col |\n| --- |\n| {dollars_50k} |\n");

    let t0 = std::time::Instant::now();
    let e_inlines = parse_inline(&emph);
    let s_inlines = parse_inline(&strike);
    let t_blocks = parse_body(&table_doc);
    assert_eq!(e_inlines, vec![Inline::Text(emph)]);
    assert_eq!(s_inlines, vec![Inline::Text(strike)]);
    assert!(matches!(t_blocks.first(), Some(Block::Table { .. })));
    assert!(
        t0.elapsed().as_millis() < 250,
        "50k `$` run scanning in delimiters/tables took {:?}",
        t0.elapsed()
    );
}

#[test]
fn triple_dollar_runs_never_split_in_tables_or_delimiters() {
    let table_src = "| A | B | C |\n| - | - | - |\n| $$$a | b$$$ | c |\n";
    let blocks = parse_body(table_src);
    match &blocks[0] {
        Block::Table { rows, .. } => {
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].len(), 3);
            assert_eq!(inline_plain_text(&rows[0][0]), "$$$a");
            assert_eq!(inline_plain_text(&rows[0][1]), "b$$$");
            assert_eq!(inline_plain_text(&rows[0][2]), "c");
        }
        other => panic!("expected Table, got {other:?}"),
    }

    assert_eq!(
        parse_inline("*$$$ a * b $$$*"),
        vec![Inline::Emphasis(vec![Inline::Text("$$$ a * b $$$".to_string())])]
    );
    assert_eq!(
        parse_inline("*$$$a* b $$$*"),
        vec![
            Inline::Emphasis(vec![Inline::Text("$$$a".to_string())]),
            Inline::Text(" b $$$*".to_string()),
        ]
    );
}

#[test]
fn unbalanced_brackets_inside_inline_math_do_not_break_links_or_images() {
    let link_a = parse_inline("[interval $[a, b)$](https://example.com)");
    match &link_a[..] {
        [Inline::Link { text, url, .. }] => {
            assert_eq!(url, "https://example.com");
            assert_eq!(
                text,
                &vec![
                    Inline::Text("interval ".to_string()),
                    Inline::Math("[a, b)".to_string()),
                ]
            );
        }
        other => panic!("expected Link with `[a, b)` math, got {other:?}"),
    }

    let link_b = parse_inline("[$(0, 1]$](https://example.com)");
    match &link_b[..] {
        [Inline::Link { text, url, .. }] => {
            assert_eq!(url, "https://example.com");
            assert_eq!(text, &vec![Inline::Math("(0, 1]".to_string())]);
        }
        other => panic!("expected Link with `(0, 1]` math, got {other:?}"),
    }

    let img = parse_inline("![plot $[0, 1)$](https://example.com/plot.png)");
    match &img[..] {
        [Inline::Image { alt, url, .. }] => {
            assert_eq!(url, "https://example.com/plot.png");
            assert_eq!(alt, "plot [0, 1)");
        }
        other => panic!("expected Image with `[0, 1)` math alt, got {other:?}"),
    }
}

#[test]
fn single_line_block_math_rejects_unescaped_trailing_dollar_and_aligns_close_whitespace() {
    // `$$a$$$` must NOT be misparsed as `Block::Math { latex: "a$" }`.
    let blocks = parse_body("$$a$$$\n");
    assert_eq!(blocks.len(), 1);
    assert!(
        !matches!(blocks[0], Block::Math { .. }),
        "expected Paragraph for `$$a$$$`, got {:?}",
        blocks[0]
    );

    // Escaped `\$` immediately before closing `$$` remains valid display math.
    let escaped = parse_body("$$a\\$$$\n");
    assert_eq!(
        escaped,
        vec![Block::Math {
            latex: r"a\$".to_string(),
            line: 1,
        }]
    );

    // Non-ASCII whitespace (NBSP) after `$$` must NOT close a multi-line math block, matching
    // `parse_math_block_open`'s ASCII space/tab rule.
    let nbsp_close = "$$\nx = 1\n$$\u{00A0}\ny = 2\n$$\n";
    let parsed = parse_body(nbsp_close);
    assert_eq!(
        parsed,
        vec![Block::Math {
            latex: "x = 1\n$$\u{00A0}\ny = 2".to_string(),
            line: 1,
        }]
    );
}
