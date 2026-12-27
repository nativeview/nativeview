//! Block-level CommonMark + GFM + Fenced Directive + Declarative MDX parser.

use std::borrow::Cow;

use crate::ast::{
    Block, CodeBlock, Frontmatter, Inline, LiveBlock, MdxTableAlign, SlugGenerator, SourcePos,
    TocHeading,
};
use crate::directive::{parse_directive_block, parse_directive_open};
use crate::highlight::{CodeHighlighter, HighlightedCode, highlight_code_with};
use crate::inline::{LinkDefMap, inline_plain_text, parse_inlines_with_defs};
use crate::tag::starts_with_component_tag;

mod blocks;
mod containers;
mod details;
mod fence;
mod link_defs;
mod math;
mod plain_text;

use self::details::{
    parse_details_block, starts_with_dangerous_html_block, starts_with_details_open,
    strip_dangerous_html_block,
};

pub(crate) use self::blocks::{
    dedent_common_indent, is_table_header_and_sep, is_thematic_break, leading_indent_cols,
    looks_like_table_row, parse_atx_heading, parse_code_fence_open, parse_code_meta,
    parse_list_marker, parse_setext_underline, split_table_cells, strip_blockquote_prefix,
    strip_indent_cols, strip_quotes, tokenize_meta,
};
pub(crate) use self::link_defs::{collect_link_defs, parse_link_ref_def};
pub(crate) use self::math::{MathBlockOpen, is_math_block_close, parse_math_block_open};
pub(crate) use self::plain_text::collect_blocks_plain_text;

pub(super) const MAX_BLOCK_DEPTH: usize = 64;

/// Output of parsing a Markdown/MDX body.
#[derive(Debug, Clone)]
pub struct ParsedBody {
    /// Parsed top-level block AST nodes.
    pub blocks: Vec<Block>,
    /// Extracted table-of-contents headings.
    pub toc: Vec<TocHeading>,
    /// Extracted `live` code blocks.
    pub live_blocks: Vec<LiveBlock>,
    /// Concatenated plain text extracted from all blocks.
    pub plain_text: String,
}

/// Shared mutable parser context passed across recursive block parses.
pub(crate) struct ParseCtx<'a> {
    pub fm: &'a Frontmatter,
    pub link_defs: LinkDefMap,
    pub slugs: SlugGenerator,
    pub toc: Vec<TocHeading>,
    pub live_blocks: Vec<LiveBlock>,
    pub route_prefix: String,
    pub highlight_code_blocks: bool,
    pub highlighter: Option<&'a dyn CodeHighlighter>,
}

/// Parse a Markdown/MDX document body starting at `body_start_line` (1-based).
pub fn parse_markdown_body(
    body: &str,
    body_start_line: usize,
    fm: &Frontmatter,
    route_prefix: &str,
) -> ParsedBody {
    parse_markdown_body_with_highlighter(body, body_start_line, fm, route_prefix, None)
}

/// Parse a Markdown/MDX document body starting at `body_start_line` (1-based), highlighting fenced
/// and indented code blocks with `highlighter` when provided (falling back to `limn-hl` only when
/// `highlighter` is `None` or returns `None`).
pub fn parse_markdown_body_with_highlighter(
    body: &str,
    body_start_line: usize,
    fm: &Frontmatter,
    route_prefix: &str,
    highlighter: Option<&dyn CodeHighlighter>,
) -> ParsedBody {
    let lines: Vec<&str> = body.lines().collect();
    let link_defs = collect_link_defs(&lines);
    let mut ctx = ParseCtx {
        fm,
        link_defs,
        slugs: SlugGenerator::default(),
        toc: Vec::new(),
        live_blocks: Vec::new(),
        route_prefix: route_prefix.to_string(),
        highlight_code_blocks: true,
        highlighter,
    };
    let blocks = ctx.parse_lines(&lines, body_start_line, 0);
    let plain_text = collect_blocks_plain_text(&blocks);
    ParsedBody {
        blocks,
        toc: ctx.toc,
        live_blocks: ctx.live_blocks,
        plain_text,
    }
}

