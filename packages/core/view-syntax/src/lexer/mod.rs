//! Lightweight zero-dependency Rust source lexer for `view!` syntax and `.rs` file scanning.

mod types;

pub use types::{ByteSpan, LexError, LineCol, Tok, Token};

/// Owned token and line-start tables of one lexed source, detached from the source borrow so
/// callers can cache a lexed file (the `nv dev` baseline) and re-lex into the same buffers.
///
/// # Examples
///
/// ```rust
/// use nativeview_view_syntax::LexTables;
///
/// let src = r#"Node(test_id: "root") { Text("hi") }"#;
/// let tables = LexTables::tokenize(src).expect("valid tokens");
/// let lex = tables.lex(src);
/// assert_eq!(lex.ident(0), Some("Node"));
/// assert!(lex.is_punct(1, b'('));
/// assert!(lex.close(1) > 1);
/// ```
#[derive(Debug, Clone, Default)]
pub struct LexTables {
    tokens: Vec<Token>,
    line_starts: Vec<usize>,
    /// Delimiter stack scratch reused across [`Self::tokenize_into`] calls.
    stack: Vec<(u8, usize, usize)>,
}

impl LexTables {
    /// Lexes `src` into fresh tables.
    pub fn tokenize(src: &str) -> Result<Self, LexError> {
        let mut tables = Self::default();
        tables.tokenize_into(src)?;
        Ok(tables)
    }

    /// Borrowed [`Lex`] view of these tables over the `src` they were lexed from.
    #[inline]
    pub fn lex<'a>(&'a self, src: &'a str) -> Lex<'a> {
        debug_assert!(
            self.line_starts.last().is_none_or(|&s| s <= src.len())
                && self.tokens.last().is_none_or(|t| t.end <= src.len()),
            "LexTables paired with a different source"
        );
        Lex {
            src,
            tokens: &self.tokens,
            line_starts: &self.line_starts,
        }
    }

    /// Lexes `src`, reusing this table's buffers (zero allocations once capacity suffices).
    /// The tables are empty after an error.
    pub fn tokenize_into(&mut self, src: &str) -> Result<(), LexError> {
        let result = self.fill(src);
        if result.is_err() {
            self.tokens.clear();
            self.line_starts.clear();
        }
        result
    }

    fn fill(&mut self, src: &str) -> Result<(), LexError> {
        let bytes = src.as_bytes();
        let line_starts = &mut self.line_starts;
        line_starts.clear();
        line_starts.push(0);
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        let tokens = &mut self.tokens;
        tokens.clear();
        tokens.reserve(src.len() / 5);
        let stack = &mut self.stack;
        stack.clear();
        // Skip optional leading UTF-8 BOM (`\u{FEFF}`).
        let mut pos = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            3
        } else {
            0
        };
        let len = bytes.len();

