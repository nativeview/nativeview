//! Pure-Rust CommonMark + GFM + `{frontmatter.*}` inline parser.

mod entities;
pub(crate) mod links;
mod math;

use crate::ast::{Frontmatter, Inline, SourcePos};
use crate::tag::parse_inline_component;

pub(crate) use self::entities::{normalize_link_label, unescape_and_decode};
use self::entities::decode_html_entity;
pub use self::links::is_safe_url;
pub(crate) use self::links::{LinkDef, LinkDefMap, parse_link_title};
use self::links::{
    parse_angle_autolink, parse_bare_email_autolink, parse_bare_url_autolink, parse_link_or_image,
};
pub(crate) use self::math::{parse_inline_math, parse_inline_math_with_limits};

const MAX_INLINE_DEPTH: usize = 32;

/// Per-call linear-time EOF failure watermarks preventing `O(N^2)` backtracking on unclosed
/// delimiters, brackets, parens, braces, angle brackets, and backtick runs.
#[derive(Default)]
pub(crate) struct ScanLimits {
    pub no_close_bracket: bool,
    pub no_close_paren: bool,
    pub no_close_brace: bool,
    pub no_close_angle: bool,
    pub no_close_dollar: bool,
    pub no_close_double_dollar: bool,
    failed_delim_mask: u16,
    failed_backtick_mask: u64,
}

impl ScanLimits {
    fn delim_bit(byte: u8, dlen: usize) -> Option<u16> {
        let idx = match (byte, dlen) {
            (b'*', 1) => 0,
            (b'*', 2) => 1,
            (b'*', 3) => 2,
            (b'_', 1) => 3,
            (b'_', 2) => 4,
            (b'_', 3) => 5,
            (b'~', 1) => 6,
            (b'~', 2) => 7,
            _ => return None,
        };
        Some(1u16 << idx)
    }

    fn is_delim_failed(&self, byte: u8, dlen: usize) -> bool {
        Self::delim_bit(byte, dlen).is_some_and(|bit| (self.failed_delim_mask & bit) != 0)
    }

    fn mark_delim_failed(&mut self, byte: u8, dlen: usize) {
        if let Some(bit) = Self::delim_bit(byte, dlen) {
            self.failed_delim_mask |= bit;
        }
    }

    fn is_backtick_failed(&self, ticks: usize) -> bool {
        (1..=64).contains(&ticks) && (self.failed_backtick_mask & (1u64 << (ticks - 1))) != 0
    }

    fn mark_backtick_failed(&mut self, ticks: usize) {
        if (1..=64).contains(&ticks) {
            self.failed_backtick_mask |= 1u64 << (ticks - 1);
        }
    }
}

/// Parse inline Markdown elements starting at `base_pos` (1-based line & column).
pub fn parse_inlines(input: &str, base_pos: SourcePos, fm: &Frontmatter) -> Vec<Inline> {
    parse_inlines_depth(input, base_pos, fm, None, 0, false)
}

/// Parse inline Markdown elements with an optional document [`LinkDefMap`] for reference-style
/// links and images.
pub(crate) fn parse_inlines_with_defs(
    input: &str,
    base_pos: SourcePos,
    fm: &Frontmatter,
    defs: Option<&LinkDefMap>,
) -> Vec<Inline> {
    parse_inlines_depth(input, base_pos, fm, defs, 0, false)
}

/// Extract concatenated plain text from a slice of inline nodes.
pub fn inline_plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    append_inline_plain_text(inlines, &mut out);
    out
}

pub(crate) fn append_inline_plain_text(inlines: &[Inline], out: &mut String) {
    for node in inlines {
        match node {
            Inline::Text(s) | Inline::Code(s) | Inline::Math(s) => out.push_str(s),
            Inline::Strong(children)
            | Inline::Emphasis(children)
            | Inline::Strikethrough(children)
            | Inline::Link { text: children, .. } => append_inline_plain_text(children, out),
            Inline::Image { alt, .. } => out.push_str(alt),
            Inline::Autolink { url, .. } => out.push_str(url),
            Inline::HardBreak => out.push(' '),
            Inline::InlineComponent(_) => {}
        }
    }
}