/// Recursively re-highlights every [`CodeBlock`] inside `blocks` using `highlighter` (falling back
/// to `limn-hl` when `highlighter` is `None` or returns `None`). Returns `true` if at least one
/// [`CodeBlock`] was visited.
pub(crate) fn rehighlight_blocks(
    blocks: &mut [Block],
    highlighter: Option<&dyn CodeHighlighter>,
) -> bool {
    let mut touched = false;
    for block in blocks {
        match block {
            Block::CodeBlock(cb) => {
                cb.highlighted = highlight_code_with(
                    highlighter,
                    cb.lang.as_deref(),
                    &cb.code,
                    &cb.highlight_lines,
                );
                touched = true;
            }
            Block::Blockquote { blocks, .. } => {
                touched |= rehighlight_blocks(blocks, highlighter);
            }
            Block::List { items, .. } => {
                for item in items {
                    touched |= rehighlight_blocks(&mut item.blocks, highlighter);
                }
            }
            Block::Directive(dir) => match dir {
                crate::ast::DirectiveBlock::Callout { blocks, .. }
                | crate::ast::DirectiveBlock::Demo { blocks, .. }
                | crate::ast::DirectiveBlock::Custom { blocks, .. } => {
                    touched |= rehighlight_blocks(blocks, highlighter);
                }
                crate::ast::DirectiveBlock::Tabs { items, .. } => {
                    for item in items {
                        touched |= rehighlight_blocks(&mut item.blocks, highlighter);
                    }
                }
                crate::ast::DirectiveBlock::Steps { items, .. } => {
                    for item in items {
                        touched |= rehighlight_blocks(&mut item.blocks, highlighter);
                    }
                }
                crate::ast::DirectiveBlock::Cards { items, .. } => {
                    for item in items {
                        touched |= rehighlight_blocks(&mut item.blocks, highlighter);
                    }
                }
            },
            Block::Component(comp) => {
                touched |= rehighlight_blocks(&mut comp.children, highlighter);
            }
            Block::Details { blocks, .. } => {
                touched |= rehighlight_blocks(blocks, highlighter);
            }
            Block::Heading { .. }
            | Block::Paragraph { .. }
            | Block::Math { .. }
            | Block::Table { .. }
            | Block::ThematicBreak { .. } => {}
        }
    }
    touched
}

impl<'a> ParseCtx<'a> {
    pub(crate) fn parse_lines(
        &mut self,
        lines: &[&str],
        base_line: usize,
        depth: usize,
    ) -> Vec<Block> {
        if depth >= MAX_BLOCK_DEPTH {
            let text = lines.join("\n");
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Vec::new();
            }
            return vec![Block::Paragraph {
                content: vec![Inline::Text(trimmed.to_string())],
                line: base_line,
            }];
        }

        let mut blocks = Vec::new();
        let mut i = 0usize;

