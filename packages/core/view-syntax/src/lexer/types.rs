//! Source position, token, and error types produced by the `view!` lexer.

/// 1-based `(line, column)` source position (UTF-8 scalar column).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct LineCol {
    /// 1-based line number in the source file.
    pub line: u32,
    /// 1-based UTF-8 scalar column within [`Self::line`].
    pub col: u32,
}

impl LineCol {
    /// Creates a 1-based `(line, col)` position.
    #[inline]
    pub const fn new(line: u32, col: u32) -> Self {
        Self { line, col }
    }
}

/// Byte offset range `start..end` into the original UTF-8 source string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ByteSpan {
    /// Inclusive starting byte offset.
    pub start: usize,
    /// Exclusive ending byte offset.
    pub end: usize,
}

impl ByteSpan {
    /// Creates a [`ByteSpan`] covering `start..end`.
    #[inline]
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Byte length of this span (`end.saturating_sub(start)`).
    #[inline]
    pub const fn len(self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Returns `true` when this span covers zero bytes (`start >= end`).
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.start >= self.end
    }

    /// Slices the original UTF-8 source string covered by this span.
    #[inline]
    pub fn slice(self, src: &str) -> &str {
        &src[self.start..self.end]
    }
}

/// Coarse syntactic category of a lexed [`Token`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tok {
    /// Identifier or keyword (including raw identifiers like `r#type`).
    Ident,
    /// Double-quoted Rust string literal (`"..."`).
    Str,
    /// Raw Rust string literal (`r#"..."#`).
    RawStr,
    /// Numeric literal (integer or floating-point).
    Number,
    /// Character, byte-string, C-string, lifetime, or non-ASCII literal token.
    OtherLit,
    /// Single-byte ASCII punctuation or delimiter token.
    Punct,
}

/// One lexed token with byte offsets and O(1) matched closing delimiter index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    /// Syntactic token category.
    pub kind: Tok,
    /// Inclusive starting byte offset in the source string.
    pub start: usize,
    /// Exclusive ending byte offset in the source string.
    pub end: usize,
    /// Matching closing delimiter token index for `{`, `(`, `[` (`0` otherwise).
    pub close: usize,
}

/// Lexer error with byte offset into the input source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LexError {
    /// Block comment `/*` reached end of input without matching `*/`.
    UnterminatedComment {
        /// Byte offset of the opening `/*`.
        offset: usize,
    },
    /// String or raw string literal reached end of input without a closing quote.
    UnterminatedString {
        /// Byte offset of the opening quote or `r#` prefix.
        offset: usize,
    },
    /// Character literal reached end of input or newline without a closing `'`.
    UnterminatedChar {
        /// Byte offset of the opening `'`.
        offset: usize,
    },
    /// Encountered `}`, `)`, or `]` without a matching opening delimiter on the stack.
    UnmatchedClose {
        /// Byte offset of the unexpected closing delimiter.
        offset: usize,
        /// The unexpected closing delimiter character.
        found: char,
    },
    /// Reached end of input with an unclosed `{`, `(`, or `[`.
    UnclosedDelimiter {
        /// Byte offset of the unclosed opening delimiter.
        offset: usize,
        /// The unclosed opening delimiter character.
        open: char,
    },
}
