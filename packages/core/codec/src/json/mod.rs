//! Strict RFC 8259 JSON pull scanner and string escaper with zero `serde_json` and zero `unsafe`.
//!
//! [`JsonScanner`] walks one JSON document in place: callers pull object members with
//! [`JsonScanner::next_key`], array elements with [`JsonScanner::next_element`], and scalars with
//! the typed `parse_*` methods, skipping anything they do not need with
//! [`JsonScanner::skip_value`]. Scanning, skipping, numbers, booleans, `null`, and strings without
//! escapes allocate nothing; nesting depth and input size are bounded by [`JsonLimits`].
//!
//! ```rust
//! use nativeview_codec::json::{JsonLimits, JsonScanner};
//!
//! let src = r#"{"name":"demo","version":3,"tags":["a","b"],"extra":{"x":[1,2]}}"#;
//! let mut s = JsonScanner::with_limits(
//!     src,
//!     JsonLimits { max_depth: 16, max_bytes: 1 << 20, max_members: 1024 },
//! )?;
//! let (mut name, mut version, mut tags) = (None, None, Vec::new());
//! s.begin_object()?;
//! while let Some(key) = s.next_key()? {
//!     match &*key {
//!         "name" => name = Some(s.parse_str()?),
//!         "version" => version = Some(s.parse_u64()?),
//!         "tags" => {
//!             s.begin_array()?;
//!             while s.next_element()? {
//!                 tags.push(s.parse_str()?);
//!             }
//!         }
//!         _ => s.skip_value()?,
//!     }
//! }
//! s.finish()?;
//! assert_eq!(name.as_deref(), Some("demo"));
//! assert_eq!(version, Some(3));
//! assert_eq!(tags, ["a", "b"]);
//! # Ok::<(), nativeview_codec::json::JsonError>(())
//! ```

mod error;
mod escape;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
pub use error::{JsonError, JsonErrorKind};
pub use escape::{push_escaped, push_string};

/// Upper bounds applied by [`JsonScanner`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonLimits {
    /// Maximum object/array nesting depth.
    pub max_depth: usize,
    /// Maximum document size in bytes.
    pub max_bytes: usize,
    /// Maximum total object members and array elements across the document (both pulled and
    /// skipped). [`usize::MAX`] leaves the count bounded only by [`Self::max_bytes`].
    pub max_members: usize,
}

impl JsonLimits {
    /// Depth `32`, size [`crate::DEFAULT_MAX_BYTES`] (`16 MiB`), unbounded member count.
    pub const DEFAULT: Self = Self {
        max_depth: 32,
        max_bytes: crate::DEFAULT_MAX_BYTES,
        max_members: usize::MAX,
    };

    /// Returns a copy of `self` with [`Self::max_members`] set to `max_members`.
    #[must_use]
    #[inline]
    pub const fn with_max_members(mut self, max_members: usize) -> Self {
        self.max_members = max_members;
        self
    }
}

