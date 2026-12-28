//! Block-level syntax helpers (indentation, code fences, headings, tables, lists, plain-text).

use std::borrow::Cow;

use crate::ast::MdxTableAlign;
use crate::inline::{ScanLimits, parse_code_span_with_limits, parse_inline_math_with_limits};

pub(crate) struct ParsedCodeMeta {
    pub lang: Option<String>,
    pub title: Option<String>,
    pub highlight_lines: Vec<usize>,
    pub show_line_numbers: bool,
    pub live: bool,
}

pub(crate) struct ListMarker<'a> {
    pub indent: usize,
    pub content_indent: usize,
    pub ordered: bool,
    pub delimiter: u8,
    pub number: Option<usize>,
    pub checked: Option<bool>,
    pub rest: Cow<'a, str>,
    pub can_interrupt_paragraph: bool,
}

/// Count leading indentation columns (space = +1, tab = advance to next multiple of 4).
pub(crate) fn leading_indent_cols(line: &str) -> usize {
    let mut cols = 0usize;
    for b in line.bytes() {
        match b {
            b' ' => cols += 1,
            b'\t' => cols += 4 - (cols % 4),
            _ => break,
        }
    }
    cols
}

/// Strip up to `target_cols` leading indentation columns, expanding a partially consumed tab into
/// spaces per CommonMark §2.2. Returns `Cow::Borrowed` in the common space-only case.
pub(crate) fn strip_indent_cols<'a>(line: &'a str, target_cols: usize) -> Cow<'a, str> {
    if target_cols == 0 {
        return Cow::Borrowed(line);
    }
    let bytes = line.as_bytes();
    let mut cols = 0usize;
    let mut idx = 0usize;
    while idx < bytes.len() && cols < target_cols {
        match bytes[idx] {
            b' ' => {
                cols += 1;
                idx += 1;
            }
            b'\t' => {
                let advance = 4 - (cols % 4);
                if cols + advance > target_cols {
                    let rem_spaces = (cols + advance) - target_cols;
                    let mut owned = String::with_capacity(rem_spaces + (line.len() - idx - 1));
                    for _ in 0..rem_spaces {
                        owned.push(' ');
                    }
                    owned.push_str(&line[idx + 1..]);
                    return Cow::Owned(owned);
                }
                cols += advance;
                idx += 1;
            }
            _ => break,
        }
    }
    Cow::Borrowed(&line[idx..])
}

/// Strip common leading indentation columns shared across all non-blank lines (preserving
/// intentional deeper relative indents inside MDX components and `:::` directive bodies).
pub(crate) fn dedent_common_indent<'a>(lines: &[&'a str]) -> Vec<Cow<'a, str>> {
    let min_indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| leading_indent_cols(l))
        .min()
        .unwrap_or(0);
    if min_indent == 0 {
        return lines.iter().map(|&l| Cow::Borrowed(l)).collect();
    }
    lines
        .iter()
        .map(|&l| {
            if l.trim().is_empty() {
                Cow::Borrowed("")
            } else {
                strip_indent_cols(l, min_indent)
            }
        })
        .collect()
}

