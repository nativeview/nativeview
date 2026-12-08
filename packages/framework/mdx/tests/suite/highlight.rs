//! Unit & integration tests for `CodeHighlighter`, `LimnHighlighter`, `highlight_code_with`,
//! `highlight_lines_from_tokens` (sparse/overlapping/CRLF/UTF-8), `CompileOptions`, and
//! `StreamingMarkdownParser` highlighting call counts.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_mdx::{
    Block, CodeHighlighter, CompileOptions, Frontmatter, HighlightLine, HighlightSpan,
    HighlightTokenRef, LimnHighlighter, MdxTokenKind, SiteSource, StreamOptions,
    StreamingMarkdownParser, compile_document_with_options, compile_site, highlight_code,
    highlight_code_with, highlight_lines_from_tokens, parse_markdown_body_with_highlighter,
};

fn joined_lines(lines: &[HighlightLine]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l.tokens.iter().map(|t| t.text.as_str()).collect::<String>())
        .collect()
}

#[test]
fn highlight_lines_from_tokens_empty_and_zero_tokens_fallback() {
    let empty = highlight_lines_from_tokens("", &[1], |_emit| {
        panic!("stream must not run on empty input");
    });
    assert!(empty.is_empty());

    // Zero tokens on non-empty multi-line code must fill all lines losslessly as Plain.
    let plain = highlight_lines_from_tokens("alpha\nbeta\ngamma", &[2], |_emit| {});
    assert_eq!(plain.len(), 3);
    assert_eq!(joined_lines(&plain), vec!["alpha", "beta", "gamma"]);
    assert!(!plain[0].highlighted);
    assert!(plain[1].highlighted);
    assert!(!plain[2].highlighted);
    for line in &plain {
        assert_eq!(line.tokens.len(), 1);
        assert_eq!(line.tokens[0].kind, MdxTokenKind::Plain);
    }
}

#[test]
fn highlight_lines_from_tokens_sparse_ast_lsp_ranges_with_gaps() {
    // Leading gap ("  "), keyword ("fn"), middle gap (" "), function ("run"), trailing gap ("() {}").
    let code = "  fn run() {}";
    let fn_start = code.find("fn").unwrap();
    let run_start = code.find("run").unwrap();

    let lines = highlight_lines_from_tokens(code, &[1], |emit| {
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Keyword,
            text: "fn",
            start: fn_start,
            end: fn_start + 2,
        });
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Function,
            text: "run",
            start: run_start,
            end: run_start + 3,
        });
    });

    assert_eq!(lines.len(), 1);
    assert!(lines[0].highlighted);
    assert_eq!(
        lines[0].tokens,
        vec![
            HighlightSpan {
                kind: MdxTokenKind::Plain,
                text: "  ".into()
            },
            HighlightSpan {
                kind: MdxTokenKind::Keyword,
                text: "fn".into()
            },
            HighlightSpan {
                kind: MdxTokenKind::Plain,
                text: " ".into()
            },
            HighlightSpan {
                kind: MdxTokenKind::Function,
                text: "run".into()
            },
            HighlightSpan {
                kind: MdxTokenKind::Plain,
                text: "() {}".into()
            },
        ]
    );
}

#[test]
fn highlight_lines_from_tokens_multiline_tokens_and_1_based_highlights() {
    let code = "/* line 1\n   line 2\n*/ let x = 1;";
    let comment_end = code.find(" let").unwrap();
    let let_start = comment_end + 1;

    let lines = highlight_lines_from_tokens(code, &[2, 3], |emit| {
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Comment,
            text: &code[..comment_end],
            start: 0,
            end: comment_end,
        });
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Keyword,
            text: "let",
            start: let_start,
            end: let_start + 3,
        });
    });

    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].line_no, 1);
    assert!(!lines[0].highlighted);
    assert_eq!(lines[1].line_no, 2);
    assert!(lines[1].highlighted);
    assert_eq!(lines[2].line_no, 3);
    assert!(lines[2].highlighted);
    assert_eq!(joined_lines(&lines), vec!["/* line 1", "   line 2", "*/ let x = 1;"]);
    assert_eq!(lines[0].tokens[0].kind, MdxTokenKind::Comment);
    assert_eq!(lines[1].tokens[0].kind, MdxTokenKind::Comment);
    assert_eq!(lines[2].tokens[0].kind, MdxTokenKind::Comment);
    assert_eq!(lines[2].tokens[1].kind, MdxTokenKind::Plain);
    assert_eq!(lines[2].tokens[2].kind, MdxTokenKind::Keyword);
}

