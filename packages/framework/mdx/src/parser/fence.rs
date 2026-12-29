use std::borrow::Cow;

/// Normalize rustdoc fence info tokens (`rust,no_run`, `rust,ignore`, `rs`, `no_run`) to `"rust"`
/// so syntax highlighting works on doctest-verified MDX blocks.
pub(super) fn normalize_fence_lang(token: &str) -> &str {
    let head = token.split(',').next().unwrap_or(token);
    if head.eq_ignore_ascii_case("rust")
        || head.eq_ignore_ascii_case("rs")
        || matches!(
            head,
            "no_run" | "ignore" | "should_panic" | "compile_fail" | "edition2021" | "edition2024"
        )
    {
        "rust"
    } else {
        token
    }
}

/// Strip rustdoc hidden setup lines (`#` or `# `) and unescape `##` -> `#` in Rust code blocks,
/// while preserving Rust attributes (`#[...]`, `#![...]`).
pub(super) fn strip_rustdoc_hidden_lines(lines: &[Cow<'_, str>]) -> String {
    let cap: usize = lines.iter().map(|l| l.len()).sum::<usize>() + lines.len();
    let mut out = String::with_capacity(cap);
    let mut first = true;
    for line in lines {
        let s = line.as_ref();
        let trimmed = s.trim_start();
        if trimmed == "#" || (trimmed.starts_with("# ") && !trimmed.starts_with("##")) {
            continue;
        }
        if !first {
            out.push('\n');
        }
        first = false;
        if let Some(rest) = trimmed.strip_prefix("##") {
            let ws_len = s.len() - trimmed.len();
            out.push_str(&s[..ws_len]);
            out.push('#');
            out.push_str(rest);
        } else {
            out.push_str(s);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile_document;

    #[test]
    fn rustdoc_fence_info_normalizes_and_highlights() {
        let mdx = "```rust,no_run\n# fn main() -> Result<(), Box<dyn std::error::Error>> {\n#[derive(Debug)]\nstruct Foo;\nlet x = 1;\n# Ok(())\n# }\n```\n";
        let page = compile_document("/test", "test.mdx", mdx);
        let crate::Block::CodeBlock(cb) = &page.blocks[0] else {
            panic!("expected CodeBlock");
        };
        assert_eq!(cb.lang.as_deref(), Some("rust"));
        assert_eq!(cb.code, "#[derive(Debug)]\nstruct Foo;\nlet x = 1;");
        assert!(!cb.highlighted.is_empty());
    }

    #[test]
    fn non_rust_fence_keeps_hash_comments() {
        let mdx = "```toml\n# a comment\nname = \"demo\"\n```\n";
        let page = compile_document("/test", "test.mdx", mdx);
        let crate::Block::CodeBlock(cb) = &page.blocks[0] else {
            panic!("expected CodeBlock");
        };
        assert_eq!(cb.lang.as_deref(), Some("toml"));
        assert_eq!(cb.code, "# a comment\nname = \"demo\"");
    }

    #[test]
    fn double_hash_unescapes_in_rust_fence() {
        let lines = vec![Cow::Borrowed("    ## literal"), Cow::Borrowed("# hidden")];
        assert_eq!(strip_rustdoc_hidden_lines(&lines), "    # literal");
    }
}
