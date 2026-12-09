//! Automated parity guard ensuring every utility token, CSS `@theme` / `@variant` snippet,
//! and unsupported non-goal documented in `docs/STYLE-SUPPORT.md` stays in exact sync with
//! `nativeview-style-syntax`.

use std::path::PathBuf;

use nativeview_style_syntax::{parse_class_token, parse_classes, parse_css_theme};

fn style_support_doc_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/STYLE-SUPPORT.md")
}

/// Extracts inline backtick code spans from a Markdown table cell (the second column of `| ... | ... |`).
fn extract_backtick_tokens(cell: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut rest = cell;
    while let Some(open) = rest.find('`') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('`') else {
            break;
        };
        let span = after_open[..close].trim();
        if !span.is_empty() {
            tokens.push(span);
        }
        rest = &after_open[close + 1..];
    }
    tokens
}

#[test]
fn style_support_doc_examples_and_css_snippets_parse_cleanly() {
    let doc_path = style_support_doc_path();
    let workspace_cargo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../Cargo.toml");
    if !workspace_cargo.exists() {
        // Running outside the workspace (e.g. from a packaged crates.io tarball).
        return;
    }
    let content = std::fs::read_to_string(&doc_path).unwrap_or_else(|e| {
        panic!("expected `{}` to exist and be readable: {e}", doc_path.display())
    });

    let mut table_tokens_checked = 0usize;
    let mut tw_blocks_checked = 0usize;
    let mut css_blocks_checked = 0usize;
    let mut unsupported_tokens_checked = 0usize;

    let mut in_fence: Option<String> = None;
    let mut fence_buf = String::new();
    let mut fence_start_line = 0usize;
    let mut in_non_goals = false;

    for (idx, line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim();

        if let Some(ref lang) = in_fence {
            if trimmed.starts_with("```") {
                match lang.as_str() {
                    "tw" => {
                        let parsed = parse_classes(&fence_buf).unwrap_or_else(|err| {
                            panic!(
                                "docs/STYLE-SUPPORT.md:{fence_start_line}: `tw` block failed to parse: {err}\n{fence_buf}"
                            )
                        });
                        assert!(
                            !parsed.is_empty(),
                            "docs/STYLE-SUPPORT.md:{fence_start_line}: empty `tw` block"
                        );
                        tw_blocks_checked += 1;
                    }
                    "css" => {
                        let sheet = parse_css_theme(&fence_buf).unwrap_or_else(|err| {
                            panic!(
                                "docs/STYLE-SUPPORT.md:{fence_start_line}: `css` block failed to parse: {err}\n{fence_buf}"
                            )
                        });
                        assert!(
                            !sheet.rules.is_empty(),
                            "docs/STYLE-SUPPORT.md:{fence_start_line}: `css` block produced no rules"
                        );
                        css_blocks_checked += 1;
                    }
                    "unsupported" => {
                        for tok in fence_buf.split_whitespace() {
                            assert!(
                                parse_class_token(tok, 0).is_err(),
                                "docs/STYLE-SUPPORT.md:{fence_start_line}: non-goal token `{tok}` unexpectedly parsed; move it to supported sections"
                            );
                            unsupported_tokens_checked += 1;
                        }
                    }
                    _ => {}
                }
                in_fence = None;
                fence_buf.clear();
            } else {
                fence_buf.push_str(line);
                fence_buf.push('\n');
            }
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("```") {
            in_fence = Some(rest.trim().to_owned());
            fence_buf.clear();
            fence_start_line = line_no;
            continue;
        }

        if trimmed.starts_with("## ") {
            in_non_goals = trimmed.contains("Non-Goals");
        }

        // Parse every example token in the `Examples` column of supported markdown tables.
        if !in_non_goals && trimmed.starts_with('|') && trimmed.ends_with('|') {
            let cols: Vec<&str> = trimmed
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            if cols.len() >= 2
                && !cols[0].starts_with(":---")
                && !cols[0].starts_with("---")
                && cols[1] != "Examples"
            {
                for tok in extract_backtick_tokens(cols[1]) {
                    let parsed = parse_classes(tok).unwrap_or_else(|err| {
                        panic!(
                            "docs/STYLE-SUPPORT.md:{line_no}: documented utility `{tok}` failed to parse: {err}"
                        )
                    });
                    assert_eq!(
                        parsed.len(),
                        1,
                        "docs/STYLE-SUPPORT.md:{line_no}: expected single utility token in `{tok}`, got {}",
                        parsed.len()
                    );
                    table_tokens_checked += 1;
                }
            }
        }
    }

    assert!(
        in_fence.is_none(),
        "docs/STYLE-SUPPORT.md has an unclosed fenced code block starting at line {fence_start_line}"
    );
    assert!(
        table_tokens_checked >= 200,
        "expected comprehensive utility/variant coverage in docs/STYLE-SUPPORT.md (got {table_tokens_checked} tokens)"
    );
    assert!(
        tw_blocks_checked >= 1,
        "expected at least 1 composed `tw` block in docs/STYLE-SUPPORT.md"
    );
    assert!(
        css_blocks_checked >= 2,
        "expected at least 2 `css` @theme/@variant blocks in docs/STYLE-SUPPORT.md"
    );
    assert!(
        unsupported_tokens_checked >= 5,
        "expected at least 5 verified non-goal tokens in docs/STYLE-SUPPORT.md"
    );
}