fn parse_inlines_depth(
    input: &str,
    base_pos: SourcePos,
    fm: &Frontmatter,
    defs: Option<&LinkDefMap>,
    depth: usize,
    in_link: bool,
) -> Vec<Inline> {
    if depth >= MAX_INLINE_DEPTH {
        return if input.is_empty() {
            Vec::new()
        } else {
            vec![Inline::Text(input.to_string())]
        };
    }

    let mut out: Vec<Inline> = Vec::new();
    let mut text_buf = String::new();
    let mut limits = ScanLimits::default();
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut line = base_pos.line;
    let mut col = base_pos.column;

    let flush_text = |buf: &mut String, out: &mut Vec<Inline>| {
        if !buf.is_empty() {
            out.push(Inline::Text(std::mem::take(buf)));
        }
    };

    while i < len {
        let rest = &input[i..];
        let b = bytes[i];

        // Backslash escape for ASCII punctuation or hard break (`\<newline>`).
        if b == b'\\' && i + 1 < len {
            let next = bytes[i + 1];
            if next == b'\n' {
                flush_text(&mut text_buf, &mut out);
                out.push(Inline::HardBreak);
                i += 2;
                line += 1;
                col = 1;
                while i < len && bytes[i] == b' ' {
                    i += 1;
                    col += 1;
                }
                continue;
            }
            if next.is_ascii_punctuation() {
                text_buf.push(next as char);
                i += 2;
                col += 2;
                continue;
            }
        }

        // Two or more trailing spaces before `\n` -> CommonMark hard line break.
        if b == b' ' {
            let sp = rest.bytes().take_while(|&c| c == b' ').count();
            if sp >= 2 && bytes.get(i + sp) == Some(&b'\n') {
                flush_text(&mut text_buf, &mut out);
                out.push(Inline::HardBreak);
                i += sp + 1;
                line += 1;
                col = 1;
                while i < len && bytes[i] == b' ' {
                    i += 1;
                    col += 1;
                }
                continue;
            }
        }

        // Inline code span: `...` or ``...`` (any N matching backticks).
        if b == b'`' {
            if let Some((code, consumed)) = parse_code_span_with_limits(rest, &mut limits) {
                flush_text(&mut text_buf, &mut out);
                out.push(Inline::Code(code));
                advance_pos(rest, consumed, &mut line, &mut col);
                i += consumed;
                continue;
            }
            let ticks = rest.bytes().take_while(|&c| c == b'`').count();
            text_buf.push_str(&rest[..ticks]);
            i += ticks;
            col += ticks;
            continue;
        }

        // Inline LaTeX math span: `$...$` (Pandoc/KaTeX rules) or inline `$$...$$`.
        if b == b'$' {
            if let Some((latex, consumed)) = parse_inline_math_with_limits(rest, &mut limits) {
                flush_text(&mut text_buf, &mut out);
                out.push(Inline::Math(latex));
                advance_pos(rest, consumed, &mut line, &mut col);
                i += consumed;
                continue;
            }
            let dollars = rest.bytes().take_while(|&c| c == b'$').count();
            text_buf.push_str(&rest[..dollars]);
            i += dollars;
            col += dollars;
            continue;
        }

        // HTML character references (`&amp;`, `&#123;`, `&#x1F600;`, ...).
        if b == b'&'
            && let Some((ch, consumed)) = decode_html_entity(rest)
        {
            text_buf.push(ch);
            advance_pos(rest, consumed, &mut line, &mut col);
            i += consumed;
            continue;
        }

        // `{frontmatter.key}` simple interpolation.
        if b == b'{'
            && let Some((resolved, consumed)) = parse_frontmatter_expr(rest, fm, &mut limits)
        {
            text_buf.push_str(&resolved);
            advance_pos(rest, consumed, &mut line, &mut col);
            i += consumed;
            continue;
        }

        // Image: `![alt](url "title")`, `![alt][ref]`, `![alt][]`, `![alt]`.
        if b == b'!'
            && rest.starts_with("![")
            && let Some((alt_raw, url, title, consumed)) =
                parse_link_or_image(&rest[1..], defs, &mut limits)
        {
            flush_text(&mut text_buf, &mut out);
            let alt_inlines =
                parse_inlines_depth(alt_raw, SourcePos::new(line, col + 2), fm, defs, depth + 1, true);
            let alt = inline_plain_text(&alt_inlines);
            out.push(Inline::Image {
                alt,
                url,
                title,
                pos: SourcePos::new(line, col),
            });
            advance_pos(rest, consumed + 1, &mut line, &mut col);
            i += consumed + 1;
            continue;
        }

        // Link: `[text](url "title")`, `[text][ref]`, `[text][]`, `[text]` (non-nested).
        if !in_link
            && b == b'['
            && let Some((label, url, title, consumed)) =
                parse_link_or_image(rest, defs, &mut limits)
        {
            flush_text(&mut text_buf, &mut out);
            let link_pos = SourcePos::new(line, col);
            let label_pos = SourcePos::new(line, col + 1);
            let children = parse_inlines_depth(label, label_pos, fm, defs, depth + 1, true);
            out.push(Inline::Link {
                text: children,
                url,
                title,
                pos: link_pos,
            });
            advance_pos(rest, consumed, &mut line, &mut col);
            i += consumed;
            continue;
        }

        // Angle autolink `<https://...>` / `<user@host>` or inline self-closing `<Badge />`.
        if b == b'<' {
            if !in_link
                && let Some((url, consumed)) = parse_angle_autolink(rest, &mut limits)
            {
                flush_text(&mut text_buf, &mut out);
                out.push(Inline::Autolink {
                    url,
                    pos: SourcePos::new(line, col),
                });
                advance_pos(rest, consumed, &mut line, &mut col);
                i += consumed;
                continue;
            }
            if !limits.no_close_angle
                && let Some((comp, consumed)) =
                    parse_inline_component(rest, SourcePos::new(line, col), fm)
            {
                flush_text(&mut text_buf, &mut out);
                out.push(Inline::InlineComponent(comp));
                advance_pos(rest, consumed, &mut line, &mut col);
                i += consumed;
                continue;
            }
        }

        // Bare GFM URL autolink literal (`https://...`, `http://...`, `www....`).
        if !in_link
            && (rest.starts_with("https://")
                || rest.starts_with("http://")
                || rest.starts_with("www."))
            && valid_autolink_boundary(input, i)
            && let Some((url, consumed)) = parse_bare_url_autolink(rest)
        {
            flush_text(&mut text_buf, &mut out);
            out.push(Inline::Autolink {
                url,
                pos: SourcePos::new(line, col),
            });
            advance_pos(rest, consumed, &mut line, &mut col);
            i += consumed;
            continue;
        }

        // Bare GFM email autolink literal (`user@example.com`).
        if !in_link
            && b.is_ascii_alphanumeric()
            && valid_email_boundary(input, i)
            && let Some((url, consumed)) = parse_bare_email_autolink(rest)
        {
            flush_text(&mut text_buf, &mut out);
            out.push(Inline::Autolink {
                url,
                pos: SourcePos::new(line, col),
            });
            advance_pos(rest, consumed, &mut line, &mut col);
            i += consumed;
            continue;
        }

        // GFM strikethrough: `~~...~~` or `~...~`; emit full run verbatim on `>= 3` or miss.
        if b == b'~' {
            let tildes = rest.bytes().take_while(|&c| c == b'~').count();
            if (tildes == 1 || tildes == 2)
                && let Some((inner, consumed)) =
                    find_exact_delimited(rest, b'~', tildes, false, &mut limits)
            {
                flush_text(&mut text_buf, &mut out);
                let child_pos = SourcePos::new(line, col + tildes);
                let children = parse_inlines_depth(inner, child_pos, fm, defs, depth + 1, in_link);
                out.push(Inline::Strikethrough(children));
                advance_pos(rest, consumed, &mut line, &mut col);
                i += consumed;
                continue;
            }
            text_buf.push_str(&rest[..tildes]);
            i += tildes;
            col += tildes;
            continue;
        }

        // Emphasis / Strong (`*`, `**`, `***` or `_`, `__`, `___`).
        // Always emit the entire unmatched run verbatim so `***a **b**` never steals `**b**`.
        if b == b'*' || b == b'_' {
            let run = rest.bytes().take_while(|&c| c == b).count();
            let forbid_intraword = b == b'_';
            if (1..=3).contains(&run)
                && (!forbid_intraword || !prev_is_alnum(input, i))
                && let Some((inner, consumed)) =
                    find_delimited(rest, b, run, forbid_intraword, &mut limits)
            {
                flush_text(&mut text_buf, &mut out);
                let child_pos = SourcePos::new(line, col + run);
                let children = parse_inlines_depth(inner, child_pos, fm, defs, depth + 1, in_link);
                let node = match run {
                    3 => Inline::Strong(vec![Inline::Emphasis(children)]),
                    2 => Inline::Strong(children),
                    _ => Inline::Emphasis(children),
                };
                out.push(node);
                advance_pos(rest, consumed, &mut line, &mut col);
                i += consumed;
                continue;
            }
            text_buf.push_str(&rest[..run]);
            i += run;
            col += run;
            continue;
        }

        // Regular UTF-8 character.
        let Some(ch) = rest.chars().next() else {
            break;
        };
        text_buf.push(ch);
        i += ch.len_utf8();
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }

    flush_text(&mut text_buf, &mut out);
    out
}