        while i < lines.len() {
            let line = lines[i];
            let trimmed = line.trim();
            if trimmed.is_empty() {
                i += 1;
                continue;
            }

            // CommonMark §4.4: 4+ column indented code block.
            if leading_indent_cols(line) >= 4 {
                let (block, next_i) = self.parse_indented_code_block(lines, i, base_line);
                blocks.push(block);
                i = next_i;
                continue;
            }

            if let Some((fence_indent, fence_ch, fence_len, info)) = parse_code_fence_open(line) {
                let (block, next_i) = self.parse_fenced_code_block(
                    lines,
                    i,
                    base_line,
                    fence_indent,
                    fence_ch,
                    fence_len,
                    info,
                );
                blocks.push(block);
                i = next_i;
                continue;
            }

            if let Some(math_open) = parse_math_block_open(line) {
                let (block, next_i) = self.parse_math_block(lines, i, base_line, math_open);
                blocks.push(block);
                i = next_i;
                continue;
            }

            if let Some(header) = parse_directive_open(trimmed, 3) {
                let (block, next_i) =
                    parse_directive_block(lines, i, base_line, header, self, depth);
                blocks.push(block);
                i = next_i;
                continue;
            }

            if let Some((level, raw_text)) = parse_atx_heading(line) {
                let line_no = base_line + i;
                let col = line.len() - line.trim_start().len() + level as usize + 2;
                blocks.push(self.make_heading(level, raw_text, SourcePos::new(line_no, col)));
                i += 1;
                continue;
            }

            if is_thematic_break(line) {
                blocks.push(Block::ThematicBreak {
                    line: base_line + i,
                });
                i += 1;
                continue;
            }

            if strip_blockquote_prefix(line).is_some() {
                let (block, next_i) = self.parse_blockquote(lines, i, base_line, depth);
                blocks.push(block);
                i = next_i;
                continue;
            }

            if i + 1 < lines.len()
                && let Some(alignments) = is_table_header_and_sep(line, lines[i + 1])
            {
                let (block, next_i) = self.parse_table(lines, i, base_line, alignments);
                blocks.push(block);
                i = next_i;
                continue;
            }

            if starts_with_details_open(trimmed)
                && let Some((block, trailing, next_i)) =
                    parse_details_block(lines, i, base_line, self, depth)
            {
                blocks.push(block);
                blocks.extend(trailing);
                i = next_i;
                continue;
            }

            if starts_with_dangerous_html_block(trimmed)
                && let Some(next_i) = strip_dangerous_html_block(lines, i)
            {
                i = next_i;
                continue;
            }

            if starts_with_component_tag(trimmed)
                && let Some((comp, next_i)) = self.try_parse_component(lines, i, base_line, depth)
            {
                blocks.push(Block::Component(comp));
                i = next_i;
                continue;
            }

            if parse_list_marker(line).is_some() {
                let (block, next_i) = self.parse_list(lines, i, base_line, depth);
                blocks.push(block);
                i = next_i;
                continue;
            }

            // CommonMark §4.7: link reference definition (consumed silently, first definition wins).
            if let Some((key, def, next_i)) = parse_link_ref_def(lines, i) {
                self.link_defs.entry(key).or_insert(def);
                i = next_i;
                continue;
            }

            let (block, next_i) = self.parse_paragraph_or_setext(lines, i, base_line);
            blocks.push(block);
            i = next_i;
        }

