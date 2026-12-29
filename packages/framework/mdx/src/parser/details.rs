//! Block-level sanitized HTML support: `<details>` / `<summary>` disclosure containers and
//! stripping of multi-line dangerous HTML blocks (`<script>`, `<style>`, `<iframe>`, `<svg>`,
//! `<object>`, HTML comments).

use crate::ast::{Block, Inline, SourcePos};
use crate::inline::html::{is_dangerous_paired_tag, is_dangerous_void_tag};
use crate::inline::parse_inlines_with_defs;
use crate::parser::{ParseCtx, dedent_common_indent, parse_code_fence_open};

/// Returns `true` when `trimmed` begins with a `<details>` or `<details ...>` opening tag.
pub(crate) fn starts_with_details_open(trimmed: &str) -> bool {
    parse_details_open_tag(trimmed).is_some()
}

/// Returns `true` when `trimmed` begins with a dangerous block-level HTML tag or HTML comment
/// that must be stripped cleanly at block level.
pub(crate) fn starts_with_dangerous_html_block(trimmed: &str) -> bool {
    if trimmed.starts_with("<!--") {
        return true;
    }
    parse_dangerous_block_tag_name(trimmed).is_some()
}

/// Consumes a dangerous block-level HTML construct (`<script>...</script>`, `<style>...</style>`,
/// `<iframe>...</iframe>`, `<svg>...</svg>`, `<object>...</object>`, `<!-- ... -->`, etc.)
/// starting at `lines[start]`, returning the next line index to continue parsing.
pub(crate) fn strip_dangerous_html_block(lines: &[&str], start: usize) -> Option<usize> {
    let trimmed = lines[start].trim();
    if trimmed.starts_with("<!--") {
        if trimmed.contains("-->") {
            return Some(start + 1);
        }
        let mut idx = start + 1;
        while idx < lines.len() {
            if lines[idx].contains("-->") {
                return Some(idx + 1);
            }
            idx += 1;
        }
        return Some(lines.len());
    }

    let (tag, self_closing) = parse_dangerous_block_tag_name(trimmed)?;
    if self_closing || is_dangerous_void_tag(&tag) {
        return Some(start + 1);
    }

    let close_needle = format!("</{tag}");
    if contains_close_tag_ci(trimmed, &close_needle) {
        return Some(start + 1);
    }
    let mut idx = start + 1;
    while idx < lines.len() {
        if contains_close_tag_ci(lines[idx], &close_needle) {
            return Some(idx + 1);
        }
        idx += 1;
    }
    Some(lines.len())
}

/// Parses a `<details>` / `<summary>` block (supporting arbitrary nested Markdown blocks and
/// nested `<details>`), discarding all disallowed attributes (`ontoggle`, `onclick`, `style`, ...).
pub(crate) fn parse_details_block(
    lines: &[&str],
    start: usize,
    base_line: usize,
    ctx: &mut ParseCtx<'_>,
    depth: usize,
) -> Option<(Block, Option<Block>, usize)> {
    let first_trimmed = lines[start].trim();
    let (open, tag_end) = parse_details_open_tag(first_trimmed)?;
    let line_no = base_line + start;

    let mut raw_body: Vec<String> = Vec::new();
    let after_open = &first_trimmed[tag_end..];
    let mut next_idx = start + 1;

    // Handle single-line `<details><summary>...</summary>...</details>` plus any trailing prose.
    if let Some((before_close, after_close, found_close)) = scan_details_line_depth(after_open, 1) {
        if found_close == 0 {
            if !before_close.trim().is_empty() {
                raw_body.push(before_close.to_string());
            }
            let trailing = parse_trailing_after_details(after_close, line_no, ctx);
            return Some((
                build_details_block(raw_body, open, line_no, ctx, depth),
                trailing,
                next_idx,
            ));
        }
        if !after_open.trim().is_empty() {
            raw_body.push(after_open.to_string());
        }
        let mut nest_depth = found_close;
        let mut in_fence: Option<(u8, usize)> = None;
        let mut trailing: Option<Block> = None;

        while next_idx < lines.len() && nest_depth > 0 {
            let line = lines[next_idx];
            if let Some((f_ch, f_len)) = in_fence {
                raw_body.push(line.to_string());
                let t = line.trim();
                let run = t.bytes().take_while(|&b| b == f_ch).count();
                if run >= f_len && t[run..].trim().is_empty() {
                    in_fence = None;
                }
                next_idx += 1;
                continue;
            }
            if let Some((_, f_ch, f_len, _)) = parse_code_fence_open(line) {
                in_fence = Some((f_ch, f_len));
                raw_body.push(line.to_string());
                next_idx += 1;
                continue;
            }
            let (before_close, after_close, new_depth) = scan_details_line_depth(line, nest_depth)?;
            nest_depth = new_depth;
            if nest_depth == 0 {
                if !before_close.trim().is_empty() {
                    raw_body.push(before_close.to_string());
                }
                trailing = parse_trailing_after_details(after_close, base_line + next_idx, ctx);
                next_idx += 1;
                break;
            }
            raw_body.push(line.to_string());
            next_idx += 1;
        }
        Some((
            build_details_block(raw_body, open, line_no, ctx, depth),
            trailing,
            next_idx,
        ))
    } else {
        None
    }
}

