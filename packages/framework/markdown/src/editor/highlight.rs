//! Single-pass O(N) inline Markdown syntax highlighter producing canonical [`TextInputSpans`]
//! for live rich-span highlighting inside [`super::MarkdownInput`].

use nativeview_abi::hash::HashMap;
use nativeview_text_input::{TextInputSpan, TextInputSpans};
use nativeview_ui::Theme;

#[inline]
fn is_mention_boundary(prev: u8) -> bool {
    !(prev.is_ascii_alphanumeric() || matches!(prev, b'_' | b'.' | b'-'))
}

#[inline]
fn is_mention_body(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')
}

/// Checks whether `line` opens or closes a Markdown code fence (```` ``` ```` or `~~~` with up to
/// 3 leading spaces), returning `(fence_byte, fence_len, rest_after_fence)`.
pub(crate) fn parse_fence_line(line: &str) -> Option<(u8, usize, &str)> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && i < 3 && bytes[i] == b' ' {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let ch = bytes[i];
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let start = i;
    while i < bytes.len() && bytes[i] == ch {
        i += 1;
    }
    let len = i - start;
    if len < 3 {
        return None;
    }
    let rest = &line[i..];
    // Backtick info strings cannot contain backticks per CommonMark.
    if ch == b'`' && rest.as_bytes().contains(&b'`') {
        return None;
    }
    Some((ch, len, rest))
}

/// Lazily built O(N) index of backtick runs on a single inline slice: maps each backtick run
/// start byte to the next run on the same line with the exact same backtick count (`usize::MAX`
/// when unclosed), guaranteeing O(1) lookup per opening backtick run even on adversarial inputs.
struct BacktickIndex {
    /// Sorted `(start_byte, run_len, next_matching_start_or_max)` entries.
    runs: Vec<(usize, usize, usize)>,
    cursor: usize,
}

impl BacktickIndex {
    fn build(bytes: &[u8], from: usize) -> Self {
        let len = bytes.len();
        let mut runs: Vec<(usize, usize, usize)> = Vec::new();
        let mut j = from;
        while j < len {
            if bytes[j] == b'`' {
                let start = j;
                while j < len && bytes[j] == b'`' {
                    j += 1;
                }
                runs.push((start, j - start, usize::MAX));
            } else {
                j += 1;
            }
        }
        let mut next_by_len: HashMap<usize, usize> = HashMap::default();
        for idx in (0..runs.len()).rev() {
            let (start, ticks, _) = runs[idx];
            if let Some(&next_pos) = next_by_len.get(&ticks) {
                runs[idx].2 = next_pos;
            }
            next_by_len.insert(ticks, start);
        }
        Self { runs, cursor: 0 }
    }

    #[inline]
    fn closing_for(&mut self, open_pos: usize) -> Option<usize> {
        while self.cursor < self.runs.len() && self.runs[self.cursor].0 < open_pos {
            self.cursor += 1;
        }
        if self.cursor < self.runs.len() && self.runs[self.cursor].0 == open_pos {
            let next = self.runs[self.cursor].2;
            (next != usize::MAX).then_some(next)
        } else {
            None
        }
    }
}