/// Strip a single CommonMark blockquote marker (`0..=3` leading cols, `>`, optional 1 space or
/// tab column) from `line`.
pub(crate) fn strip_blockquote_prefix<'a>(line: &'a str) -> Option<Cow<'a, str>> {
    let bytes = line.as_bytes();
    let mut cols = 0usize;
    let mut idx = 0usize;
    while idx < bytes.len() {
        match bytes[idx] {
            b' ' => {
                cols += 1;
                idx += 1;
            }
            b'\t' => {
                cols += 4 - (cols % 4);
                idx += 1;
            }
            _ => break,
        }
    }
    if cols >= 4 || bytes.get(idx) != Some(&b'>') {
        return None;
    }
    idx += 1;
    cols += 1; // '>' occupies 1 column
    match bytes.get(idx) {
        Some(b' ') => Some(Cow::Borrowed(&line[idx + 1..])),
        Some(b'\t') => {
            // CommonMark §2.2: tab after `>` expands to next 4-col tab stop, and 1 space is consumed.
            let tab_width = 4 - (cols % 4);
            let rem_spaces = tab_width.saturating_sub(1);
            if rem_spaces == 0 {
                Some(Cow::Borrowed(&line[idx + 1..]))
            } else {
                let mut owned = String::with_capacity(rem_spaces + (line.len() - idx - 1));
                for _ in 0..rem_spaces {
                    owned.push(' ');
                }
                owned.push_str(&line[idx + 1..]);
                Some(Cow::Owned(owned))
            }
        }
        _ => Some(Cow::Borrowed(&line[idx..])),
    }
}

/// Parse a CommonMark §4.5 fenced code opener (`0..=3` leading cols).
/// Returns `(indent_cols, fence_byte, fence_len, info_str)`.
pub(crate) fn parse_code_fence_open(line: &str) -> Option<(usize, u8, usize, &str)> {
    let indent = leading_indent_cols(line);
    if indent >= 4 {
        return None;
    }
    let trimmed = line.trim_start_matches([' ', '\t']);
    let first = *trimmed.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == first).count();
    if count < 3 {
        return None;
    }
    let info = &trimmed[count..];
    if first == b'`' && info.contains('`') {
        return None;
    }
    Some((indent, first, count, info))
}

pub(crate) fn parse_code_meta(info: &str) -> ParsedCodeMeta {
    let mut meta = ParsedCodeMeta {
        lang: None,
        title: None,
        highlight_lines: Vec::new(),
        show_line_numbers: false,
        live: false,
    };
    let tokens = tokenize_meta(info.trim());
    for (idx, tok) in tokens.iter().enumerate() {
        if let Some((k, v)) = tok.split_once('=') {
            let val = strip_quotes(v);
            match k.trim() {
                "title" | "filename" => meta.title = Some(val),
                "highlight" | "hl" => meta.highlight_lines = parse_line_ranges(&val),
                _ => {}
            }
        } else if tok.starts_with('{') && tok.ends_with('}') && tok.len() >= 2 {
            let ranges = parse_line_ranges(&tok[1..tok.len() - 1]);
            if !ranges.is_empty() {
                meta.highlight_lines = ranges;
            }
        } else {
            match tok.as_str() {
                "showLineNumbers" | "lineNumbers" | "linenos" => meta.show_line_numbers = true,
                "live" => meta.live = true,
                other if idx == 0 => meta.lang = Some(super::fence::normalize_fence_lang(other).to_string()),
                _ => {}
            }
        }
    }
    meta
}