fn prev_is_alnum(s: &str, idx: usize) -> bool {
    s[..idx]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
}

fn valid_autolink_boundary(s: &str, idx: usize) -> bool {
    let Some(prev) = s[..idx].chars().next_back() else {
        return true;
    };
    prev.is_whitespace() || matches!(prev, '(' | '[' | '*' | '_' | '~' | '>' | ':')
}

fn valid_email_boundary(s: &str, idx: usize) -> bool {
    let Some(prev) = s[..idx].chars().next_back() else {
        return true;
    };
    !prev.is_alphanumeric() && !matches!(prev, '.' | '-' | '_' | '+' | '@' | '/')
}

fn advance_pos(slice: &str, consumed: usize, line: &mut usize, col: &mut usize) {
    for ch in slice[..consumed].chars() {
        if ch == '\n' {
            *line += 1;
            *col = 1;
        } else {
            *col += 1;
        }
    }
}

/// Parse an inline code span (`` `...` ``, `` ``...`` ``, ...) starting at byte 0 of `rest`.
///
/// Returns `(normalized_code_content, consumed_bytes)` on a matching closing backtick run.
pub(crate) fn parse_code_span(rest: &str) -> Option<(String, usize)> {
    let mut limits = ScanLimits::default();
    parse_code_span_with_limits(rest, &mut limits)
}

