//! CommonMark §4.7 link reference definition parser and document-wide pre-scanner.

use std::borrow::Cow;

use crate::directive::{is_directive_close, parse_directive_open};
use crate::inline::{
    LinkDef, LinkDefMap, normalize_link_label, parse_link_title, unescape_and_decode,
};
use crate::tag::starts_with_component_tag;

use super::MAX_BLOCK_DEPTH;
use super::blocks::{
    dedent_common_indent, is_thematic_break, leading_indent_cols, parse_atx_heading,
    parse_code_fence_open, parse_list_marker, parse_setext_underline, strip_blockquote_prefix,
    strip_indent_cols,
};
use super::math::{MathBlockOpen, is_math_block_close, parse_math_block_open};

/// Try to parse a CommonMark §4.7 link reference definition starting at `lines[start]`.
///
/// Returns `(normalized_label, LinkDef, next_line_idx)` on success.
pub(crate) fn parse_link_ref_def(
    lines: &[&str],
    start: usize,
) -> Option<(String, LinkDef, usize)> {
    let first = *lines.get(start)?;
    if leading_indent_cols(first) >= 4 {
        return None;
    }
    let trimmed_first = first.trim_start_matches([' ', '\t']);
    if !trimmed_first.starts_with('[') {
        return None;
    }

    let mut joined = String::new();
    let mut line_starts: Vec<usize> = Vec::new();
    let mut end_idx = start;
    let max_lines = (start + 32).min(lines.len());
    while end_idx < max_lines {
        let l = lines[end_idx];
        if end_idx > start && l.trim().is_empty() {
            break;
        }
        line_starts.push(joined.len());
        joined.push_str(l);
        joined.push('\n');
        end_idx += 1;
    }
    if joined.is_empty() {
        return None;
    }

    let bytes = joined.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    i += 1;
    let label_start = i;
    let mut found_close = false;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
            i += 2;
            continue;
        }
        if bytes[i] == b'[' {
            return None;
        }
        if bytes[i] == b']' {
            found_close = true;
            break;
        }
        i += 1;
    }
    if !found_close {
        return None;
    }
    let raw_label = &joined[label_start..i];
    if raw_label.len() > 999 || raw_label.trim().is_empty() {
        return None;
    }
    i += 1; // ']'
    if bytes.get(i) != Some(&b':') {
        return None;
    }
    i += 1; // ':'

    // Optional spaces/tabs and up to one line ending before destination.
    skip_spaces_tabs(bytes, &mut i);
    if bytes.get(i) == Some(&b'\n') {
        i += 1;
        skip_spaces_tabs(bytes, &mut i);
    }
    if i >= bytes.len() || bytes[i] == b'\n' {
        return None;
    }

    // Parse destination: `<...>` or bare balanced-paren token.
    let (url, after_dest) = parse_def_destination(&joined, i)?;
    let mut pos = after_dest;

    let mut ws_after_dest = pos;
    skip_spaces_tabs(bytes, &mut ws_after_dest);
    let dest_line_clean = ws_after_dest >= bytes.len() || bytes[ws_after_dest] == b'\n';
    let dest_only_end_offset = if ws_after_dest < bytes.len() && bytes[ws_after_dest] == b'\n' {
        ws_after_dest + 1
    } else {
        ws_after_dest
    };

    // Attempt to parse optional title (same line or next line).
    let had_ws_or_nl = {
        let before = pos;
        skip_spaces_tabs(bytes, &mut pos);
        let nl = if bytes.get(pos) == Some(&b'\n') {
            pos += 1;
            skip_spaces_tabs(bytes, &mut pos);
            true
        } else {
            false
        };
        (pos > before, nl)
    };

    let (title, final_end_offset) = if had_ws_or_nl.0
        && pos < bytes.len()
        && matches!(bytes[pos], b'"' | b'\'' | b'(')
    {
        if let Some((parsed_title, after_title)) = parse_link_title(&joined, pos) {
            let mut tail = after_title;
            skip_spaces_tabs(bytes, &mut tail);
            if tail >= bytes.len() || bytes[tail] == b'\n' {
                let end_off = if tail < bytes.len() && bytes[tail] == b'\n' {
                    tail + 1
                } else {
                    tail
                };
                (Some(parsed_title), end_off)
            } else if had_ws_or_nl.1 && dest_line_clean {
                (None, dest_only_end_offset)
            } else {
                return None;
            }
        } else if had_ws_or_nl.1 && dest_line_clean {
            (None, dest_only_end_offset)
        } else {
            return None;
        }
    } else if dest_line_clean {
        (None, dest_only_end_offset)
    } else {
        return None;
    };

    let lines_consumed = line_starts
        .iter()
        .filter(|&&off| off < final_end_offset)
        .count()
        .max(1);
    let key = normalize_link_label(raw_label);
    if key.is_empty() {
        return None;
    }

    Some((key, LinkDef { url, title }, start + lines_consumed))
}

