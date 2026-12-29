//! Leaf block parsers (code blocks, math blocks, GFM tables, paragraphs/setext headings),
//! interrupter predicates, and recursive code-block re-highlighting for [`ParseCtx`].

use std::borrow::Cow;

use crate::ast::{Block, CodeBlock, Inline, LiveBlock, MdxTableAlign, SourcePos};
use crate::directive::parse_directive_open;
use crate::highlight::{CodeHighlighter, HighlightedCode, highlight_code_with};
use crate::inline::parse_inlines_with_defs;
use crate::tag::starts_with_component_tag;

use super::blocks::{
    is_table_header_and_sep, is_thematic_break, leading_indent_cols, parse_atx_heading,
    parse_code_fence_open, parse_code_meta, parse_list_marker, parse_setext_underline,
    split_table_cells, strip_blockquote_prefix, strip_indent_cols,
};
use super::details::{starts_with_dangerous_html_block, starts_with_details_open};
use super::fence;
use super::math::{MathBlockOpen, is_math_block_close, parse_math_block_open};
use super::ParseCtx;

/// Joins `lines` with `'\n'` into a single right-sized `String` without allocating an
/// intermediate `Vec<&str>`.
fn join_cow_lines(lines: &[Cow<'_, str>]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let total: usize = lines.iter().map(|l| l.len()).sum::<usize>() + lines.len() - 1;
    let mut out = String::with_capacity(total);
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(line.as_ref());
    }
    out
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
    pub(super) fn parse_indented_code_block(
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
        let code = join_cow_lines(&raw_lines);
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
    pub(super) fn parse_fenced_code_block(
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
            join_cow_lines(&code_lines)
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

    pub(super) fn parse_math_block(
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
                let joined = join_cow_lines(&math_lines);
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

    pub(super) fn parse_table(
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

    pub(super) fn parse_paragraph_or_setext(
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

pub(crate) fn is_paragraph_interrupter(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }
    if leading_indent_cols(line) >= 4 {
        return false;
    }
    is_table_body_interrupter(line)
}

pub(crate) fn is_non_para_quote_line(line: &str) -> bool {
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