/// Scans a single inline slice (starting at byte offset `base` in the full document) and appends
/// strictly non-overlapping spans for inline code, bold, strikethrough, italic, links/images, and
/// `@mentions`. Guaranteed O(N) even on pathological unclosed delimiters.
fn highlight_inline(slice: &str, base: usize, theme: &Theme, out: &mut TextInputSpans) {
    let bytes = slice.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut backticks: Option<BacktickIndex> = None;
    let mut no_double_star = false;
    let mut no_double_tilde = false;
    let mut no_single_star = false;

    while i < len {
        let b = bytes[i];

        // 1. Inline code span: `...` or ``...``
        if b == b'`' {
            let mut ticks = 1usize;
            while i + ticks < len && bytes[i + ticks] == b'`' {
                ticks += 1;
            }
            let bt = backticks.get_or_insert_with(|| BacktickIndex::build(bytes, i));
            if let Some(close) = bt.closing_for(i) {
                let end = close + ticks;
                out.push(
                    TextInputSpan::new((base + i) as u32, (base + end) as u32)
                        .with_color(theme.syntax.string)
                        .with_background(theme.surface.subtle)
                        .monospace(),
                );
                i = end;
                continue;
            }
            i += ticks;
            continue;
        }

        // 2. Bold: `**...**`
        if b == b'*' && i + 1 < len && bytes[i + 1] == b'*' {
            if !no_double_star && i + 2 < len && !bytes[i + 2].is_ascii_whitespace() {
                if let Some(close) = find_double_delim(bytes, i + 2, b'*') {
                    let end = close + 2;
                    out.push(
                        TextInputSpan::new((base + i) as u32, (base + end) as u32)
                            .with_color(theme.text.primary)
                            .with_font_weight(700),
                    );
                    i = end;
                    continue;
                }
                no_double_star = true;
            }
            i += 2;
            continue;
        }

        // 3. Strikethrough: `~~...~~`
        if b == b'~' && i + 1 < len && bytes[i + 1] == b'~' {
            if !no_double_tilde && i + 2 < len && !bytes[i + 2].is_ascii_whitespace() {
                if let Some(close) = find_double_delim(bytes, i + 2, b'~') {
                    let end = close + 2;
                    out.push(
                        TextInputSpan::new((base + i) as u32, (base + end) as u32)
                            .with_color(theme.text.tertiary)
                            .strikethrough(),
                    );
                    i = end;
                    continue;
                }
                no_double_tilde = true;
            }
            i += 2;
            continue;
        }

        // 4. Italic: `*...*` (single `*`, non-whitespace opening)
        if b == b'*' && i + 1 < len && !bytes[i + 1].is_ascii_whitespace() {
            if !no_single_star {
                if let Some(close) = find_single_star(bytes, i + 1) {
                    let end = close + 1;
                    out.push(
                        TextInputSpan::new((base + i) as u32, (base + end) as u32)
                            .with_color(theme.text.secondary)
                            .italic(),
                    );
                    i = end;
                    continue;
                }
                no_single_star = true;
            }
            i += 1;
            continue;
        }

        // 5. Link `[label](url)` or Image `![alt](url)`
        if b == b'[' || (b == b'!' && i + 1 < len && bytes[i + 1] == b'[') {
            let open_bracket = if b == b'!' { i + 1 } else { i };
            if let Some((close_bracket, close_paren)) = find_inline_link(bytes, open_bracket) {
                let label_end = close_bracket + 1;
                let url_start = label_end;
                let url_end = close_paren + 1;
                out.push(
                    TextInputSpan::new((base + i) as u32, (base + label_end) as u32)
                        .with_color(theme.text.link)
                        .underline(),
                );
                out.push(
                    TextInputSpan::new((base + url_start) as u32, (base + url_end) as u32)
                        .with_color(theme.text.tertiary)
                        .monospace(),
                );
                i = url_end;
                continue;
            }
            i += 1;
            continue;
        }

        // 6. `@mention`
        if b == b'@'
            && (i == 0 || is_mention_boundary(bytes[i - 1]))
            && i + 1 < len
            && (bytes[i + 1].is_ascii_alphanumeric() || bytes[i + 1] == b'_')
        {
            let mut end = i + 2;
            while end < len && is_mention_body(bytes[end]) {
                end += 1;
            }
            while end > i + 1 && matches!(bytes[end - 1], b'.' | b'-') {
                end -= 1;
            }
            if end > i + 1 {
                out.push(
                    TextInputSpan::new((base + i) as u32, (base + end) as u32)
                        .with_color(theme.status.accent.text)
                        .with_background(theme.status.accent.subtle)
                        .with_font_weight(600),
                );
                i = end;
                continue;
            }
        }

        let ch_len = slice[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }
}

fn find_double_delim(bytes: &[u8], start: usize, delim: u8) -> Option<usize> {
    let len = bytes.len();
    if start >= len || bytes[start].is_ascii_whitespace() {
        return None;
    }
    let mut j = start;
    while j + 1 < len {
        if bytes[j] == delim
            && bytes[j + 1] == delim
            && j > start
            && !bytes[j - 1].is_ascii_whitespace()
        {
            return Some(j);
        }
        j += 1;
    }
    None
}

fn find_single_star(bytes: &[u8], start: usize) -> Option<usize> {
    let len = bytes.len();
    let mut j = start;
    while j < len {
        if bytes[j] == b'*' {
            let prev_is_star = j > 0 && bytes[j - 1] == b'*';
            let next_is_star = j + 1 < len && bytes[j + 1] == b'*';
            if !prev_is_star && !next_is_star && j > start && !bytes[j - 1].is_ascii_whitespace() {
                return Some(j);
            }
        }
        j += 1;
    }
    None
}

fn find_inline_link(bytes: &[u8], open_bracket: usize) -> Option<(usize, usize)> {
    let len = bytes.len();
    let mut j = open_bracket + 1;
    let mut close_bracket = None;
    while j < len {
        match bytes[j] {
            b']' => {
                close_bracket = Some(j);
                break;
            }
            b'[' => return None,
            _ => j += 1,
        }
    }
    let cb = close_bracket?;
    if cb + 1 >= len || bytes[cb + 1] != b'(' {
        return None;
    }
    let mut k = cb + 2;
    while k < len {
        if bytes[k] == b')' && k > cb + 2 {
            return Some((cb, k));
        }
        if bytes[k] == b'(' {
            return None;
        }
        k += 1;
    }
    None
}

/// Computes canonical, strictly non-overlapping [`TextInputSpans`] for Markdown source `text`
/// using semantic color tokens from `theme`.
///
/// Covers ATX headings (`# `..`###### `), fenced code blocks (```` ``` ```` / `~~~`), inline
/// `` `code` ``, `**bold**`, `*italic*`, `~~strike~~`, `[link](url)` / `![alt](url)`, `@mentions`,
/// `> blockquotes`, and bullet / ordered / task list markers (`- `, `1. `, `- [x] `).
pub fn highlight_markdown_spans(text: &str, theme: &Theme) -> TextInputSpans {
    let mut out = TextInputSpans::new();
    if text.is_empty() {
        return out;
    }

    let mut active_fence: Option<(u8, usize)> = None;
    let mut offset = 0usize;

    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let line_start = offset;
        let line_len = line.len();

        if let Some((fence_ch, fence_len)) = active_fence {
            if let Some((ch, len, rest)) = parse_fence_line(line)
                && ch == fence_ch
                && len >= fence_len
                && rest.trim().is_empty()
            {
                active_fence = None;
                if line_len > 0 {
                    out.push(
                        TextInputSpan::new(line_start as u32, (line_start + line_len) as u32)
                            .with_color(theme.syntax.keyword)
                            .with_background(theme.surface.subtle)
                            .with_font_weight(600)
                            .monospace(),
                    );
                }
            } else if line_len > 0 {
                out.push(
                    TextInputSpan::new(line_start as u32, (line_start + line_len) as u32)
                        .with_color(theme.syntax.plain)
                        .with_background(theme.surface.sunken)
                        .monospace(),
                );
            }
        } else if let Some((ch, len, _rest)) = parse_fence_line(line) {
            active_fence = Some((ch, len));
            out.push(
                TextInputSpan::new(line_start as u32, (line_start + line_len) as u32)
                    .with_color(theme.syntax.keyword)
                    .with_background(theme.surface.subtle)
                    .with_font_weight(600)
                    .monospace(),
            );
        } else if line_len > 0 {
            highlight_block_and_inline_line(line, line_start, theme, &mut out);
        }

        offset += raw_line.len() + 1; // +1 for `\n`
    }

    out
}