        while pos < len {
            let b = bytes[pos];
            if b.is_ascii_whitespace() {
                pos += 1;
                continue;
            }
            if b == b'/' && pos + 1 < len {
                if bytes[pos + 1] == b'/' {
                    pos += 2;
                    while pos < len && bytes[pos] != b'\n' {
                        pos += 1;
                    }
                    continue;
                }
                if bytes[pos + 1] == b'*' {
                    let start = pos;
                    pos += 2;
                    let mut depth = 1u32;
                    while pos + 1 < len && depth > 0 {
                        if bytes[pos] == b'/' && bytes[pos + 1] == b'*' {
                            depth += 1;
                            pos += 2;
                        } else if bytes[pos] == b'*' && bytes[pos + 1] == b'/' {
                            depth -= 1;
                            pos += 2;
                        } else {
                            pos += 1;
                        }
                    }
                    if depth != 0 {
                        return Err(LexError::UnterminatedComment { offset: start });
                    }
                    continue;
                }
            }
            // Raw strings: `r#"..."#`, `br#"..."#`, `cr#"..."#`.
            if let Some((end, is_plain)) = Lex::try_raw_string(bytes, pos)? {
                tokens.push(Token {
                    kind: if is_plain { Tok::RawStr } else { Tok::OtherLit },
                    start: pos,
                    end,
                    close: 0,
                });
                pos = end;
                continue;
            }
            // Byte/C normal strings: `b"..."`, `c"..."`.
            if (b == b'b' || b == b'c') && pos + 1 < len && bytes[pos + 1] == b'"' {
                let end = Lex::scan_double_quoted(bytes, pos + 1)?;
                tokens.push(Token {
                    kind: Tok::OtherLit,
                    start: pos,
                    end,
                    close: 0,
                });
                pos = end;
                continue;
            }
            // Byte char literal `b'x'`.
            if b == b'b' && pos + 1 < len && bytes[pos + 1] == b'\'' {
                let end = Lex::try_char_literal(bytes, pos + 1)
                    .ok_or(LexError::UnterminatedChar { offset: pos })?;
                tokens.push(Token {
                    kind: Tok::OtherLit,
                    start: pos,
                    end,
                    close: 0,
                });
                pos = end;
                continue;
            }
            // Normal string literal.
            if b == b'"' {
                let end = Lex::scan_double_quoted(bytes, pos)?;
                tokens.push(Token {
                    kind: Tok::Str,
                    start: pos,
                    end,
                    close: 0,
                });
                pos = end;
                continue;
            }
            // Char literal vs lifetime.
            if b == b'\'' {
                if let Some(end) = Lex::try_char_literal(bytes, pos) {
                    tokens.push(Token {
                        kind: Tok::OtherLit,
                        start: pos,
                        end,
                        close: 0,
                    });
                    pos = end;
                } else {
                    let start = pos;
                    pos = Lex::scan_ident_tail(src, pos + 1);
                    tokens.push(Token {
                        kind: Tok::OtherLit,
                        start,
                        end: pos,
                        close: 0,
                    });
                }
                continue;
            }
            // Raw identifier `r#ident`.
            if b == b'r'
                && pos + 2 < len
                && bytes[pos + 1] == b'#'
                && (Lex::ident_head(bytes[pos + 2])
                    || (bytes[pos + 2] >= 0x80
                        && src[pos + 2..]
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_alphabetic() || c == '_')))
            {
                let start = pos;
                pos = Lex::scan_ident_tail(src, pos + 2);
                tokens.push(Token {
                    kind: Tok::Ident,
                    start,
                    end: pos,
                    close: 0,
                });
                continue;
            }
            // Identifier (ASCII or Unicode) and non-ASCII whitespace.
            if Lex::ident_head(b) {
                let start = pos;
                pos = Lex::scan_ident_tail(src, pos + 1);
                tokens.push(Token {
                    kind: Tok::Ident,
                    start,
                    end: pos,
                    close: 0,
                });
                continue;
            }
            if b >= 0x80 {
                let start = pos;
                let Some(ch) = src[pos..].chars().next() else {
                    break;
                };
                if ch.is_whitespace() {
                    pos += ch.len_utf8();
                    continue;
                }
                if ch.is_alphabetic() || ch == '_' {
                    pos = Lex::scan_ident_tail(src, pos + ch.len_utf8());
                    tokens.push(Token {
                        kind: Tok::Ident,
                        start,
                        end: pos,
                        close: 0,
                    });
                } else {
                    pos += ch.len_utf8();
                    tokens.push(Token {
                        kind: Tok::OtherLit,
                        start,
                        end: pos,
                        close: 0,
                    });
                }
                continue;
            }
            // Number literal (disable `e`/`E` sign continuation and `.digit` fraction for `0x`/`0b`/`0o`).
            if b.is_ascii_digit() {
                let start = pos;
                let is_radix = b == b'0'
                    && pos + 1 < len
                    && matches!(bytes[pos + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O');
                pos += 1;
                while pos < len {
                    let c = bytes[pos];
                    let cont = c.is_ascii_alphanumeric()
                        || c == b'_'
                        || (!is_radix
                            && c == b'.'
                            && pos + 1 < len
                            && bytes[pos + 1].is_ascii_digit())
                        || (!is_radix
                            && (c == b'+' || c == b'-')
                            && pos > start
                            && matches!(bytes[pos - 1], b'e' | b'E'));
                    if cont {
                        pos += 1;
                    } else {
                        break;
                    }
                }
                tokens.push(Token {
                    kind: Tok::Number,
                    start,
                    end: pos,
                    close: 0,
                });
                continue;
            }
            // Single-byte punctuation + delimiter matching.
            let tok_idx = tokens.len();
            match b {
                b'{' | b'(' | b'[' => stack.push((b, tok_idx, pos)),
                b'}' | b')' | b']' => {
                    let expected = match b {
                        b'}' => b'{',
                        b')' => b'(',
                        _ => b'[',
                    };
                    let Some((open_ch, open_idx, _)) = stack.pop() else {
                        return Err(LexError::UnmatchedClose {
                            offset: pos,
                            found: char::from(b),
                        });
                    };
                    if open_ch != expected {
                        return Err(LexError::UnmatchedClose {
                            offset: pos,
                            found: char::from(b),
                        });
                    }
                    tokens[open_idx].close = tok_idx;
                }
                _ => {}
            }
            tokens.push(Token {
                kind: Tok::Punct,
                start: pos,
                end: pos + 1,
                close: 0,
            });
            pos += 1;
        }
        if let Some((open_ch, _, offset)) = stack.pop() {
            return Err(LexError::UnclosedDelimiter {
                offset,
                open: char::from(open_ch),
            });
        }
        Ok(())
    }
}

