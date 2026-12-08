//! Container block parsers: blockquotes, lists, and declarative MDX components.

use std::borrow::Cow;

use crate::ast::{Block, ComponentNode, ListItem, SourcePos};
use crate::tag::parse_open_tag;

use super::ParseCtx;
use super::blocks::{
    dedent_common_indent, is_table_header_and_sep, is_thematic_break, leading_indent_cols,
    parse_code_fence_open, parse_list_marker, parse_setext_underline, strip_blockquote_prefix,
    strip_indent_cols,
};
use super::math::{MathBlockOpen, is_math_block_close, parse_math_block_open};
use super::{is_non_para_quote_line, is_paragraph_interrupter};

impl<'a> ParseCtx<'a> {
    pub(super) fn parse_blockquote(
        &mut self,
        lines: &[&str],
        start: usize,
        base_line: usize,
        depth: usize,
    ) -> (Block, usize) {
        let mut inner: Vec<Cow<'_, str>> = Vec::new();
        let mut idx = start;
        while idx < lines.len() {
            if let Some(rest) = strip_blockquote_prefix(lines[idx]) {
                inner.push(rest);
                idx += 1;
            } else {
                // CommonMark §5.1 lazy paragraph continuation line.
                let prev_continues_para = inner.last().is_some_and(|last| {
                    let t = last.trim();
                    !t.is_empty()
                        && leading_indent_cols(last) < 4
                        && !is_non_para_quote_line(last)
                });
                let cur = lines[idx];
                if prev_continues_para
                    && !cur.trim().is_empty()
                    && !is_paragraph_interrupter(cur)
                    && parse_setext_underline(cur).is_none()
                    && !(idx + 1 < lines.len()
                        && is_table_header_and_sep(cur, lines[idx + 1]).is_some())
                {
                    inner.push(Cow::Borrowed(cur));
                    idx += 1;
                } else {
                    break;
                }
            }
        }
        let refs: Vec<&str> = inner.iter().map(Cow::as_ref).collect();
        let blocks = self.parse_lines(&refs, base_line + start, depth + 1);
        (
            Block::Blockquote {
                blocks,
                line: base_line + start,
            },
            idx,
        )
    }