/// Pre-scan `lines` for CommonMark link reference definitions (supporting forward references),
/// matching `parse_lines` semantics for code fences, indented code, Setext headings, thematic
/// breaks, blockquotes, lists, directives, and open paragraphs.
pub(crate) fn collect_link_defs(lines: &[&str]) -> LinkDefMap {
    let mut defs = LinkDefMap::new();
    scan_defs_into(lines, &mut defs, 0);
    defs
}

fn scan_defs_into(lines: &[&str], defs: &mut LinkDefMap, depth: usize) {
    if depth >= MAX_BLOCK_DEPTH {
        return;
    }
    let mut i = 0usize;
    let mut in_paragraph = false;
    let mut in_fence: Option<(u8, usize)> = None;
    let mut in_math = false;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if in_math {
            if is_math_block_close(line) {
                in_math = false;
            }
            i += 1;
            continue;
        }

        if let Some((fch, flen)) = in_fence {
            if leading_indent_cols(line) < 4 {
                let run = trimmed.bytes().take_while(|&b| b == fch).count();
                if run >= flen && trimmed[run..].trim().is_empty() {
                    in_fence = None;
                }
            }
            i += 1;
            continue;
        }

        if trimmed.is_empty() {
            in_paragraph = false;
            i += 1;
            continue;
        }

        if !in_paragraph && leading_indent_cols(line) >= 4 {
            i += 1;
            continue;
        }

        if let Some((_, fch, flen, _)) = parse_code_fence_open(line) {
            in_fence = Some((fch, flen));
            in_paragraph = false;
            i += 1;
            continue;
        }

        if let Some(math_open) = parse_math_block_open(line) {
            if matches!(math_open, MathBlockOpen::MultiLine { .. }) {
                in_math = true;
            }
            in_paragraph = false;
            i += 1;
            continue;
        }

        if in_paragraph && parse_setext_underline(line).is_some() {
            in_paragraph = false;
            i += 1;
            continue;
        }

        if let Some(header) = parse_directive_open(trimmed, 3) {
            in_paragraph = false;
            let body_start = i + 1;
            let mut j = body_start;
            let mut nest = 0usize;
            let mut dir_fence: Option<(u8, usize)> = None;
            let mut dir_math = false;
            while j < lines.len() {
                let t = lines[j].trim();
                if dir_math {
                    if is_math_block_close(lines[j]) {
                        dir_math = false;
                    }
                    j += 1;
                    continue;
                }
                if let Some((fc, fl)) = dir_fence {
                    if leading_indent_cols(lines[j]) < 4 {
                        let run = t.bytes().take_while(|&b| b == fc).count();
                        if run >= fl && t[run..].trim().is_empty() {
                            dir_fence = None;
                        }
                    }
                    j += 1;
                    continue;
                }
                if let Some((_, fc, fl, _)) = parse_code_fence_open(lines[j]) {
                    dir_fence = Some((fc, fl));
                    j += 1;
                    continue;
                }
                if matches!(
                    parse_math_block_open(lines[j]),
                    Some(MathBlockOpen::MultiLine { .. })
                ) {
                    dir_math = true;
                    j += 1;
                    continue;
                }
                if parse_directive_open(t, 3).is_some() {
                    nest += 1;
                } else if is_directive_close(t, header.colons) {
                    if nest == 0 {
                        break;
                    }
                    nest -= 1;
                }
                j += 1;
            }
            let dedented = dedent_common_indent(&lines[body_start..j]);
            let refs: Vec<&str> = dedented.iter().map(Cow::as_ref).collect();
            scan_defs_into(&refs, defs, depth + 1);
            i = (j + 1).min(lines.len());
            continue;
        }

        if parse_atx_heading(line).is_some()
            || is_thematic_break(line)
            || starts_with_component_tag(trimmed)
        {
            in_paragraph = false;
            i += 1;
            continue;
        }

        if strip_blockquote_prefix(line).is_some() {
            let mut inner = Vec::new();
            while i < lines.len() {
                if let Some(stripped) = strip_blockquote_prefix(lines[i]) {
                    inner.push(stripped);
                    i += 1;
                } else {
                    break;
                }
            }
            let refs: Vec<&str> = inner.iter().map(Cow::as_ref).collect();
            scan_defs_into(&refs, defs, depth + 1);
            in_paragraph = false;
            continue;
        }

        if !in_paragraph && let Some((key, def, next_i)) = parse_link_ref_def(lines, i) {
            defs.entry(key).or_insert(def);
            i = next_i;
            continue;
        }

        if let Some(m) = parse_list_marker(line)
            && (!in_paragraph || m.can_interrupt_paragraph)
        {
            let content_indent = m.content_indent;
            let mut item_fence =
                parse_code_fence_open(m.rest.as_ref()).map(|(_, ch, len, _)| (ch, len));
            let mut item_math = item_fence.is_none()
                && matches!(
                    parse_math_block_open(m.rest.as_ref()),
                    Some(MathBlockOpen::MultiLine { .. })
                );
            let mut item_lines: Vec<Cow<'_, str>> = vec![m.rest];
            i += 1;
            while i < lines.len() {
                let raw = lines[i];
                if item_math {
                    let stripped = strip_indent_cols(raw, content_indent);
                    if is_math_block_close(stripped.as_ref()) {
                        item_math = false;
                    }
                    item_lines.push(stripped);
                    i += 1;
                    continue;
                }
                if let Some((fch, flen)) = item_fence {
                    let stripped = strip_indent_cols(raw, content_indent);
                    if leading_indent_cols(stripped.as_ref()) < 4 {
                        let t = stripped.trim();
                        let run = t.bytes().take_while(|&b| b == fch).count();
                        if run >= flen && t[run..].trim().is_empty() {
                            item_fence = None;
                        }
                    }
                    item_lines.push(stripped);
                    i += 1;
                    continue;
                }
                if raw.trim().is_empty() {
                    if let Some(next_nb) =
                        lines[i + 1..].iter().position(|l| !l.trim().is_empty())
                        && leading_indent_cols(lines[i + 1 + next_nb]) >= content_indent
                    {
                        for _ in 0..=next_nb {
                            item_lines.push(Cow::Borrowed(""));
                        }
                        i += next_nb + 1;
                        continue;
                    }
                    break;
                }
                if leading_indent_cols(raw) >= content_indent {
                    let stripped = strip_indent_cols(raw, content_indent);
                    if let Some((_, ch, len, _)) = parse_code_fence_open(stripped.as_ref()) {
                        item_fence = Some((ch, len));
                    } else if matches!(
                        parse_math_block_open(stripped.as_ref()),
                        Some(MathBlockOpen::MultiLine { .. })
                    ) {
                        item_math = true;
                    }
                    item_lines.push(stripped);
                    i += 1;
                } else {
                    break;
                }
            }
            let refs: Vec<&str> = item_lines.iter().map(Cow::as_ref).collect();
            scan_defs_into(&refs, defs, depth + 1);
            in_paragraph = false;
            continue;
        }

        in_paragraph = true;
        i += 1;
    }
}

fn parse_def_destination(src: &str, start: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    let mut i = start;
    if bytes.get(i) == Some(&b'<') {
        i += 1;
        let body_start = i;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
                i += 2;
                continue;
            }
            if bytes[i] == b'\n' || bytes[i] == b'<' {
                return None;
            }
            if bytes[i] == b'>' {
                return Some((unescape_and_decode(&src[body_start..i]), i + 1));
            }
            i += 1;
        }
        return None;
    }

    let body_start = i;
    let mut paren_depth = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
            i += 2;
            continue;
        }
        if b.is_ascii_whitespace() || b.is_ascii_control() {
            break;
        }
        if b == b'(' {
            paren_depth += 1;
            if paren_depth > 32 {
                return None;
            }
        } else if b == b')' {
            if paren_depth == 0 {
                return None;
            }
            paren_depth -= 1;
        }
        i += 1;
    }
    if i == body_start || paren_depth != 0 {
        return None;
    }
    Some((unescape_and_decode(&src[body_start..i]), i))
}

fn skip_spaces_tabs(bytes: &[u8], i: &mut usize) {
    while *i < bytes.len() && matches!(bytes[*i], b' ' | b'\t') {
        *i += 1;
    }
}
