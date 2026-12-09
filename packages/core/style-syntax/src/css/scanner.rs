//! Zero-allocation CSS byte scanner with `/* ... */` comment skipping and exact `line:col` tracking.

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
    pub(crate) const fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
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
        let end = (self.pos + 1).min(self.bytes.len());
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

    /// Consumes a CSS identifier (ASCII letters, digits, `-`, `_`, or non-ASCII UTF-8).
    pub(crate) fn read_ident(&mut self) -> &'a str {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if is_ident_byte(b) {
                self.pos += 1;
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
    /// validating strings, parens, and brackets.
    pub(crate) fn read_decl_value(&mut self) -> Result<(String, ByteSpan), CssParseError> {
        self.skip_ws_and_comments()?;
        let start = self.pos;
        let mut out = String::new();
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;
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
            if paren_depth == 0 && bracket_depth == 0 && (b == b';' || b == b'}') {
                break;
            }
            match b {
                b'"' | b'\'' => {
                    let q = b as char;
                    let inner = self.read_quoted_string()?;
                    out.push(q);
                    out.push_str(&inner);
                    out.push(q);
                    last_non_ws_end = self.pos;
                }
                b'(' => {
                    paren_depth += 1;
                    self.pos += 1;
                    out.push('(');
                    last_non_ws_end = self.pos;
                }
                b')' => {
                    if paren_depth == 0 {
                        return Err(self.err_here("unmatched `)` in CSS declaration value"));
                    }
                    paren_depth -= 1;
                    self.pos += 1;
                    out.push(')');
                    last_non_ws_end = self.pos;
                }
                b'[' => {
                    bracket_depth += 1;
                    self.pos += 1;
                    out.push('[');
                    last_non_ws_end = self.pos;
                }
                b']' => {
                    if bracket_depth == 0 {
                        return Err(self.err_here("unmatched `]` in CSS declaration value"));
                    }
                    bracket_depth -= 1;
                    self.pos += 1;
                    out.push(']');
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

        if paren_depth > 0 {
            return Err(self.err_at(start, self.pos, "unclosed `(` in CSS declaration value"));
        }
        if bracket_depth > 0 {
            return Err(self.err_at(start, self.pos, "unclosed `[` in CSS declaration value"));
        }
        let trimmed = out.trim().to_owned();
        Ok((trimmed, ByteSpan::new(start, last_non_ws_end)))
    }
}

#[inline]
pub(crate) const fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b >= 0x80
}