        blocks
    }

    fn make_heading(&mut self, level: u8, raw_text: &str, pos: SourcePos) -> Block {
        let content = parse_inlines_with_defs(raw_text, pos, self.fm, Some(&self.link_defs));
        let text = inline_plain_text(&content).trim().to_string();
        let id = self.slugs.next_slug(&text);
        self.toc.push(TocHeading {
            level,
            id: id.clone(),
            text: text.clone(),
            line: pos.line,
        });
        Block::Heading {
            level,
            id,
            content,
            text,
            line: pos.line,
        }
    }

    fn parse_indented_code_block(
        &mut self,
        lines: &[&str],
        start: usize,
        base_line: usize,
    ) -> (Block, usize) {
        let line_no = base_line + start;
        let mut idx = start;
        let mut raw_lines: Vec<Cow<'_, str>> = Vec::new();
        while idx < lines.len() {
            let l = lines[idx];
            if l.trim().is_empty() {
                raw_lines.push(Cow::Borrowed(""));
                idx += 1;
            } else if leading_indent_cols(l) >= 4 {
                raw_lines.push(strip_indent_cols(l, 4));
                idx += 1;
            } else {
                break;
            }
        }
        // Trim trailing blank lines per CommonMark §4.4.
        while raw_lines.last().is_some_and(|l| l.trim().is_empty()) {
            raw_lines.pop();
        }
        let code = raw_lines
            .iter()
            .map(Cow::as_ref)
            .collect::<Vec<_>>()
            .join("\n");
        let highlighted = if self.highlight_code_blocks {
            highlight_code_with(self.highlighter, None, &code, &[])
        } else {
            HighlightedCode::new()
        };
        (
            Block::CodeBlock(CodeBlock {
                lang: None,
                title: None,
                highlight_lines: Vec::new(),
                show_line_numbers: false,
                live: false,
                meta: String::new(),
                code,
                highlighted,
                line: line_no,
            }),
            idx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_fenced_code_block(
        &mut self,
        lines: &[&str],
        start: usize,
        base_line: usize,
        fence_indent: usize,
        fence_ch: u8,
        fence_len: usize,
        info: &str,
    ) -> (Block, usize) {
        let line_no = base_line + start;
        let mut idx = start + 1;
        let mut code_lines: Vec<Cow<'_, str>> = Vec::new();
        while idx < lines.len() {
            let raw = lines[idx];
            if leading_indent_cols(raw) < 4 {
                let t = raw.trim();
                let run = t.bytes().take_while(|&b| b == fence_ch).count();
                if run >= fence_len && t[run..].trim().is_empty() {
                    idx += 1;
                    break;
                }
            }
            code_lines.push(strip_indent_cols(raw, fence_indent));
            idx += 1;
        }
        let meta = parse_code_meta(info);
        let code = if meta.lang.as_deref() == Some("rust") {
            fence::strip_rustdoc_hidden_lines(&code_lines)
        } else {
            code_lines
                .iter()
                .map(Cow::as_ref)
                .collect::<Vec<_>>()
                .join("\n")
        };
        let highlighted = if self.highlight_code_blocks {
            highlight_code_with(
                self.highlighter,
                meta.lang.as_deref(),
                &code,
                &meta.highlight_lines,
            )
        } else {
            HighlightedCode::new()
        };

        if meta.live {
            let live_idx = self.live_blocks.len() + 1;
            let stem = crate::ast::slugify(&self.route_prefix);
            self.live_blocks.push(LiveBlock {
                id: format!("{stem}-live-{live_idx}"),
                lang: meta.lang.clone().unwrap_or_else(|| "rust".to_string()),
                title: meta.title.clone(),
                code: code.clone(),
                line: line_no,
            });
        }

        (
            Block::CodeBlock(CodeBlock {
                lang: meta.lang,
                title: meta.title,
                highlight_lines: meta.highlight_lines,
                show_line_numbers: meta.show_line_numbers,
                live: meta.live,
                meta: info.trim().to_string(),
                code,
                highlighted,
                line: line_no,
            }),
            idx,
        )
    }

    fn parse_math_block(
        &self,
        lines: &[&str],
        start: usize,
        base_line: usize,
        open: MathBlockOpen<'_>,
    ) -> (Block, usize) {
        let line_no = base_line + start;
        match open {
            MathBlockOpen::SingleLine(latex) => (
                Block::Math {
                    latex: latex.to_string(),
                    line: line_no,
                },
                start + 1,
            ),
            MathBlockOpen::MultiLine { indent } => {
                let mut idx = start + 1;
                let mut math_lines: Vec<Cow<'_, str>> = Vec::new();
                while idx < lines.len() {
                    let raw = lines[idx];
                    if is_math_block_close(raw) {
                        idx += 1;
                        break;
                    }
                    math_lines.push(strip_indent_cols(raw, indent));
                    idx += 1;
                }
                let joined = math_lines
                    .iter()
                    .map(Cow::as_ref)
                    .collect::<Vec<_>>()
                    .join("\n");
                (
                    Block::Math {
                        latex: joined.trim().to_string(),
                        line: line_no,
                    },
                    idx,
                )
            }
        }
    }

    fn parse_table(
        &mut self,
        lines: &[&str],
        start: usize,
        base_line: usize,
        alignments: Vec<MdxTableAlign>,
    ) -> (Block, usize) {
        let header_cells = split_table_cells(lines[start]);
        let col_count = alignments.len();
        let headers: Vec<Vec<Inline>> = header_cells
            .into_iter()
            .take(col_count)
            .map(|c| {
                parse_inlines_with_defs(
                    c.trim(),
                    SourcePos::new(base_line + start, 1),
                    self.fm,
                    Some(&self.link_defs),
                )
            })
            .collect();

        let mut rows = Vec::new();
        let mut idx = start + 2;
        while idx < lines.len() {
            if lines[idx].trim().is_empty()
                || leading_indent_cols(lines[idx]) >= 4
                || is_table_body_interrupter(lines[idx])
            {
                break;
            }
            let raw_cells = split_table_cells(lines[idx]);
            let mut row = Vec::with_capacity(col_count);
            for c_idx in 0..col_count {
                let cell = raw_cells.get(c_idx).map_or("", |s| s.trim());
                row.push(parse_inlines_with_defs(
                    cell,
                    SourcePos::new(base_line + idx, 1),
                    self.fm,
                    Some(&self.link_defs),
                ));
            }
            rows.push(row);
            idx += 1;
        }

        (
            Block::Table {
                alignments,
                headers,
                rows,
                line: base_line + start,
            },
            idx,
        )
    }

    fn parse_paragraph_or_setext(
        &mut self,
        lines: &[&str],
        start: usize,
        base_line: usize,
    ) -> (Block, usize) {
        let mut para_lines = vec![lines[start].trim_start()];
        let mut idx = start + 1;
        let mut setext_level: Option<u8> = None;

        while idx < lines.len() {
            let raw = lines[idx];
            if raw.trim().is_empty() {
                break;
            }
            // CommonMark §4.3: Setext heading underline closes paragraph as H1/H2.
            if let Some(level) = parse_setext_underline(raw) {
                setext_level = Some(level);
                idx += 1;
                break;
            }
            if is_paragraph_interrupter(raw) {
                break;
            }
            if idx + 1 < lines.len() && is_table_header_and_sep(raw, lines[idx + 1]).is_some() {
                break;
            }
            para_lines.push(raw.trim_start());
            idx += 1;
        }

        let joined = para_lines.join("\n");
        let col = lines[start].len() - lines[start].trim_start().len() + 1;
        let pos = SourcePos::new(base_line + start, col);

        if let Some(level) = setext_level {
            (self.make_heading(level, joined.trim(), pos), idx)
        } else {
            let content = parse_inlines_with_defs(&joined, pos, self.fm, Some(&self.link_defs));
            (
                Block::Paragraph {
                    content,
                    line: base_line + start,
                },
                idx,
            )
        }
    }
}

pub(super) fn is_paragraph_interrupter(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }
    if leading_indent_cols(line) >= 4 {
        return false;
    }
    is_table_body_interrupter(line)
}

pub(super) fn is_non_para_quote_line(line: &str) -> bool {
    let trimmed = line.trim();
    parse_code_fence_open(line).is_some()
        || parse_math_block_open(line).is_some()
        || parse_directive_open(trimmed, 3).is_some()
        || parse_atx_heading(line).is_some()
        || is_thematic_break(line)
        || starts_with_component_tag(trimmed)
}

fn is_table_body_interrupter(line: &str) -> bool {
    let trimmed = line.trim();
    parse_code_fence_open(line).is_some()
        || parse_math_block_open(line).is_some()
        || parse_directive_open(trimmed, 3).is_some()
        || parse_atx_heading(line).is_some()
        || is_thematic_break(line)
        || strip_blockquote_prefix(line).is_some()
        || starts_with_component_tag(trimmed)
        || starts_with_details_open(trimmed)
        || starts_with_dangerous_html_block(trimmed)
        || parse_list_marker(line).is_some_and(|m| m.can_interrupt_paragraph)
}