pub(crate) fn parse_code_span_with_limits(
    rest: &str,
    limits: &mut ScanLimits,
) -> Option<(String, usize)> {
    let ticks = rest.bytes().take_while(|&b| b == b'`').count();
    if ticks == 0 || limits.is_backtick_failed(ticks) {
        return None;
    }
    let after = &rest[ticks..];
    let bytes = after.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if run == ticks {
                let raw = &after[..i];
                let line_norm = raw.replace('\n', " ");
                // CommonMark strips one leading and one trailing space if both exist and non-blank.
                let normalized = if line_norm.len() >= 2
                    && line_norm.starts_with(' ')
                    && line_norm.ends_with(' ')
                    && line_norm.bytes().any(|b| b != b' ')
                {
                    line_norm[1..line_norm.len() - 1].to_string()
                } else {
                    line_norm
                };
                return Some((normalized, ticks + i + ticks));
            }
            i += run;
        } else {
            i += 1;
        }
    }
    limits.mark_backtick_failed(ticks);
    None
}

fn parse_frontmatter_expr(
    rest: &str,
    fm: &Frontmatter,
    limits: &mut ScanLimits,
) -> Option<(String, usize)> {
    if limits.no_close_brace {
        return None;
    }
    let Some(close) = rest.find('}') else {
        limits.no_close_brace = true;
        return None;
    };
    let inner = rest[1..close].trim();
    let key = inner.strip_prefix("frontmatter.")?.trim();
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    let resolved = fm.resolve_str(key).unwrap_or_default();
    Some((resolved, close + 1))
}

