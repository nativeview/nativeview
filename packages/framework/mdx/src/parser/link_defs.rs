//! CommonMark §4.7 link reference definition parser and document-wide pre-scanner.

use crate::inline::{LinkDef, LinkDefMap, normalize_link_label, parse_link_title, unescape_and_decode};

use super::blocks::{
    leading_indent_cols, parse_atx_heading, parse_code_fence_open, parse_list_marker,
    strip_blockquote_prefix,
};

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

    // Build a bounded window (CommonMark labels <= 999 chars; definitions span only a few lines)
    // stopping at the first blank line or EOF so we can scan label, destination, and title cleanly.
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
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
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

    // Track where the destination's line ends in case an optional next-line title rolls back.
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
                // Next-line title had trailing non-ws garbage -> roll back to destination-only.
                (None, dest_only_end_offset)
            } else {
                // Same-line title had trailing non-ws garbage -> entire definition fails.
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
/// ignoring fenced code blocks, indented code blocks, and lines inside open paragraphs.
pub(crate) fn collect_link_defs(lines: &[&str]) -> LinkDefMap {
    let mut defs = LinkDefMap::new();
    scan_defs_into(lines, &mut defs, 0);
    defs
}

fn scan_defs_into(lines: &[&str], defs: &mut LinkDefMap, depth: usize) {
    if depth >= 16 {
        return;
    }
    let mut i = 0usize;
    let mut in_paragraph = false;
    let mut in_fence: Option<(u8, usize)> = None;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if let Some((fch, flen)) = in_fence {
            let run = trimmed.bytes().take_while(|&b| b == fch).count();
            if run >= flen && trimmed[run..].trim().is_empty() {
                in_fence = None;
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
            let refs: Vec<&str> = inner.iter().map(|c| c.as_ref()).collect();
            scan_defs_into(&refs, defs, depth + 1);
            in_paragraph = false;
            continue;
        }

        if parse_atx_heading(line).is_some() {
            in_paragraph = false;
            i += 1;
            continue;
        }

        if !in_paragraph && let Some((key, def, next_i)) = parse_link_ref_def(lines, i) {
            defs.entry(key).or_insert(def);
            i = next_i;
            continue;
        }

        if let Some(m) = parse_list_marker(line) {
            let rest = m.rest;
            if rest.trim_start().starts_with('[')
                && let Some((key, def, _)) = parse_link_ref_def(&[rest], 0)
            {
                defs.entry(key).or_insert(def);
            }
            in_paragraph = false;
            i += 1;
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
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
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