    pub(super) fn try_parse_component(
        &mut self,
        lines: &[&str],
        start: usize,
        base_line: usize,
        depth: usize,
    ) -> Option<(ComponentNode, usize)> {
        let leading_ws = lines[start].len() - lines[start].trim_start().len();
        let start_pos = SourcePos::new(base_line + start, leading_ws + 1);

        let window_end = (start + 32).min(lines.len());
        let mut joined = String::new();
        let mut line_offsets = Vec::with_capacity(window_end - start);
        for (rel, l) in lines[start..window_end].iter().enumerate() {
            line_offsets.push(joined.len());
            if rel == 0 {
                joined.push_str(&l[leading_ws..]);
            } else {
                joined.push_str(l);
            }
            joined.push('\n');
        }

        let tag = parse_open_tag(&joined, start_pos, self.fm)?;
        let end_rel = line_offsets
            .iter()
            .rposition(|&off| off < tag.end_offset)
            .unwrap_or(0);
        let open_end_line_idx = start + end_rel;
        let rest_on_open_line = joined[tag.end_offset..].lines().next().unwrap_or("").trim();

        if tag.self_closing {
            return Some((
                ComponentNode {
                    name: tag.name,
                    props: tag.props,
                    children: Vec::new(),
                    self_closing: true,
                    pos: tag.pos,
                },
                open_end_line_idx + 1,
            ));
        }

        let close_needle = format!("</{}>", tag.name);
        if let Some(close_pos) = rest_on_open_line.find(&close_needle) {
            let inline_body = rest_on_open_line[..close_pos].trim();
            let children = if inline_body.is_empty() {
                Vec::new()
            } else {
                self.parse_lines(&[inline_body], base_line + open_end_line_idx, depth + 1)
            };
            return Some((
                ComponentNode {
                    name: tag.name,
                    props: tag.props,
                    children,
                    self_closing: false,
                    pos: tag.pos,
                },
                open_end_line_idx + 1,
            ));
        }

        let mut body_lines: Vec<&str> = Vec::new();
        let body_base_line = if !rest_on_open_line.is_empty() {
            body_lines.push(rest_on_open_line);
            base_line + open_end_line_idx
        } else {
            base_line + open_end_line_idx + 1
        };

        let mut idx = open_end_line_idx + 1;
        let mut nest = 0usize;
        let mut in_code: Option<(u8, usize)> = None;
        let mut in_math = false;
        let open_prefix = format!("<{}", tag.name);

        while idx < lines.len() {
            let raw = lines[idx];
            let t = raw.trim();
            if in_math {
                if is_math_block_close(raw) {
                    in_math = false;
                }
                body_lines.push(raw);
                idx += 1;
                continue;
            }
            if let Some((fch, flen)) = in_code {
                let run = t.bytes().take_while(|&b| b == fch).count();
                if run >= flen && t[run..].trim().is_empty() {
                    in_code = None;
                }
                body_lines.push(raw);
                idx += 1;
                continue;
            }
            if let Some((_, fch, flen, _)) = parse_code_fence_open(raw) {
                in_code = Some((fch, flen));
                body_lines.push(raw);
                idx += 1;
                continue;
            }
            if matches!(parse_math_block_open(raw), Some(MathBlockOpen::MultiLine { .. })) {
                in_math = true;
                body_lines.push(raw);
                idx += 1;
                continue;
            }
            if t.starts_with(&open_prefix)
                && !t.ends_with("/>")
                && !t.contains(&close_needle)
                && t.as_bytes()
                    .get(open_prefix.len())
                    .is_some_and(|&b| b == b' ' || b == b'>' || b == b'\t')
            {
                nest += 1;
                body_lines.push(raw);
                idx += 1;
                continue;
            }
            if t == close_needle || t.ends_with(&close_needle) {
                if nest == 0 {
                    if let Some(before) = t.strip_suffix(&close_needle)
                        && !before.trim().is_empty()
                    {
                        body_lines.push(before.trim());
                    }
                    idx += 1;
                    break;
                }
                nest -= 1;
            }
            body_lines.push(raw);
            idx += 1;
        }

        let dedented = dedent_common_indent(&body_lines);
        let dedented_refs: Vec<&str> = dedented.iter().map(Cow::as_ref).collect();
        let children = self.parse_lines(&dedented_refs, body_base_line, depth + 1);
        Some((
            ComponentNode {
                name: tag.name,
                props: tag.props,
                children,
                self_closing: false,
                pos: tag.pos,
            },
            idx,
        ))
    }