#[test]
fn highlight_lines_from_tokens_handles_crlf_inside_token_split_across_tokens_and_bare_cr() {
    // 1. CRLF inside a single token.
    let inside = "a\r\nb\r\nc";
    let l1 = highlight_lines_from_tokens(inside, &[], |emit| {
        emit(HighlightTokenRef {
            kind: MdxTokenKind::StringLit,
            text: inside,
            start: 0,
            end: inside.len(),
        });
    });
    assert_eq!(joined_lines(&l1), vec!["a", "b", "c"]);

    // 2. CRLF split across two tokens (`"foo\r"` followed by `"\nbar"`).
    let split = "foo\r\nbar";
    let l2 = highlight_lines_from_tokens(split, &[2], |emit| {
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Keyword,
            text: "foo\r",
            start: 0,
            end: 4,
        });
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Function,
            text: "\nbar",
            start: 4,
            end: split.len(),
        });
    });
    assert_eq!(l2.len(), 2);
    assert_eq!(joined_lines(&l2), vec!["foo", "bar"]);
    assert_eq!(l2[0].tokens[0].kind, MdxTokenKind::Keyword);
    assert_eq!(l2[1].tokens[0].kind, MdxTokenKind::Function);
    assert!(l2[1].highlighted);

    // 3. Bare `\r` NOT followed by `\n` (in middle, across token boundary, and at EOF) is preserved.
    let bare = "left\rright\rend\r";
    let l3 = highlight_lines_from_tokens(bare, &[], |emit| {
        // Token ends with bare `\r`, next token starts with `'r'` (not `\n`).
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Keyword,
            text: "left\r",
            start: 0,
            end: 5,
        });
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Function,
            text: "right\r",
            start: 5,
            end: 11,
        });
        // Remaining "end\r" filled as Plain and ends with bare `\r` at EOF.
    });
    assert_eq!(l3.len(), 1);
    assert_eq!(joined_lines(&l3), vec!["left\rright\rend\r"]);
    assert_eq!(l3[0].tokens[0].text, "left\r");
    assert_eq!(l3[0].tokens[1].text, "right\r");
    assert_eq!(l3[0].tokens[2].text, "end\r");
}

#[test]
fn highlight_lines_from_tokens_skips_invalid_overlapping_non_monotonic_and_mid_utf8_spans() {
    let code = "let café = 42;";
    let cafe_start = code.find("café").unwrap();
    let e_acute_mid = cafe_start + 4; // inside 2-byte UTF-8 'é' (bytes +3..+5)
    let num_start = code.find("42").unwrap();

    let lines = highlight_lines_from_tokens(code, &[], |emit| {
        // Valid first token: "let"
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Keyword,
            text: "let",
            start: 0,
            end: 3,
        });
        // Non-monotonic (goes backwards to 0..3): must be skipped without duplicating text.
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Macro,
            text: "let",
            start: 0,
            end: 3,
        });
        // Overlapping (starts at 2 < cursor 3): must be skipped without duplicating text.
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Comment,
            text: "t ",
            start: 2,
            end: 4,
        });
        // Inverted / empty span (start >= end): skipped.
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Attribute,
            text: "",
            start: 4,
            end: 4,
        });
        // Mid-UTF-8 char boundary on `tok.end`: skipped without panicking.
        emit(HighlightTokenRef {
            kind: MdxTokenKind::TypeName,
            text: "",
            start: cafe_start,
            end: e_acute_mid,
        });
        // Mid-UTF-8 char boundary on `tok.start`: skipped without panicking.
        emit(HighlightTokenRef {
            kind: MdxTokenKind::TypeName,
            text: "",
            start: e_acute_mid,
            end: cafe_start + "café".len(),
        });
        // Out-of-bounds end (> code.len()): skipped without panicking.
        emit(HighlightTokenRef {
            kind: MdxTokenKind::StringLit,
            text: "",
            start: num_start,
            end: code.len() + 100,
        });
        // Valid token after skipped invalid ones: "42".
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Number,
            text: "42",
            start: num_start,
            end: num_start + 2,
        });
    });

    assert_eq!(lines.len(), 1);
    assert_eq!(joined_lines(&lines), vec![code]);
    assert_eq!(
        lines[0].tokens,
        vec![
            HighlightSpan {
                kind: MdxTokenKind::Keyword,
                text: "let".into()
            },
            HighlightSpan {
                kind: MdxTokenKind::Plain,
                text: " café = ".into()
            },
            HighlightSpan {
                kind: MdxTokenKind::Number,
                text: "42".into()
            },
            HighlightSpan {
                kind: MdxTokenKind::Plain,
                text: ";".into()
            },
        ]
    );
}

