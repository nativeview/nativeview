//! Zero-allocation CSS byte scanner with `/* ... */` comment skipping and exact `line:col` tracking.

use crate::classes::parse_util::char_len_at;
use crate::css::MAX_CSS_NESTING_DEPTH;
use crate::error::CssParseError;
use crate::span::{ByteSpan, LineCol, line_col_at};

/// Cursor over a CSS source string that tracks byte offsets and produces [`CssParseError`]s with
/// accurate 1-based line and column locations.
#[derive(Debug, Clone)]
pub(crate) struct CssScanner<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> CssScanner<'a> {
    #[inline]
    pub(crate) fn new(src: &'a str) -> Self {
        // Skip optional leading UTF-8 BOM while preserving byte offsets into `src`.
        let pos = if src.starts_with('\u{FEFF}') { 3 } else { 0 };
        Self {
            src,
            bytes: src.as_bytes(),
            pos,
        }
    }

    #[inline]
    pub(crate) const fn src(&self) -> &'a str {
        self.src
    }

    #[inline]
    pub(crate) const fn pos(&self) -> usize {
        self.pos
    }

    #[inline]
    pub(crate) const fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    #[inline]
    pub(crate) fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    #[inline]
    pub(crate) fn peek_at(&self, delta: usize) -> Option<u8> {
        self.bytes.get(self.pos.saturating_add(delta)).copied()
    }

    #[inline]
    pub(crate) fn rest(&self) -> &'a str {
        self.src.get(self.pos..).unwrap_or("")
    }

    #[inline]
    pub(crate) fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    #[inline]
    pub(crate) fn advance(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.bytes.len());
    }

    #[inline]
    pub(crate) fn loc_at(&self, offset: usize) -> LineCol {
        line_col_at(self.src, offset)
    }

    #[inline]
    pub(crate) fn err_at(&self, start: usize, end: usize, message: impl Into<String>) -> CssParseError {
        let clamped_start = start.min(self.bytes.len());
        let clamped_end = end.max(clamped_start).min(self.bytes.len());
        CssParseError::new(
            ByteSpan::new(clamped_start, clamped_end),
            self.loc_at(clamped_start),
            message,
        )
    }

    #[inline]
    pub(crate) fn err_here(&self, message: impl Into<String>) -> CssParseError {
        let len = char_len_at(self.src, self.pos);
        let end = self.pos.saturating_add(len).min(self.bytes.len());
        self.err_at(self.pos, end, message)
    }

    /// Skips ASCII whitespace and `/* ... */` block comments.
    pub(crate) fn skip_ws_and_comments(&mut self) -> Result<(), CssParseError> {
        loop {
            while let Some(b) = self.peek() {
                if b.is_ascii_whitespace() {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if self.peek() == Some(b'/') && self.peek_at(1) == Some(b'*') {
                let comment_start = self.pos;
                self.pos += 2;
                let mut closed = false;
                while self.pos + 1 < self.bytes.len() {
                    if self.bytes[self.pos] == b'*' && self.bytes[self.pos + 1] == b'/' {
                        self.pos += 2;
                        closed = true;
                        break;
                    }
                    self.pos += 1;
                }
                if !closed {
                    return Err(self.err_at(
                        comment_start,
                        self.bytes.len(),
                        "unterminated CSS block comment `/*`",
                    ));
                }
                continue;
            }
            break;
        }
        Ok(())
    }

    /// Consumes a CSS identifier (ASCII letters, digits, `-`, `_`, or non-ASCII non-whitespace UTF-8).
    pub(crate) fn read_ident(&mut self) -> &'a str {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b < 0x80 {
                if is_ascii_ident_byte(b) {
                    self.pos += 1;
                } else {
                    break;
                }
            } else if let Some(ch) = self.rest().chars().next()
                && !ch.is_whitespace()
            {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        self.src.get(start..self.pos).unwrap_or("")
    }

    /// Consumes a quoted CSS string literal (`"..."` or `'...'`) and returns its unquoted content.
    pub(crate) fn read_quoted_string(&mut self) -> Result<String, CssParseError> {
        let start = self.pos;
        let Some(quote) = self.bump() else {
            return Err(self.err_here("expected quoted string"));
        };
        if quote != b'"' && quote != b'\'' {
            return Err(self.err_at(start, start + 1, "expected `\"` or `'`"));
        }
        let mut out = String::new();
        while !self.is_eof() {
            let rest = self.rest();
            let Some(ch) = rest.chars().next() else {
                break;
            };
            self.pos += ch.len_utf8();
            if ch as u32 == u32::from(quote) {
                return Ok(out);
            }
            if ch == '\\' {
                if let Some(escaped) = self.rest().chars().next() {
                    self.pos += escaped.len_utf8();
                    out.push(escaped);
                } else {
                    return Err(self.err_at(start, self.pos, "unterminated escape in CSS string"));
                }
            } else if ch == '\n' {
                return Err(self.err_at(start, self.pos, "unterminated CSS string literal"));
            } else {
                out.push(ch);
            }
        }
        Err(self.err_at(start, self.pos, "unterminated CSS string literal"))
    }

    /// Reads raw text until `;` or `}` at paren/bracket depth 0, stripping inline comments and
    /// validating strings, LIFO parens/brackets, and optional trailing `!important`.
    pub(crate) fn read_decl_value(&mut self) -> Result<(String, ByteSpan), CssParseError> {
        self.skip_ws_and_comments()?;
        let start = self.pos;
        let mut out = String::new();
        let mut stack = [0u8; MAX_CSS_NESTING_DEPTH];
        let mut depth = 0usize;
        let mut last_non_ws_end = start;

        while !self.is_eof() {
            if self.peek() == Some(b'/') && self.peek_at(1) == Some(b'*') {
                self.skip_ws_and_comments()?;
                if !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
                continue;
            }
            let Some(b) = self.peek() else {
                break;
            };
            if depth == 0 && (b == b';' || b == b'}') {
                break;
            }
            match b {
                b'"' | b'\'' => {
                    let q_start = self.pos;
                    let _ = self.read_quoted_string()?;
                    out.push_str(self.src.get(q_start..self.pos).unwrap_or(""));
                    last_non_ws_end = self.pos;
                }
                b'(' | b'[' => {
                    if depth >= MAX_CSS_NESTING_DEPTH {
                        return Err(self.err_here(format!(
                            "CSS value nesting depth exceeds maximum ({MAX_CSS_NESTING_DEPTH})"
                        )));
                    }
                    stack[depth] = b;
                    depth += 1;
                    self.pos += 1;
                    out.push(b as char);
                    last_non_ws_end = self.pos;
                }
                b')' | b']' => {
                    let expected_open = if b == b')' { b'(' } else { b'[' };
                    if depth == 0 {
                        return Err(self.err_here(format!(
                            "unmatched `{}` in CSS declaration value",
                            b as char
                        )));
                    }
                    if stack[depth - 1] != expected_open {
                        let expected_close = if stack[depth - 1] == b'(' { ')' } else { ']' };
                        return Err(self.err_here(format!(
                            "mismatched `{}` (expected `{expected_close}`) in CSS declaration value",
                            b as char
                        )));
                    }
                    depth -= 1;
                    self.pos += 1;
                    out.push(b as char);
                    last_non_ws_end = self.pos;
                }
                b'{' => {
                    return Err(self.err_here("unexpected `{` inside CSS declaration value"));
                }
                _ => {
                    let Some(ch) = self.rest().chars().next() else {
                        break;
                    };
                    self.pos += ch.len_utf8();
                    out.push(ch);
                    if !ch.is_whitespace() {
                        last_non_ws_end = self.pos;
                    }
                }
            }
        }

        if depth > 0 {
            let opener = stack[depth - 1] as char;
            return Err(self.err_at(
                start,
                self.pos,
                format!("unclosed `{opener}` in CSS declaration value"),
            ));
        }
        let trimmed = strip_important_suffix(out.trim()).to_owned();
        Ok((trimmed, ByteSpan::new(start, last_non_ws_end)))
    }
}

fn strip_important_suffix(s: &str) -> &str {
    // CSS Syntax Level 3: optional trailing `! <ws>* important` (ASCII case-insensitive).
    let Some(imp_len) = (s.len() >= 9).then_some(9) else {
        return s;
    };
    let tail_start = s.len() - imp_len;
    if !s.is_char_boundary(tail_start) {
        return s;
    }
    let tail = &s[tail_start..];
    if !tail.eq_ignore_ascii_case("important") {
        return s;
    }
    let before_word = s[..tail_start].trim_end();
    let Some(before_bang) = before_word.strip_suffix('!') else {
        return s;
    };
    before_bang.trim_end()
}

#[inline]
const fn is_ascii_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}
