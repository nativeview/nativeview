//! Block-level CommonMark + GFM + Fenced Directive + Declarative MDX parser.

use crate::ast::{Block, Frontmatter, Inline, LiveBlock, SlugGenerator, SourcePos, TocHeading};
use crate::directive::{parse_directive_block, parse_directive_open};
use crate::highlight::CodeHighlighter;
use crate::inline::{LinkDefMap, inline_plain_text, parse_inlines_with_defs};
use crate::tag::starts_with_component_tag;

mod blocks;
mod containers;
mod details;
mod fence;
mod leaf;
mod link_defs;
mod math;
mod plain_text;

use self::details::{
    parse_details_block, starts_with_dangerous_html_block, starts_with_details_open,
    strip_dangerous_html_block,
};

pub(crate) use self::blocks::{
    dedent_common_indent, is_table_header_and_sep, is_thematic_break, leading_indent_cols,
    looks_like_table_row, parse_atx_heading, parse_code_fence_open, parse_list_marker,
    parse_setext_underline, strip_blockquote_prefix, strip_indent_cols, strip_quotes,
    tokenize_meta,
};
pub(crate) use self::leaf::rehighlight_blocks;
pub(super) use self::leaf::{is_non_para_quote_line, is_paragraph_interrupter};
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

            if let Some(first_marker) = parse_list_marker(line) {
                let (block, next_i) = self.parse_list(lines, i, base_line, depth, first_marker);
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

    pub(super) fn make_heading(&mut self, level: u8, raw_text: &str, pos: SourcePos) -> Block {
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
}