#[test]
fn limn_highlighter_and_highlight_code_with_override_fallback_and_empty_guard() {
    struct CountingDslHighlighter {
        calls: Arc<AtomicUsize>,
    }
    impl CodeHighlighter for CountingDslHighlighter {
        fn highlight(
            &self,
            lang_tag: Option<&str>,
            code: &str,
            highlight_lines: &[usize],
        ) -> Option<Vec<HighlightLine>> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            if lang_tag != Some("mydsl") {
                return None;
            }
            Some(highlight_lines_from_tokens(code, highlight_lines, |emit| {
                emit(HighlightTokenRef {
                    kind: MdxTokenKind::Macro,
                    text: code,
                    start: 0,
                    end: code.len(),
                });
            }))
        }
    }

    let calls = Arc::new(AtomicUsize::new(0));
    let hl = CountingDslHighlighter {
        calls: Arc::clone(&calls),
    };

    // Empty code skips calling the custom highlighter completely.
    assert!(highlight_code_with(Some(&hl), Some("mydsl"), "", &[]).is_empty());
    assert_eq!(calls.load(Ordering::Relaxed), 0);

    // Matching language overrides limn-hl.
    let custom = highlight_code_with(Some(&hl), Some("mydsl"), "OP_X", &[1]);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(custom[0].tokens[0].kind, MdxTokenKind::Macro);
    assert!(custom[0].highlighted);

    // Unmatched language falls back to highlight_code (LimnHighlighter).
    let fallback = highlight_code_with(Some(&hl), Some("rust"), "let x = 1;", &[]);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert_eq!(fallback, highlight_code(Some("rust"), "let x = 1;", &[]));

    // LimnHighlighter matches highlight_code directly.
    let limn = LimnHighlighter;
    assert_eq!(
        limn.highlight(Some("rust"), "let x = 1;", &[1]),
        Some(highlight_code(Some("rust"), "let x = 1;", &[1]))
    );
}

#[test]
fn compile_options_and_streaming_parser_highlight_each_block_once_without_o_n_squared() {
    struct CountingHighlighter {
        calls: Arc<AtomicUsize>,
    }
    impl CodeHighlighter for CountingHighlighter {
        fn highlight(
            &self,
            lang_tag: Option<&str>,
            code: &str,
            highlight_lines: &[usize],
        ) -> Option<Vec<HighlightLine>> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            if lang_tag != Some("mydsl") {
                return None;
            }
            Some(highlight_lines_from_tokens(code, highlight_lines, |emit| {
                emit(HighlightTokenRef {
                    kind: MdxTokenKind::Attribute,
                    text: code,
                    start: 0,
                    end: code.len(),
                });
            }))
        }
    }

    // 1. parse_markdown_body_with_highlighter & CompileOptions::with_shared_code_highlighter.
    let calls = Arc::new(AtomicUsize::new(0));
    let hl: Arc<dyn CodeHighlighter> = Arc::new(CountingHighlighter {
        calls: Arc::clone(&calls),
    });

    let doc = "# Demo\n\n```mydsl\nRULE_ONE\n```\n\n```mydsl\n```\n";
    let parsed = parse_markdown_body_with_highlighter(
        doc,
        1,
        &Frontmatter::default(),
        "/demo",
        Some(hl.as_ref()),
    );
    // Empty second fence must not call the custom highlighter -> strictly 1 call.
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    match &parsed.blocks[1] {
        Block::CodeBlock(cb) => assert_eq!(cb.highlighted[0].tokens[0].kind, MdxTokenKind::Attribute),
        other => panic!("expected CodeBlock, got {other:?}"),
    }

    let mut src = SiteSource::new();
    src.insert("index.mdx", doc);
    let opts = CompileOptions::default().with_shared_code_highlighter(Arc::clone(&hl));
    let site = compile_site(&src, &opts);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    let page = compile_document_with_options("/p", "p.mdx", doc, &opts);
    assert_eq!(calls.load(Ordering::Relaxed), 3);
    assert_eq!(site.pages[0].blocks.len(), page.blocks.len());

    // 2. StreamingMarkdownParser: streaming 10 code blocks invokes custom highlighter strictly 10 times (O(1)/block).
    calls.store(0, Ordering::Relaxed);
    let mut parser = StreamingMarkdownParser::with_options(StreamOptions {
        close_unclosed_inlines: true,
        highlight_streaming_code: false,
    })
    .with_shared_code_highlighter(Arc::clone(&hl));

    let block_count = 10usize;
    for i in 0..block_count {
        let _ = parser.push_chunk(&format!("```mydsl\nNODE_{i}\n```\n\n"));
    }
    let _ = parser.finish();
    assert_eq!(parser.committed().len(), block_count);
    assert_eq!(
        calls.load(Ordering::Relaxed),
        block_count,
        "streaming {block_count} code blocks must invoke custom highlighter once per block, not O(N^2)"
    );
    for block in parser.committed() {
        match block {
            Block::CodeBlock(cb) => {
                assert_eq!(cb.highlighted[0].tokens[0].kind, MdxTokenKind::Attribute);
            }
            other => panic!("expected CodeBlock, got {other:?}"),
        }
    }
}