pub(crate) fn tokenize_meta(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quote: Option<char> = None;
    for ch in input.chars() {
        if let Some(q) = in_quote {
            cur.push(ch);
            if ch == q {
                in_quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            in_quote = Some(ch);
            cur.push(ch);
        } else if ch.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub(crate) fn strip_quotes(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn parse_line_ranges(spec: &str) -> Vec<usize> {
    let mut lines = Vec::new();
    for part in spec.split(',') {
        let p = part.trim();
        if let Some((a, b)) = p.split_once('-') {
            if let (Ok(start), Ok(end)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
                let lo = start.min(end).max(1);
                let hi = start.max(end).min(lo.saturating_add(10_000));
                for n in lo..=hi {
                    if !lines.contains(&n) {
                        lines.push(n);
                    }
                }
            }
        } else if let Ok(n) = p.parse::<usize>()
            && n >= 1
            && !lines.contains(&n)
        {
            lines.push(n);
        }
    }
    lines.sort_unstable();
    lines
}

/// Parse an ATX heading (`#`..`######`) with CommonMark's `0..=3` leading indentation rule.
pub(crate) fn parse_atx_heading(line: &str) -> Option<(u8, &str)> {
    if leading_indent_cols(line) >= 4 {
        return None;
    }
    let trimmed = line.trim_start_matches([' ', '\t']);
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &trimmed[hashes..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    let mut text = rest.trim();
    let stripped = text.trim_end_matches('#');
    if stripped.len() < text.len() && (stripped.is_empty() || stripped.ends_with([' ', '\t'])) {
        text = stripped.trim();
    }
    Some((hashes as u8, text))
}

/// Parse a CommonMark §4.3 setext heading underline (`===` -> H1, `---` -> H2).
pub(crate) fn parse_setext_underline(line: &str) -> Option<u8> {
    if leading_indent_cols(line) >= 4 {
        return None;
    }
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let first = trimmed.as_bytes()[0];
    if first == b'=' && trimmed.bytes().all(|b| b == b'=') {
        Some(1)
    } else if first == b'-' && trimmed.bytes().all(|b| b == b'-') {
        Some(2)
    } else {
        None
    }
}

/// Check if `line` is a CommonMark thematic break (`---`, `***`, `___`) with `0..=3` leading cols.
pub(crate) fn is_thematic_break(line: &str) -> bool {
    if leading_indent_cols(line) >= 4 {
        return false;
    }
    let trimmed = line.trim();
    let mut marker: Option<u8> = None;
    let mut count = 0usize;
    for b in trimmed.bytes() {
        if b == b' ' || b == b'\t' {
            continue;
        }
        if matches!(b, b'-' | b'*' | b'_') {
            match marker {
                None => {
                    marker = Some(b);
                    count = 1;
                }
                Some(m) if m == b => count += 1,
                _ => return false,
            }
        } else {
            return false;
        }
    }
    count >= 3
}

pub(crate) fn looks_like_table_row(line: &str) -> bool {
    leading_indent_cols(line) < 4 && line.contains('|')
}

/// Verify that `(header_line, sep_line)` form a valid GFM §4.10 pipe table header and delimiter
/// row (matching column counts).
pub(crate) fn is_table_header_and_sep(
    header_line: &str,
    sep_line: &str,
) -> Option<Vec<MdxTableAlign>> {
    if !looks_like_table_row(header_line) {
        return None;
    }
    let alignments = parse_table_separator(sep_line)?;
    let header_cells = split_table_cells(header_line);
    if header_cells.len() == alignments.len() {
        Some(alignments)
    } else {
        None
    }
}

pub(crate) fn parse_table_separator(line: &str) -> Option<Vec<MdxTableAlign>> {
    if leading_indent_cols(line) >= 4 {
        return None;
    }
    let trimmed = line.trim();
    if !trimmed.contains('|') || !trimmed.contains('-') {
        return None;
    }
    let cells = split_table_cells(trimmed);
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in cells {
        let c = cell.trim();
        if c.is_empty() {
            return None;
        }
        let left = c.starts_with(':');
        let right = c.ends_with(':');
        let mid = c.strip_prefix(':').unwrap_or(c);
        let mid = mid.strip_suffix(':').unwrap_or(mid);
        if mid.is_empty() || !mid.bytes().all(|b| b == b'-') {
            return None;
        }
        aligns.push(match (left, right) {
            (true, true) => MdxTableAlign::Center,
            (true, false) => MdxTableAlign::Left,
            (false, true) => MdxTableAlign::Right,
            (false, false) => MdxTableAlign::Unset,
        });
    }
    Some(aligns)
}

/// Split a GFM §4.10 pipe table row into raw cells, preserving pipes inside single- or
/// multi-backtick code spans and decoding `\|` escapes (while respecting `\\|` backslash escapes).
pub(crate) fn split_table_cells(line: &str) -> Vec<String> {
    let mut s = line.trim();
    if let Some(stripped) = s.strip_prefix('|') {
        s = stripped;
    }
    if let Some(stripped) = s.strip_suffix('|')
        && count_trailing_backslashes(stripped).is_multiple_of(2)
    {
        s = stripped;
    }

    let bytes = s.as_bytes();
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut limits = ScanLimits::default();
    let mut i = 0usize;

    while i < bytes.len() {
        // Handle backslashes before `|` or `` ` ``:
        // - `\|` -> literal `|`; `\\|` -> literal `\\` + cell split
        // - `\`` -> keep `\` + `` ` `` verbatim so `parse_code_span` is not invoked on escaped backticks
        if bytes[i] == b'\\' {
            let bs_run = bytes[i..].iter().take_while(|&&b| b == b'\\').count();
            if bs_run % 2 == 1 {
                if bytes.get(i + bs_run) == Some(&b'|') {
                    for _ in 0..bs_run - 1 {
                        cur.push('\\');
                    }
                    cur.push('|');
                    i += bs_run + 1;
                    continue;
                }
                if matches!(bytes.get(i + bs_run), Some(&b'`' | &b'$')) {
                    cur.push_str(&s[i..i + bs_run + 1]);
                    i += bs_run + 1;
                    continue;
                }
            }
            cur.push_str(&s[i..i + bs_run]);
            i += bs_run;
            continue;
        }

        // Preserve any valid balanced code span (`...`, ``...``, ...) without splitting on `|`.
        if bytes[i] == b'`' {
            if let Some((_, span)) = parse_code_span_with_limits(&s[i..], &mut limits) {
                // Per GFM §4.10, `\|` inside a code span still unescapes to `|` within table cells.
                append_unescaped_table_pipes(&s[i..i + span], &mut cur);
                i += span;
            } else {
                let ticks = bytes[i..].iter().take_while(|&&b| b == b'`').count();
                cur.push_str(&s[i..i + ticks]);
                i += ticks;
            }
            continue;
        }

        // Preserve pipes inside valid inline LaTeX math spans (e.g. `$|x|$` or `$\|v\|$`).
        if bytes[i] == b'$' {
            if let Some((_, span)) = parse_inline_math_with_limits(&s[i..], &mut limits) {
                cur.push_str(&s[i..i + span]);
                i += span;
            } else {
                let dollars = bytes[i..].iter().take_while(|&&b| b == b'$').count();
                cur.push_str(&s[i..i + dollars]);
                i += dollars;
            }
            continue;
        }

        if bytes[i] == b'|' {
            cells.push(std::mem::take(&mut cur));
            i += 1;
            continue;
        }

        let Some(ch) = s[i..].chars().next() else {
            break;
        };
        cur.push(ch);
        i += ch.len_utf8();
    }
    cells.push(cur);
    cells
}

fn count_trailing_backslashes(s: &str) -> usize {
    s.bytes().rev().take_while(|&b| b == b'\\').count()
}

fn append_unescaped_table_pipes(segment: &str, out: &mut String) {
    let bytes = segment.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'|') {
            out.push('|');
            i += 2;
        } else {
            let Some(ch) = segment[i..].chars().next() else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
        }
    }
}

/// Parse a CommonMark §5.2 unordered or ordered list marker (0..=3 leading cols) plus optional
/// GFM task-list checkbox (`[ ]`, `[x]`, `[X]`).
pub(crate) fn parse_list_marker(line: &str) -> Option<ListMarker<'_>> {
    let indent = leading_indent_cols(line);
    if indent >= 4 {
        return None;
    }
    let leading_bytes = line
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    let after = &line[leading_bytes..];
    let bytes = after.as_bytes();
    if bytes.is_empty() {
        return None;
    }

    let (ordered, delimiter, number, marker_width) = if matches!(bytes[0], b'-' | b'*' | b'+') {
        if bytes.len() > 1 && !matches!(bytes[1], b' ' | b'\t') {
            return None;
        }
        (false, bytes[0], None, 1usize)
    } else {
        let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        if !(1..=9).contains(&digits) || bytes.len() <= digits {
            return None;
        }
        let delim = bytes[digits];
        if !matches!(delim, b'.' | b')') {
            return None;
        }
        if bytes.len() > digits + 1 && !matches!(bytes[digits + 1], b' ' | b'\t') {
            return None;
        }
        let num = after[..digits].parse::<usize>().ok()?;
        (true, delim, Some(num), digits + 1)
    };

    let after_marker = &after[marker_width..];
    let (content_indent, rest_cow) = if after_marker.trim().is_empty() {
        (indent + marker_width + 1, Cow::Borrowed(""))
    } else {
        // Compute column width of whitespace immediately following the marker.
        let mut ws_cols = 0usize;
        let mut ws_bytes = 0usize;
        let base_col = indent + marker_width;
        for b in after_marker.bytes() {
            match b {
                b' ' => {
                    ws_cols += 1;
                    ws_bytes += 1;
                }
                b'\t' => {
                    ws_cols += 4 - ((base_col + ws_cols) % 4);
                    ws_bytes += 1;
                }
                _ => break,
            }
        }
        if ws_cols >= 5 {
            // CommonMark §2.2 / §5.2: >= 5 cols after marker starts an indented code block inside
            // the item; consume exactly 1 column (expanding a leading tab if needed).
            let stripped = strip_after_marker_one_col(after_marker, base_col);
            (indent + marker_width + 1, stripped)
        } else {
            (
                indent + marker_width + ws_cols.max(1),
                Cow::Borrowed(&after_marker[ws_bytes..]),
            )
        }
    };

    // Optional GFM task list marker (`[ ]`, `[x]`, `[X]` followed by whitespace or EOL).
    let (checked, rest) = match rest_cow {
        Cow::Borrowed(s) => {
            let (chk, rem) = parse_task_checkbox(s);
            (chk, Cow::Borrowed(rem))
        }
        Cow::Owned(owned) => {
            let (chk, rem_len) = {
                let (chk, rem) = parse_task_checkbox(&owned);
                (chk, owned.len() - rem.len())
            };
            if rem_len == 0 {
                (chk, Cow::Owned(owned))
            } else {
                (chk, Cow::Owned(owned[rem_len..].to_string()))
            }
        }
    };

    let is_empty_item = rest.trim().is_empty() && checked.is_none();
    let can_interrupt_paragraph = !is_empty_item && (!ordered || number == Some(1));

    Some(ListMarker {
        indent,
        content_indent,
        ordered,
        delimiter,
        number,
        checked,
        rest,
        can_interrupt_paragraph,
    })
}

fn strip_after_marker_one_col<'a>(after_marker: &'a str, base_col: usize) -> Cow<'a, str> {
    match after_marker.as_bytes().first() {
        Some(b' ') => Cow::Borrowed(&after_marker[1..]),
        Some(b'\t') => {
            let tab_w = 4 - (base_col % 4);
            let rem_spaces = tab_w.saturating_sub(1);
            if rem_spaces == 0 {
                Cow::Borrowed(&after_marker[1..])
            } else {
                let mut out = String::with_capacity(rem_spaces + after_marker.len() - 1);
                for _ in 0..rem_spaces {
                    out.push(' ');
                }
                out.push_str(&after_marker[1..]);
                Cow::Owned(out)
            }
        }
        _ => Cow::Borrowed(after_marker),
    }
}

fn parse_task_checkbox(rest: &str) -> (Option<bool>, &str) {
    let bytes = rest.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'[' && bytes[2] == b']' {
        let state = match bytes[1] {
            b' ' => Some(false),
            b'x' | b'X' => Some(true),
            _ => None,
        };
        if let Some(checked) = state {
            if bytes.len() == 3 {
                return (Some(checked), "");
            }
            if matches!(bytes[3], b' ' | b'\t') {
                return (Some(checked), &rest[4..]);
            }
        }
    }
    (None, rest)
}