fn highlight_block_and_inline_line(
    line: &str,
    line_start: usize,
    theme: &Theme,
    out: &mut TextInputSpans,
) {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut indent = 0usize;
    while indent < len && indent < 3 && bytes[indent] == b' ' {
        indent += 1;
    }

    // 1. ATX heading: `# `..`###### `
    if indent < len && bytes[indent] == b'#' {
        let mut hashes = indent;
        while hashes < len && hashes - indent < 6 && bytes[hashes] == b'#' {
            hashes += 1;
        }
        if hashes < len && bytes[hashes] == b' ' {
            out.push(
                TextInputSpan::new((line_start + indent) as u32, (line_start + hashes) as u32)
                    .with_color(theme.text.tertiary)
                    .with_font_weight(700),
            );
            let title_start = hashes + 1;
            if title_start < len {
                out.push(
                    TextInputSpan::new(
                        (line_start + title_start) as u32,
                        (line_start + len) as u32,
                    )
                    .with_color(theme.status.accent.text)
                    .with_font_weight(700),
                );
            }
            return;
        }
    }

    // 2. Blockquote: `> ` (supports nested `>> `)
    if indent < len && bytes[indent] == b'>' {
        let mut q = indent;
        while q < len && (bytes[q] == b'>' || bytes[q] == b' ') {
            if bytes[q] == b'>' {
                q += 1;
                if q < len && bytes[q] == b' ' {
                    q += 1;
                }
            } else {
                break;
            }
        }
        let marker_end = line[..q].trim_end().len();
        if marker_end > indent {
            out.push(
                TextInputSpan::new(
                    (line_start + indent) as u32,
                    (line_start + marker_end) as u32,
                )
                .with_color(theme.status.accent.solid)
                .with_font_weight(700),
            );
        }
        if q < len {
            highlight_inline(&line[q..], line_start + q, theme, out);
        }
        return;
    }

    // 3. Unordered / task list marker: `- `, `* `, `+ `, `- [ ] `, `- [x] `
    if indent + 1 < len && matches!(bytes[indent], b'-' | b'*' | b'+') && bytes[indent + 1] == b' '
    {
        out.push(
            TextInputSpan::new(
                (line_start + indent) as u32,
                (line_start + indent + 1) as u32,
            )
            .with_color(theme.status.accent.text)
            .with_font_weight(700),
        );
        let mut body_start = indent + 2;
        if body_start + 3 <= len
            && bytes[body_start] == b'['
            && matches!(bytes[body_start + 1], b' ' | b'x' | b'X')
            && bytes[body_start + 2] == b']'
            && (body_start + 3 == len || bytes[body_start + 3] == b' ')
        {
            let checked = bytes[body_start + 1] != b' ';
            let box_end = body_start + 3;
            let color = if checked {
                theme.status.success.text
            } else {
                theme.text.tertiary
            };
            out.push(
                TextInputSpan::new(
                    (line_start + body_start) as u32,
                    (line_start + box_end) as u32,
                )
                .with_color(color)
                .with_font_weight(700)
                .monospace(),
            );
            body_start = (box_end + 1).min(len);
        }
        if body_start < len {
            highlight_inline(&line[body_start..], line_start + body_start, theme, out);
        }
        return;
    }

    // 4. Ordered list marker: `1. ` / `12) `
    if indent < len && bytes[indent].is_ascii_digit() {
        let mut d = indent;
        while d < len && d - indent < 9 && bytes[d].is_ascii_digit() {
            d += 1;
        }
        if d + 1 < len && matches!(bytes[d], b'.' | b')') && bytes[d + 1] == b' ' {
            let marker_end = d + 1;
            out.push(
                TextInputSpan::new(
                    (line_start + indent) as u32,
                    (line_start + marker_end) as u32,
                )
                .with_color(theme.status.accent.text)
                .with_font_weight(700),
            );
            let body_start = d + 2;
            if body_start < len {
                highlight_inline(&line[body_start..], line_start + body_start, theme, out);
            }
            return;
        }
    }

    highlight_inline(line, line_start, theme, out);
}