impl Default for JsonLimits {
    #[inline]
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Kind of the next JSON value, as seen by [`JsonScanner::peek_kind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonValueKind {
    /// `{ ... }`
    Object,
    /// `[ ... ]`
    Array,
    /// `"..."`
    String,
    /// `-?digits[.digits][e[+-]digits]`
    Number,
    /// `true` / `false`
    Bool,
    /// `null`
    Null,
}

/// Strict, bounded, single-pass RFC 8259 JSON pull scanner over a borrowed document.
#[derive(Debug, Clone)]
pub struct JsonScanner<'a> {
    src: &'a str,
    pos: usize,
    depth: usize,
    max_depth: usize,
    members: usize,
    max_members: usize,
    /// `true` right after `{` / `[`: the next member needs no leading comma.
    after_open: bool,
}

impl<'a> JsonScanner<'a> {
    /// Creates a scanner with [`JsonLimits::DEFAULT`].
    #[inline]
    pub fn new(src: &'a str) -> Result<Self, JsonError> {
        Self::with_limits(src, JsonLimits::DEFAULT)
    }

    /// Creates a scanner, rejecting documents larger than `limits.max_bytes`.
    pub fn with_limits(src: &'a str, limits: JsonLimits) -> Result<Self, JsonError> {
        if src.len() > limits.max_bytes {
            return Err(JsonError {
                kind: JsonErrorKind::TooLarge {
                    len: src.len(),
                    max: limits.max_bytes,
                },
                pos: 0,
            });
        }
        Ok(Self {
            src,
            pos: 0,
            depth: 0,
            max_depth: limits.max_depth,
            members: 0,
            max_members: limits.max_members,
            after_open: false,
        })
    }

    /// Creates a scanner over raw bytes, validating UTF-8 first.
    pub fn from_bytes(bytes: &'a [u8], limits: JsonLimits) -> Result<Self, JsonError> {
        if bytes.len() > limits.max_bytes {
            return Err(JsonError {
                kind: JsonErrorKind::TooLarge {
                    len: bytes.len(),
                    max: limits.max_bytes,
                },
                pos: 0,
            });
        }
        let src = core::str::from_utf8(bytes).map_err(|e| JsonError {
            kind: JsonErrorKind::InvalidUtf8,
            pos: e.valid_up_to(),
        })?;
        Self::with_limits(src, limits)
    }

    /// Current byte offset.
    #[inline]
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Current container nesting depth (`0` at top level).
    #[inline]
    pub fn depth(&self) -> usize {
        self.depth
    }

    /// Total container members (object entries and array elements) scanned so far.
    #[inline]
    pub fn members(&self) -> usize {
        self.members
    }

    #[inline]
    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    #[inline]
    fn eat(&mut self, expected: u8) -> bool {
        let hit = self.peek() == Some(expected);
        self.pos += usize::from(hit);
        hit
    }

    #[inline]
    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    #[inline]
    fn err(&self, kind: JsonErrorKind) -> JsonError {
        JsonError { kind, pos: self.pos }
    }

    #[inline]
    fn unexpected(&self) -> JsonError {
        self.err(match self.peek() {
            None => JsonErrorKind::UnexpectedEof,
            Some(b) => JsonErrorKind::UnexpectedByte(b),
        })
    }

    #[inline]
    fn expect(&mut self, byte: u8) -> Result<(), JsonError> {
        self.skip_ws();
        if self.eat(byte) {
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    /// Skips whitespace and classifies the next value without consuming it.
    pub fn peek_kind(&mut self) -> Result<JsonValueKind, JsonError> {
        self.skip_ws();
        Ok(match self.peek() {
            Some(b'{') => JsonValueKind::Object,
            Some(b'[') => JsonValueKind::Array,
            Some(b'"') => JsonValueKind::String,
            Some(b'-' | b'0'..=b'9') => JsonValueKind::Number,
            Some(b't' | b'f') => JsonValueKind::Bool,
            Some(b'n') => JsonValueKind::Null,
            _ => return Err(self.unexpected()),
        })
    }

    fn open(&mut self, byte: u8) -> Result<(), JsonError> {
        self.skip_ws();
        if self.peek() != Some(byte) {
            return Err(self.unexpected());
        }
        if self.depth >= self.max_depth {
            return Err(self.err(JsonErrorKind::DepthExceeded {
                max: self.max_depth,
            }));
        }
        self.pos += 1;
        self.depth += 1;
        self.after_open = true;
        Ok(())
    }

    /// Consumes `{`; then call [`Self::next_key`] until it returns `None`.
    #[inline]
    pub fn begin_object(&mut self) -> Result<(), JsonError> {
        self.open(b'{')
    }

    /// Consumes `[`; then call [`Self::next_element`] until it returns `false`.
    #[inline]
    pub fn begin_array(&mut self) -> Result<(), JsonError> {
        self.open(b'[')
    }

    /// Advances to the next container member: `Ok(false)` consumed the closing `close` byte.
    fn advance_member(&mut self, close: u8) -> Result<bool, JsonError> {
        self.skip_ws();
        let first = core::mem::take(&mut self.after_open);
        if self.eat(close) {
            self.depth = self.depth.saturating_sub(1);
            return Ok(false);
        }
        if !first && !self.eat(b',') {
            return Err(self.unexpected());
        }
        self.skip_ws();
        if self.members >= self.max_members {
            return Err(self.err(JsonErrorKind::MembersExceeded {
                max: self.max_members,
            }));
        }
        self.members += 1;
        Ok(true)
    }

    /// Reads the next object key and its `:`; `None` consumed the closing `}`.
    ///
    /// The member value must be consumed (parsed or [skipped](Self::skip_value)) before the next
    /// call. Keys without escapes are borrowed from the document.
    pub fn next_key(&mut self) -> Result<Option<Cow<'a, str>>, JsonError> {
        if !self.advance_member(b'}')? {
            return Ok(None);
        }
        let key = self.parse_str()?;
        self.expect(b':')?;
        self.skip_ws();
        Ok(Some(key))
    }

    /// Positions on the next array element; `false` consumed the closing `]`.
    #[inline]
    pub fn next_element(&mut self) -> Result<bool, JsonError> {
        self.advance_member(b']')
    }

    fn open_string(&mut self) -> Result<(), JsonError> {
        self.skip_ws();
        if self.eat(b'"') {
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    /// Parses a string value, borrowing it from the document when it contains no escapes.
    pub fn parse_str(&mut self) -> Result<Cow<'a, str>, JsonError> {
        self.open_string()?;
        let start = self.pos;
        let src = self.src;
        loop {
            match self.peek() {
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(Cow::Borrowed(&src[start..self.pos - 1]));
                }
                Some(b'\\') => break,
                Some(0x00..=0x1F) => return Err(self.err(JsonErrorKind::ControlCharInString)),
                Some(_) => self.pos += 1,
                None => return Err(self.err(JsonErrorKind::UnexpectedEof)),
            }
        }
        let mut out = String::with_capacity(self.pos - start + 16);
        out.push_str(&src[start..self.pos]);
        self.read_string_tail(Some(&mut out))?;
        Ok(Cow::Owned(out))
    }

    /// Parses a string value into `out` (cleared first), reusing its capacity.
    pub fn parse_string_into(&mut self, out: &mut String) -> Result<(), JsonError> {
        out.clear();
        self.open_string()?;
        self.read_string_tail(Some(out))
    }

    /// Parses either JSON `null` (`None`) or an owned string (`Some`).
    pub fn parse_opt_string(&mut self) -> Result<Option<String>, JsonError> {
        if self.peek_kind()? == JsonValueKind::Null {
            self.parse_null()?;
            Ok(None)
        } else {
            Ok(Some(self.parse_str()?.into_owned()))
        }
    }

    /// Parses either JSON `null` (`None`) or an unsigned integer (`Some`).
    pub fn parse_opt_u64(&mut self) -> Result<Option<u64>, JsonError> {
        if self.peek_kind()? == JsonValueKind::Null {
            self.parse_null()?;
            Ok(None)
        } else {
            Ok(Some(self.parse_u64()?))
        }
    }

    /// Validates and skips a string value without allocating.
    pub fn skip_string(&mut self) -> Result<(), JsonError> {
        self.open_string()?;
        self.read_string_tail(None)
    }

    /// Reads the rest of a string after its opening quote, appending decoded text to `out`.
    fn read_string_tail(&mut self, mut out: Option<&mut String>) -> Result<(), JsonError> {
        let src = self.src;
        loop {
            let run_start = self.pos;
            while matches!(self.peek(), Some(b) if b != b'"' && b != b'\\' && b >= 0x20) {
                self.pos += 1;
            }
            // Runs end on ASCII bytes, so the slice is always on char boundaries.
            if let Some(out) = out.as_deref_mut() {
                out.push_str(&src[run_start..self.pos]);
            }
            match self.peek() {
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(());
                }
                Some(b'\\') => {
                    self.pos += 1;
                    let ch = self.read_escape()?;
                    if let Some(out) = out.as_deref_mut() {
                        out.push(ch);
                    }
                }
                Some(_) => return Err(self.err(JsonErrorKind::ControlCharInString)),
                None => return Err(self.err(JsonErrorKind::UnexpectedEof)),
            }
        }
    }

    fn read_escape(&mut self) -> Result<char, JsonError> {
        let Some(esc) = self.peek() else {
            return Err(self.err(JsonErrorKind::UnexpectedEof));
        };
        let ch = match esc {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{0008}',
            b'f' => '\u{000C}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                self.pos += 1;
                return self.read_unicode_escape();
            }
            _ => return Err(self.err(JsonErrorKind::InvalidEscape)),
        };
        self.pos += 1;
        Ok(ch)
    }

    /// Decodes `XXXX` (and a following `\uXXXX` low surrogate); lone surrogates decode to
    /// `U+FFFD`, which RFC 8259 §8.2 permits.
    fn read_unicode_escape(&mut self) -> Result<char, JsonError> {
        let unit = self.read_hex4()?;
        let ch = match unit {
            0xD800..=0xDBFF => {
                if self.src.as_bytes().get(self.pos..self.pos + 2) == Some(b"\\u") {
                    let saved = self.pos;
                    self.pos += 2;
                    let low = self.read_hex4()?;
                    if (0xDC00..=0xDFFF).contains(&low) {
                        let cp = 0x10000 + (((unit - 0xD800) << 10) | (low - 0xDC00));
                        return Ok(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
                    }
                    self.pos = saved;
                }
                char::REPLACEMENT_CHARACTER
            }
            unit => char::from_u32(unit).unwrap_or(char::REPLACEMENT_CHARACTER),
        };
        Ok(ch)
    }

    fn read_hex4(&mut self) -> Result<u32, JsonError> {
        let mut val = 0u32;
        for _ in 0..4 {
            let Some(d) = self.peek().and_then(crate::hex_nibble) else {
                return Err(self.err(if self.peek().is_none() {
                    JsonErrorKind::UnexpectedEof
                } else {
                    JsonErrorKind::InvalidEscape
                }));
            };
            val = (val << 4) | u32::from(d);
            self.pos += 1;
        }
        Ok(val)
    }

    fn skip_digits(&mut self) -> usize {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        self.pos - start
    }

    /// Validates a number against the RFC 8259 grammar and returns its raw text.
    pub fn scan_number(&mut self) -> Result<&'a str, JsonError> {
        self.skip_ws();
        let start = self.pos;
        let fail = |s: &Self| JsonError {
            kind: if s.peek().is_none() {
                JsonErrorKind::UnexpectedEof
            } else {
                JsonErrorKind::InvalidNumber
            },
            pos: s.pos,
        };
        self.eat(b'-');
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.err(JsonErrorKind::InvalidNumber));
                }
            }
            Some(b'1'..=b'9') => {
                self.skip_digits();
            }
            _ => return Err(fail(self)),
        }
        if self.eat(b'.') && self.skip_digits() == 0 {
            return Err(fail(self));
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if self.skip_digits() == 0 {
                return Err(fail(self));
            }
        }
        Ok(&self.src[start..self.pos])
    }

    fn parse_number<T: core::str::FromStr>(&mut self) -> Result<T, JsonError> {
        self.skip_ws();
        let start = self.pos;
        self.scan_number()?.parse::<T>().map_err(|_| JsonError {
            kind: JsonErrorKind::NumberOutOfRange,
            pos: start,
        })
    }

    /// Parses an unsigned integer (no fraction or exponent).
    #[inline]
    pub fn parse_u64(&mut self) -> Result<u64, JsonError> {
        self.parse_number()
    }

    /// Parses a signed integer (no fraction or exponent).
    #[inline]
    pub fn parse_i64(&mut self) -> Result<i64, JsonError> {
        self.parse_number()
    }

    /// Parses a finite `f64`; magnitudes that overflow to infinity are rejected.
    pub fn parse_f64(&mut self) -> Result<f64, JsonError> {
        self.skip_ws();
        let start = self.pos;
        let v: f64 = self.parse_number()?;
        if v.is_finite() {
            Ok(v)
        } else {
            Err(JsonError {
                kind: JsonErrorKind::NumberOutOfRange,
                pos: start,
            })
        }
    }

    fn eat_literal(&mut self, lit: &[u8]) -> bool {
        let hit = self.src.as_bytes().get(self.pos..self.pos + lit.len()) == Some(lit);
        if hit {
            self.pos += lit.len();
        }
        hit
    }

    /// Parses `true` / `false`.
    pub fn parse_bool(&mut self) -> Result<bool, JsonError> {
        self.skip_ws();
        if self.eat_literal(b"true") {
            Ok(true)
        } else if self.eat_literal(b"false") {
            Ok(false)
        } else {
            Err(self.unexpected())
        }
    }

    /// Parses `null`.
    pub fn parse_null(&mut self) -> Result<(), JsonError> {
        self.skip_ws();
        if self.eat_literal(b"null") {
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    /// Validates and skips one complete value of any kind without allocating.
    pub fn skip_value(&mut self) -> Result<(), JsonError> {
        match self.peek_kind()? {
            JsonValueKind::Object => {
                self.begin_object()?;
                while self.advance_member(b'}')? {
                    self.skip_string()?;
                    self.expect(b':')?;
                    self.skip_value()?;
                }
                Ok(())
            }
            JsonValueKind::Array => {
                self.begin_array()?;
                while self.next_element()? {
                    self.skip_value()?;
                }
                Ok(())
            }
            JsonValueKind::String => self.skip_string(),
            JsonValueKind::Number => self.scan_number().map(drop),
            JsonValueKind::Bool => self.parse_bool().map(drop),
            JsonValueKind::Null => self.parse_null(),
        }
    }

    /// Checks that every container was closed and only whitespace follows the top-level value.
    pub fn finish(mut self) -> Result<(), JsonError> {
        self.skip_ws();
        if self.depth != 0 {
            return Err(self.unexpected());
        }
        if self.pos != self.src.len() {
            return Err(self.err(JsonErrorKind::TrailingData));
        }
        Ok(())
    }
}