fn parse_trailing_after_details(after_close: &str, line_no: usize, ctx: &ParseCtx<'_>) -> Option<Block> {
    let trimmed = after_close.trim();
    if trimmed.is_empty() {
        return None;
    }
    let content = parse_inlines_with_defs(
        trimmed,
        SourcePos::new(line_no, 1),
        ctx.fm,
        Some(&ctx.link_defs),
    );
    (!content.is_empty()).then_some(Block::Paragraph {
        content,
        line: line_no,
    })
}

fn build_details_block(
    raw_body: Vec<String>,
    open: bool,
    line_no: usize,
    ctx: &mut ParseCtx<'_>,
    depth: usize,
) -> Block {
    let refs: Vec<&str> = raw_body.iter().map(String::as_str).collect();
    let dedented = dedent_common_indent(&refs);
    let inner_lines: Vec<&str> = dedented.iter().map(|c| c.as_ref()).collect();

    let (summary, body_start_idx, trailing_after_summary) =
        extract_summary(&inner_lines, line_no, ctx);

    let mut body_lines: Vec<String> = Vec::new();
    if let Some(rest) = trailing_after_summary
        && !rest.trim().is_empty()
    {
        body_lines.push(rest);
    }
    for &l in inner_lines.get(body_start_idx..).unwrap_or(&[]) {
        body_lines.push(l.to_string());
    }
    let body_refs: Vec<&str> = body_lines.iter().map(String::as_str).collect();
    let blocks = ctx.parse_lines(&body_refs, line_no + 1, depth + 1);

    Block::Details {
        summary,
        blocks,
        open,
        line: line_no,
    }
}

fn extract_summary(
    lines: &[&str],
    base_line: usize,
    ctx: &ParseCtx<'_>,
) -> (Vec<Inline>, usize, Option<String>) {
    let mut first = 0usize;
    while first < lines.len() && lines[first].trim().is_empty() {
        first += 1;
    }
    let Some(&line) = lines.get(first) else {
        return (default_summary(), first, None);
    };
    let trimmed = line.trim();
    let Some(open_end) = parse_summary_open_tag(trimmed) else {
        return (default_summary(), first, None);
    };
    let rest = &trimmed[open_end..];
    if let Some((close_idx, close_end)) = find_summary_close_tag(rest) {
        let raw_summary = rest[..close_idx].trim();
        let summary = if raw_summary.is_empty() {
            default_summary()
        } else {
            parse_inlines_with_defs(
                raw_summary,
                SourcePos::new(base_line + first, 1),
                ctx.fm,
                Some(&ctx.link_defs),
            )
        };
        let trailing = rest[close_end..].trim();
        let trailing_opt = (!trailing.is_empty()).then(|| trailing.to_string());
        return (summary, first + 1, trailing_opt);
    }

    // Multi-line `<summary>...\n...</summary>`.
    let mut parts = Vec::new();
    if !rest.trim().is_empty() {
        parts.push(rest.trim().to_string());
    }
    let mut idx = first + 1;
    let mut trailing_opt = None;
    while idx < lines.len() {
        let l = lines[idx];
        if let Some((close_idx, close_end)) = find_summary_close_tag(l) {
            let before = l[..close_idx].trim();
            if !before.is_empty() {
                parts.push(before.to_string());
            }
            let after = l[close_end..].trim();
            if !after.is_empty() {
                trailing_opt = Some(after.to_string());
            }
            idx += 1;
            break;
        }
        parts.push(l.trim().to_string());
        idx += 1;
    }
    let joined = parts.join(" ");
    let summary = if joined.trim().is_empty() {
        default_summary()
    } else {
        parse_inlines_with_defs(
            joined.trim(),
            SourcePos::new(base_line + first, 1),
            ctx.fm,
            Some(&ctx.link_defs),
        )
    };
    (summary, idx, trailing_opt)
}

fn default_summary() -> Vec<Inline> {
    vec![Inline::Text("Details".to_string())]
}