#[test]
fn highlight_lines_from_tokens_handles_trailing_lf_and_crlf_at_eof() {
    // 1. Trailing `\n` at EOF (both inside token and in trailing plain gap).
    let lf = "let a = 1;\n";
    let lf_full = highlight_lines_from_tokens(lf, &[1, 2], |emit| {
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Keyword,
            text: "let",
            start: 0,
            end: 3,
        });
    });
    assert_eq!(lf_full.len(), 2);
    assert_eq!(joined_lines(&lf_full), vec!["let a = 1;", ""]);
    assert_eq!(lf_full[0].line_no, 1);
    assert!(lf_full[0].highlighted);
    assert_eq!(lf_full[1].line_no, 2);
    assert!(lf_full[1].highlighted);
    assert!(lf_full[1].tokens.is_empty());

    // 2. Trailing `\r\n` at EOF (contiguous token and split across token boundary).
    let crlf = "let b = 2;\r\n";
    let crlf_full = highlight_lines_from_tokens(crlf, &[2], |emit| {
        emit(HighlightTokenRef {
            kind: MdxTokenKind::StringLit,
            text: crlf,
            start: 0,
            end: crlf.len(),
        });
    });
    assert_eq!(crlf_full.len(), 2);
    assert_eq!(joined_lines(&crlf_full), vec!["let b = 2;", ""]);
    assert_eq!(crlf_full[0].tokens[0].kind, MdxTokenKind::StringLit);
    assert!(!crlf_full[0].highlighted);
    assert!(crlf_full[1].highlighted);

    let crlf_split = highlight_lines_from_tokens(crlf, &[], |emit| {
        emit(HighlightTokenRef {
            kind: MdxTokenKind::Keyword,
            text: "let b = 2;\r",
            start: 0,
            end: crlf.len() - 1,
        });
    });
    assert_eq!(crlf_split.len(), 2);
    assert_eq!(joined_lines(&crlf_split), vec!["let b = 2;", ""]);
}

#[test]
fn streaming_parser_set_code_highlighter_returns_false_when_no_blocks_rehighlighted() {
    let hl1: Arc<dyn CodeHighlighter> = Arc::new(LimnHighlighter);
    let hl2: Arc<dyn CodeHighlighter> = Arc::new(LimnHighlighter);

    // 1. Empty parser returns false.
    let mut empty = StreamingMarkdownParser::new();
    assert!(!empty.set_code_highlighter(Some(Arc::clone(&hl1))));

    // 2. Empty committed + highlight_streaming_code=false + tail code block -> false.
    let mut deferred = StreamingMarkdownParser::with_options(StreamOptions {
        close_unclosed_inlines: true,
        highlight_streaming_code: false,
    });
    let _ = deferred.push_chunk("```rust\nlet pending = 1;\n");
    assert!(deferred.committed().is_empty());
    assert!(!deferred.tail().is_empty());
    assert!(!deferred.set_code_highlighter(Some(Arc::clone(&hl1))));
    // Setting the exact same Arc is a no-op returning false.
    assert!(!deferred.set_code_highlighter(Some(Arc::clone(&hl1))));

    // 3. Empty committed + highlight_streaming_code=true + paragraph-only tail -> false.
    let mut para_only = StreamingMarkdownParser::new();
    let _ = para_only.push_chunk("Streaming paragraph without code");
    assert!(para_only.committed().is_empty());
    assert!(!para_only.tail().is_empty());
    assert!(!para_only.set_code_highlighter(Some(Arc::clone(&hl1))));

    // 4. Empty committed + highlight_streaming_code=true + tail code block -> true.
    let mut active_code = StreamingMarkdownParser::new();
    let _ = active_code.push_chunk("```rust\nlet active = 2;\n");
    assert!(active_code.committed().is_empty());
    assert!(active_code.set_code_highlighter(Some(Arc::clone(&hl1))));
    assert!(active_code.set_code_highlighter(Some(Arc::clone(&hl2))));

    // 5. Committed blocks present -> true.
    let _ = active_code.finish();
    assert!(!active_code.committed().is_empty());
    assert!(active_code.set_code_highlighter(None));
}