/// Find a matching closing delimiter run of `delim_byte` with length `>= dlen` (skipping exact
/// `2`-byte runs when searching for `dlen == 1` so `*foo **bar** baz*` does not close early).
fn find_delimited<'a>(
    rest: &'a str,
    delim_byte: u8,
    dlen: usize,
    forbid_intraword: bool,
    limits: &mut ScanLimits,
) -> Option<(&'a str, usize)> {
    if limits.is_delim_failed(delim_byte, dlen) {
        return None;
    }
    let after = &rest[dlen..];
    if after.starts_with(char::is_whitespace) || after.is_empty() {
        return None;
    }
    let bytes = after.as_bytes();
    let mut i = 0usize;
    let mut saw_closer_candidate = false;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
            i += 2;
            continue;
        }
        if bytes[i] == b'`'
            && let Some((_, span)) = parse_code_span_with_limits(&after[i..], limits)
        {
            i += span;
            continue;
        }
        if bytes[i] == b'$'
            && let Some((_, span)) = parse_inline_math_with_limits(&after[i..], limits)
        {
            i += span;
            continue;
        }
        if bytes[i] == delim_byte {
            let run = bytes[i..].iter().take_while(|&&b| b == delim_byte).count();
            if dlen == 1 && run == 2 {
                i += run;
                continue;
            }
            if run >= dlen {
                let close_offset = i + (run - dlen);
                let inner = &after[..close_offset];
                let valid_close = !inner.is_empty() && !inner.ends_with(char::is_whitespace);
                let after_close = &after[close_offset + dlen..];
                let intraword_ok = !forbid_intraword
                    || !after_close
                        .chars()
                        .next()
                        .is_some_and(char::is_alphanumeric);
                if valid_close {
                    saw_closer_candidate = true;
                    if intraword_ok {
                        return Some((inner, dlen + close_offset + dlen));
                    }
                }
            }
            i += run;
            continue;
        }
        i += after[i..].chars().next().map_or(1, char::len_utf8);
    }
    if !saw_closer_candidate {
        limits.mark_delim_failed(delim_byte, dlen);
    }
    None
}

/// Find a matching closing delimiter run of EXACT length `dlen` (used for GFM `~` / `~~`).
fn find_exact_delimited<'a>(
    rest: &'a str,
    delim_byte: u8,
    dlen: usize,
    forbid_intraword: bool,
    limits: &mut ScanLimits,
) -> Option<(&'a str, usize)> {
    if limits.is_delim_failed(delim_byte, dlen) {
        return None;
    }
    let after = &rest[dlen..];
    if after.starts_with(char::is_whitespace) || after.is_empty() {
        return None;
    }
    let bytes = after.as_bytes();
    let mut i = 0usize;
    let mut saw_closer_candidate = false;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
            i += 2;
            continue;
        }
        if bytes[i] == b'`'
            && let Some((_, span)) = parse_code_span_with_limits(&after[i..], limits)
        {
            i += span;
            continue;
        }
        if bytes[i] == b'$'
            && let Some((_, span)) = parse_inline_math_with_limits(&after[i..], limits)
        {
            i += span;
            continue;
        }
        if bytes[i] == delim_byte {
            let run = bytes[i..].iter().take_while(|&&b| b == delim_byte).count();
            if run == dlen {
                let inner = &after[..i];
                let valid_close = !inner.is_empty() && !inner.ends_with(char::is_whitespace);
                let after_close = &after[i + dlen..];
                let intraword_ok = !forbid_intraword
                    || !after_close
                        .chars()
                        .next()
                        .is_some_and(char::is_alphanumeric);
                if valid_close {
                    saw_closer_candidate = true;
                    if intraword_ok {
                        return Some((inner, dlen + i + dlen));
                    }
                }
            }
            i += run;
            continue;
        }
        i += after[i..].chars().next().map_or(1, char::len_utf8);
    }
    if !saw_closer_candidate {
        limits.mark_delim_failed(delim_byte, dlen);
    }
    None
}