    pub(super) fn parse_list(
        &mut self,
        lines: &[&str],
        start: usize,
        base_line: usize,
        depth: usize,
    ) -> (Block, usize) {
        let first = parse_list_marker(lines[start])
            .expect("parse_list is only called when lines[start] has a list marker");
        let ordered = first.ordered;
        let delimiter = first.delimiter;
        let start_num = first.number.unwrap_or(1);
        let base_indent = first.indent;
        let mut items = Vec::new();
        let mut idx = start;

        while idx < lines.len() {
            let Some(marker) = parse_list_marker(lines[idx]) else {
                break;
            };
            if marker.ordered != ordered
                || marker.delimiter != delimiter
                || marker.indent < base_indent
                || marker.indent >= base_indent + 4
            {
                break;
            }
            if is_thematic_break(lines[idx]) {
                break;
            }

            let item_line = base_line + idx;
            let content_indent = marker.content_indent;
            let mut in_fence: Option<(u8, usize)> =
                parse_code_fence_open(marker.rest.as_ref()).map(|(_, ch, len, _)| (ch, len));
            let mut in_math = matches!(
                parse_math_block_open(marker.rest.as_ref()),
                Some(MathBlockOpen::MultiLine { .. })
            );
            let mut just_closed_fence = false;
            let mut item_lines: Vec<Cow<'_, str>> = vec![marker.rest];
            idx += 1;

            while idx < lines.len() {
                let raw = lines[idx];
                if in_math {
                    let stripped = strip_indent_cols(raw, content_indent);
                    if is_math_block_close(stripped.as_ref()) {
                        in_math = false;
                        just_closed_fence = true;
                    }
                    item_lines.push(stripped);
                    idx += 1;
                    continue;
                }
                if let Some((fch, flen)) = in_fence {
                    let stripped = strip_indent_cols(raw, content_indent);
                    if leading_indent_cols(stripped.as_ref()) < 4 {
                        let t = stripped.trim();
                        let run = t.bytes().take_while(|&b| b == fch).count();
                        if run >= flen && t[run..].trim().is_empty() {
                            in_fence = None;
                            just_closed_fence = true;
                        }
                    }
                    item_lines.push(stripped);
                    idx += 1;
                    continue;
                }

                if raw.trim().is_empty() {
                    if let Some(next_nb) = lines[idx + 1..].iter().position(|l| !l.trim().is_empty())
                    {
                        let next_line = lines[idx + 1 + next_nb];
                        if leading_indent_cols(next_line) >= content_indent {
                            for _ in 0..=next_nb {
                                item_lines.push(Cow::Borrowed(""));
                            }
                            just_closed_fence = false;
                            idx += next_nb + 1;
                            continue;
                        }
                    }
                    break;
                }

                let ind = leading_indent_cols(raw);
                if ind >= content_indent {
                    let stripped = strip_indent_cols(raw, content_indent);
                    if let Some((_, ch, len, _)) = parse_code_fence_open(stripped.as_ref()) {
                        in_fence = Some((ch, len));
                    } else if matches!(
                        parse_math_block_open(stripped.as_ref()),
                        Some(MathBlockOpen::MultiLine { .. })
                    ) {
                        in_math = true;
                    }
                    just_closed_fence = false;
                    item_lines.push(stripped);
                    idx += 1;
                } else {
                    let prev_continues_para = !just_closed_fence
                        && item_lines.last().is_some_and(|last| {
                            let t = last.trim();
                            !t.is_empty()
                                && leading_indent_cols(last) < 4
                                && !is_non_para_quote_line(last)
                        });
                    if prev_continues_para
                        && parse_list_marker(raw).is_none()
                        && !is_paragraph_interrupter(raw)
                        && parse_setext_underline(raw).is_none()
                        && !(idx + 1 < lines.len()
                            && is_table_header_and_sep(raw, lines[idx + 1]).is_some())
                    {
                        item_lines.push(Cow::Borrowed(raw.trim_start()));
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }

            let refs: Vec<&str> = item_lines.iter().map(Cow::as_ref).collect();
            let blocks = self.parse_lines(&refs, item_line, depth + 1);
            items.push(ListItem {
                checked: marker.checked,
                blocks,
                line: item_line,
            });

            // Skip blank lines between sibling items of the same list (loose lists).
            if let Some(next_nb) = lines[idx..].iter().position(|l| !l.trim().is_empty())
                && next_nb > 0
            {
                let candidate = lines[idx + next_nb];
                if !is_thematic_break(candidate)
                    && let Some(next_m) = parse_list_marker(candidate)
                    && next_m.ordered == ordered
                    && next_m.delimiter == delimiter
                    && next_m.indent >= base_indent
                    && next_m.indent < base_indent + 4
                {
                    idx += next_nb;
                }
            }
        }

        (
            Block::List {
                ordered,
                start: start_num,
                items,
                line: base_line + start,
            },
            idx,
        )
    }
}
