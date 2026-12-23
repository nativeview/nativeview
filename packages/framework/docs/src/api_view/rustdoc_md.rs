//! Rustdoc markdown normalization and feature-gated compilation for `/api/*` pages.

use nativeview_mdx::CompiledPage;

/// Convert rustdoc shortcut intra-doc links (``[`Item::method`]``) into plain inline code spans
/// (`` `Item::method` ``) so `nativeview-mdx` renders them without literal `[` / `]` brackets and
/// our inline auto-linker links them directly to embedded `/docs/api/...` pages.
pub(crate) fn normalize_rustdoc_markdown(docs: &str) -> String {
    let mut out = String::with_capacity(docs.len());
    let mut in_fence = false;
    for (idx, line) in docs.lines().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
            continue;
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'['
                && i + 1 < bytes.len()
                && bytes[i + 1] == b'`'
                && let Some(close_rel) = line[i + 2..].find("`]")
            {
                let after = i + 2 + close_rel + 2;
                let followed_by_target =
                    after < bytes.len() && (bytes[after] == b'(' || bytes[after] == b'[');
                if !followed_by_target {
                    let inner = &line[i + 2..i + 2 + close_rel];
                    out.push('`');
                    out.push_str(inner);
                    out.push('`');
                    i = after;
                    continue;
                }
            }
            let ch = line[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Compiles normalized rustdoc markdown into a [`CompiledPage`].
///
/// Uses full `nativeview_mdx::compile_document` when `feature = "compile"` is enabled, and falls
/// back to a lightweight heading + fenced-code + inline-code paragraph parser when `compile` is
/// disabled (SSG-native WASM builds with zero runtime MDX parser or `limn-hl` grammars).
#[cfg(feature = "compile")]
pub(crate) fn compile_rustdoc_markdown(route: &str, markdown: &str) -> CompiledPage {
    nativeview_mdx::compile_document(route, "", markdown)
}

#[cfg(not(feature = "compile"))]
pub(crate) fn compile_rustdoc_markdown(route: &str, markdown: &str) -> CompiledPage {
    use nativeview_mdx::{
        Block, CodeBlock, Frontmatter, SlugGenerator, TocHeading, normalize_route,
    };

    let mut blocks = Vec::new();
    let mut toc = Vec::new();
    let mut slugs = SlugGenerator::default();
    let mut para = String::new();
    let mut para_line = 1usize;
    let mut fence_lang: Option<String> = None;
    let mut fence_code = String::new();
    let mut fence_line = 1usize;

    let flush_para = |para: &mut String, para_line: usize, blocks: &mut Vec<Block>| {
        let trimmed = para.trim();
        if !trimmed.is_empty() {
            blocks.push(Block::Paragraph {
                content: parse_plain_inlines(trimmed),
                line: para_line,
            });
        }
        para.clear();
    };

    for (idx, raw) in markdown.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim();
        if let Some(lang) = fence_lang.as_ref() {
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                let code = std::mem::take(&mut fence_code);
                blocks.push(Block::CodeBlock(CodeBlock {
                    lang: (!lang.is_empty()).then(|| lang.clone()),
                    title: None,
                    highlight_lines: Vec::new(),
                    show_line_numbers: false,
                    live: false,
                    meta: String::new(),
                    code,
                    highlighted: nativeview_mdx::HighlightedCode::new(),
                    line: fence_line,
                }));
                fence_lang = None;
            } else {
                if !fence_code.is_empty() {
                    fence_code.push('\n');
                }
                fence_code.push_str(raw);
            }
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("```")
            .or_else(|| trimmed.strip_prefix("~~~"))
        {
            flush_para(&mut para, para_line, &mut blocks);
            fence_lang = Some(rest.split_whitespace().next().unwrap_or("").to_owned());
            fence_code.clear();
            fence_line = line_no;
            continue;
        }
        if trimmed.is_empty() {
            flush_para(&mut para, para_line, &mut blocks);
            continue;
        }
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
            flush_para(&mut para, para_line, &mut blocks);
            let text = trimmed[hashes + 1..].trim().to_owned();
            let id = slugs.next_slug(&text);
            toc.push(TocHeading {
                level: hashes as u8,
                id: id.clone(),
                text: text.clone(),
                line: line_no,
            });
            blocks.push(Block::Heading {
                level: hashes as u8,
                id,
                content: parse_plain_inlines(&text),
                text,
                line: line_no,
            });
            continue;
        }
        if para.is_empty() {
            para_line = line_no;
        } else {
            para.push(' ');
        }
        para.push_str(trimmed);
    }
    flush_para(&mut para, para_line, &mut blocks);

    CompiledPage {
        route: normalize_route(route),
        source_path: String::new(),
        frontmatter: Frontmatter::default(),
        title: String::new(),
        description: String::new(),
        toc,
        blocks,
        live_blocks: Vec::new(),
        plain_text: String::new(),
    }
}

#[cfg(not(feature = "compile"))]
fn parse_plain_inlines(input: &str) -> Vec<nativeview_mdx::Inline> {
    use nativeview_mdx::Inline;
    let mut out = Vec::new();
    let mut rest = input;
    while let Some(tick) = rest.find('`') {
        if tick > 0 {
            out.push(Inline::Text(rest[..tick].to_owned()));
        }
        let after = &rest[tick + 1..];
        if let Some(end) = after.find('`') {
            out.push(Inline::Code(after[..end].to_owned()));
            rest = &after[end + 1..];
        } else {
            out.push(Inline::Text(rest[tick..].to_owned()));
            rest = "";
            break;
        }
    }
    if !rest.is_empty() {
        out.push(Inline::Text(rest.to_owned()));
    }
    out
}