/// Borrowed view of a tokenized Rust source with precomputed line-start table and O(1)
/// delimiter matching (see [`LexTables`]).
#[derive(Debug, Clone, Copy)]
pub struct Lex<'a> {
    /// Original UTF-8 source text.
    pub src: &'a str,
    /// Flat slice of lexed [`Token`]s in source order.
    pub tokens: &'a [Token],
    line_starts: &'a [usize],
}

impl<'a> Lex<'a> {
    /// Returns the total number of tokens in this lexed view.
    #[inline]
    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    /// Returns `true` if the source produced zero tokens.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// Returns the [`Tok`] category of token `idx`.
    #[inline]
    pub fn kind(&self, idx: usize) -> Tok {
        self.tokens[idx].kind
    }

    /// Returns the original source slice for token `idx`.
    #[inline]
    pub fn text(&self, idx: usize) -> &'a str {
        let t = &self.tokens[idx];
        &self.src[t.start..t.end]
    }

    /// Returns the [`ByteSpan`] of token `idx`.
    #[inline]
    pub fn span(&self, idx: usize) -> ByteSpan {
        let t = &self.tokens[idx];
        ByteSpan::new(t.start, t.end)
    }

    /// Returns a [`ByteSpan`] covering tokens `start_tok..end_tok`.
    #[inline]
    pub fn range_span(&self, start_tok: usize, end_tok: usize) -> ByteSpan {
        if start_tok >= end_tok || start_tok >= self.tokens.len() {
            let off = self
                .tokens
                .get(start_tok)
                .map_or(self.src.len(), |t| t.start);
            return ByteSpan::new(off, off);
        }
        let last = end_tok.min(self.tokens.len()) - 1;
        ByteSpan::new(self.tokens[start_tok].start, self.tokens[last].end)
    }

    /// Returns the identifier text at `idx` if it is a [`Tok::Ident`].
    #[inline]
    pub fn ident(&self, idx: usize) -> Option<&'a str> {
        (idx < self.tokens.len() && self.tokens[idx].kind == Tok::Ident).then(|| self.text(idx))
    }

    /// Returns `true` if token `idx` is an identifier equal to `expected`.
    #[inline]
    pub fn is_ident(&self, idx: usize, expected: &str) -> bool {
        self.ident(idx) == Some(expected)
    }

    /// Returns the ASCII punctuation byte at `idx` if it is a [`Tok::Punct`].
    #[inline]
    pub fn punct_byte(&self, idx: usize) -> Option<u8> {
        (idx < self.tokens.len() && self.tokens[idx].kind == Tok::Punct)
            .then(|| self.src.as_bytes()[self.tokens[idx].start])
    }

    /// Returns `true` if token `idx` is punctuation byte `ch`.
    #[inline]
    pub fn is_punct(&self, idx: usize, ch: u8) -> bool {
        self.punct_byte(idx) == Some(ch)
    }

    /// Returns `true` if token `idx` is a normal or raw string literal.
    #[inline]
    pub fn is_string_lit(&self, idx: usize) -> bool {
        idx < self.tokens.len() && matches!(self.tokens[idx].kind, Tok::Str | Tok::RawStr)
    }

    /// Returns the matching closing delimiter token index for opening delimiter `open`.
    #[inline]
    pub fn close(&self, open: usize) -> usize {
        self.tokens[open].close
    }

    /// Advances past token `idx`, skipping an entire `{...}`, `(...)`, or `[...]` group in O(1).
    #[inline]
    pub fn step_over(&self, idx: usize) -> usize {
        if matches!(self.punct_byte(idx), Some(b'{' | b'(' | b'[')) {
            self.tokens[idx].close + 1
        } else {
            idx + 1
        }
    }

    /// Maps a UTF-8 `byte_offset` to a 1-based [`LineCol`] using binary search.
    pub fn line_col(&self, byte_offset: usize) -> LineCol {
        let clamped = byte_offset.min(self.src.len());
        let line_idx = self
            .line_starts
            .partition_point(|&s| s <= clamped)
            .saturating_sub(1);
        let mut line_start = self.line_starts[line_idx];
        if line_idx == 0 && self.src.starts_with('\u{FEFF}') {
            line_start = 3.min(clamped);
        }
        let col = self.src[line_start..clamped].chars().count() + 1;
        LineCol {
            line: (line_idx + 1) as u32,
            col: col as u32,
        }
    }

    /// Attempts to skip a Rust string, raw string, byte/C string, or character literal at `pos`.
    ///
    /// Shared by `interp.rs` so string-interpolation scanning handles raw strings and char
    /// literals identically to the lexer without duplicating escape logic.
    pub(crate) fn try_skip_literal(bytes: &[u8], pos: usize) -> Result<Option<usize>, LexError> {
        let len = bytes.len();
        if pos >= len {
            return Ok(None);
        }
        let b = bytes[pos];
        if let Some((end, _)) = Self::try_raw_string(bytes, pos)? {
            return Ok(Some(end));
        }
        if (b == b'b' || b == b'c') && pos + 1 < len && bytes[pos + 1] == b'"' {
            return Ok(Some(Self::scan_double_quoted(bytes, pos + 1)?));
        }
        if b == b'b' && pos + 1 < len && bytes[pos + 1] == b'\'' {
            return Ok(Self::try_char_literal(bytes, pos + 1));
        }
        if b == b'"' {
            return Ok(Some(Self::scan_double_quoted(bytes, pos)?));
        }
        if b == b'\'' {
            return Ok(Self::try_char_literal(bytes, pos));
        }
        Ok(None)
    }

    fn scan_ident_tail(src: &str, mut pos: usize) -> usize {
        let bytes = src.as_bytes();
        let len = bytes.len();
        while pos < len {
            let b = bytes[pos];
            if Self::ident_cont(b) {
                pos += 1;
            } else if b >= 0x80 {
                let Some(ch) = src[pos..].chars().next() else {
                    break;
                };
                if ch.is_alphanumeric() || ch == '_' {
                    pos += ch.len_utf8();
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        pos
    }

    #[inline]
    fn ident_head(b: u8) -> bool {
        b.is_ascii_alphabetic() || b == b'_'
    }

    #[inline]
    fn ident_cont(b: u8) -> bool {
        b.is_ascii_alphanumeric() || b == b'_'
    }

    fn scan_double_quoted(bytes: &[u8], open: usize) -> Result<usize, LexError> {
        let mut i = open + 1;
        let len = bytes.len();
        while i < len {
            let b = bytes[i];
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                return Ok(i + 1);
            }
            i += 1;
        }
        Err(LexError::UnterminatedString { offset: open })
    }

    fn try_char_literal(bytes: &[u8], open: usize) -> Option<usize> {
        let len = bytes.len();
        let i = open + 1;
        if i >= len {
            return None;
        }
        if bytes[i] == b'\\' {
            let mut j = i + 2;
            while j < len && bytes[j] != b'\'' && bytes[j] != b'\n' {
                j += 1;
            }
            return (j < len && bytes[j] == b'\'').then_some(j + 1);
        }
        if bytes[i] == b'\'' || bytes[i] == b'\n' {
            return None;
        }
        let tail = core::str::from_utf8(&bytes[i..]).ok()?;
        let ch = tail.chars().next()?;
        let after = i + ch.len_utf8();
        (after < len && bytes[after] == b'\'').then_some(after + 1)
    }

    fn try_raw_string(bytes: &[u8], start: usize) -> Result<Option<(usize, bool)>, LexError> {
        let len = bytes.len();
        let (mut i, is_plain) = if bytes[start] == b'r' {
            (start + 1, true)
        } else if (bytes[start] == b'b' || bytes[start] == b'c')
            && start + 1 < len
            && bytes[start + 1] == b'r'
        {
            (start + 2, false)
        } else {
            return Ok(None);
        };
        let mut hashes = 0usize;
        while i < len && bytes[i] == b'#' {
            hashes += 1;
            i += 1;
        }
        if i >= len || bytes[i] != b'"' {
            return Ok(None);
        }
        i += 1;
        while i < len {
            if bytes[i] == b'"' {
                let mut h = 0usize;
                while h < hashes && i + 1 + h < len && bytes[i + 1 + h] == b'#' {
                    h += 1;
                }
                if h == hashes {
                    return Ok(Some((i + 1 + hashes, is_plain)));
                }
            }
            i += 1;
        }
        Err(LexError::UnterminatedString { offset: start })
    }
}