/// Parses `<details ...>` at byte 0, returning `(is_open, end_offset)`.
fn parse_details_open_tag(trimmed: &str) -> Option<(bool, usize)> {
    let bytes = trimmed.as_bytes();
    if bytes.len() < 9 || bytes[0] != b'<' {
        return None;
    }
    if !trimmed.get(1..8)?.eq_ignore_ascii_case("details") {
        return None;
    }
    let after = *bytes.get(8)?;
    if !matches!(after, b'>' | b' ' | b'\t') {
        return None;
    }
    let close_gt = find_tag_end(trimmed)?;
    let attrs_raw = &trimmed[8..close_gt];
    if attrs_raw.trim_end().ends_with('/') {
        return None;
    }
    let open = has_open_attribute(attrs_raw);
    Some((open, close_gt + 1))
}

fn parse_summary_open_tag(trimmed: &str) -> Option<usize> {
    let bytes = trimmed.as_bytes();
    if bytes.len() < 9 || bytes[0] != b'<' {
        return None;
    }
    if !trimmed.get(1..8)?.eq_ignore_ascii_case("summary") {
        return None;
    }
    let after = *bytes.get(8)?;
    if !matches!(after, b'>' | b' ' | b'\t') {
        return None;
    }
    let close_gt = find_tag_end(trimmed)?;
    Some(close_gt + 1)
}

fn find_summary_close_tag(s: &str) -> Option<(usize, usize)> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i + 9 < bytes.len() {
        if bytes[i] == b'<'
            && bytes[i + 1] == b'/'
            && s.get(i + 2..i + 9)
                .is_some_and(|t| t.eq_ignore_ascii_case("summary"))
        {
            let mut j = i + 9;
            while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'>') {
                return Some((i, j + 1));
            }
        }
        i += 1;
    }
    None
}

/// Scans `line` for nested `<details...>` / `</details>` tags starting at `depth`.
/// Returns `Some((prefix_before_final_close, suffix_after_final_close, remaining_depth))`.
fn scan_details_line_depth(line: &str, mut depth: usize) -> Option<(&str, &str, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let sub = &line[i..];
            if sub.len() >= 10
                && bytes[i + 1] == b'/'
                && sub
                    .get(2..9)
                    .is_some_and(|t| t.eq_ignore_ascii_case("details"))
            {
                let mut j = i + 9;
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'>') {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some((&line[..i], &line[j + 1..], 0));
                    }
                    i = j + 1;
                    continue;
                }
            }
            if let Some((_, tag_end)) = parse_details_open_tag(sub) {
                depth += 1;
                i += tag_end;
                continue;
            }
        }
        i += 1;
    }
    Some((line, "", depth))
}

fn find_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 1usize;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn has_open_attribute(attrs: &str) -> bool {
    let bytes = attrs.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len()
            && !matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'=' | b'/' | b'>')
        {
            i += 1;
        }
        if i == name_start {
            // Skip stray delimiters (`/`, `=`, `>`) so every loop iteration strictly advances `i`.
            i += 1;
            continue;
        }
        let name = &attrs[name_start..i];
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        let mut val: Option<&str> = None;
        if bytes.get(i) == Some(&b'=') {
            i += 1;
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
                i += 1;
            }
            if let Some(&q @ (b'"' | b'\'')) = bytes.get(i) {
                i += 1;
                let vs = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                val = Some(&attrs[vs..i]);
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                let vs = i;
                while i < bytes.len() && !matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
                    i += 1;
                }
                val = Some(&attrs[vs..i]);
            }
        }
        if name.eq_ignore_ascii_case("open") {
            return match val {
                None => true,
                Some(v) => !v.eq_ignore_ascii_case("false"),
            };
        }
    }
    false
}

fn parse_dangerous_block_tag_name(trimmed: &str) -> Option<(String, bool)> {
    let bytes = trimmed.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'<' || !bytes[1].is_ascii_alphabetic() {
        return None;
    }
    let mut i = 1usize;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
        i += 1;
    }
    let after = *bytes.get(i)?;
    if !matches!(after, b' ' | b'\t' | b'/' | b'>') {
        return None;
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "returns owned lowercase tag name for closing tag search"
    )]
    let name = trimmed[1..i].to_ascii_lowercase();
    if !(is_dangerous_paired_tag(&name) || is_dangerous_void_tag(&name)) {
        return None;
    }
    let self_closing = find_tag_end(trimmed)
        .is_some_and(|gt| gt > 1 && trimmed.as_bytes()[gt - 1] == b'/');
    Some((name, self_closing))
}

fn contains_close_tag_ci(line: &str, needle_lower: &str) -> bool {
    let hay = line.as_bytes();
    let ndl = needle_lower.as_bytes();
    if ndl.is_empty() || hay.len() < ndl.len() {
        return false;
    }
    for start in 0..=hay.len() - ndl.len() {
        if hay[start..start + ndl.len()].eq_ignore_ascii_case(ndl)
            && line[start + ndl.len()..].trim_start().starts_with('>')
        {
            return true;
        }
    }
    false
}
