//! Typed JSON scanning errors.

use std::fmt;

/// What went wrong while scanning, see [`JsonError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonErrorKind {
    /// Input ended inside a value.
    UnexpectedEof,
    /// A byte that the grammar does not allow at this position.
    UnexpectedByte(u8),
    /// Unknown escape or malformed `\uXXXX` sequence.
    InvalidEscape,
    /// Unescaped control character (`< U+0020`) inside a string.
    ControlCharInString,
    /// Number does not match the RFC 8259 number grammar.
    InvalidNumber,
    /// Valid number that the requested type cannot represent.
    NumberOutOfRange,
    /// Nesting exceeded [`JsonLimits::max_depth`].
    DepthExceeded {
        /// Configured maximum depth.
        max: usize,
    },
    /// Total container members (object entries + array elements) exceeded
    /// [`JsonLimits::max_members`].
    MembersExceeded {
        /// Configured maximum member count.
        max: usize,
    },
    /// Document exceeded [`JsonLimits::max_bytes`].
    TooLarge {
        /// Document length in bytes.
        len: usize,
        /// Configured maximum length.
        max: usize,
    },
    /// Non-whitespace bytes after the top-level value.
    TrailingData,
    /// Input bytes are not valid UTF-8.
    InvalidUtf8,
}

/// Typed, allocation-free JSON scanning error with the byte offset where it was detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonError {
    /// Error category.
    pub kind: JsonErrorKind,
    /// Byte offset into the document.
    pub pos: usize,
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pos = self.pos;
        match self.kind {
            JsonErrorKind::UnexpectedEof => write!(f, "unexpected end of JSON input at byte {pos}"),
            JsonErrorKind::UnexpectedByte(b) => {
                write!(f, "unexpected byte {:?} in JSON at byte {pos}", char::from(b))
            }
            JsonErrorKind::InvalidEscape => write!(f, "invalid JSON string escape at byte {pos}"),
            JsonErrorKind::ControlCharInString => {
                write!(f, "unescaped control character in JSON string at byte {pos}")
            }
            JsonErrorKind::InvalidNumber => write!(f, "invalid JSON number at byte {pos}"),
            JsonErrorKind::NumberOutOfRange => {
                write!(f, "JSON number out of range for target type at byte {pos}")
            }
            JsonErrorKind::DepthExceeded { max } => {
                write!(f, "JSON nesting exceeded maximum depth {max} at byte {pos}")
            }
            JsonErrorKind::MembersExceeded { max } => {
                write!(f, "JSON member count exceeded maximum {max} at byte {pos}")
            }
            JsonErrorKind::TooLarge { len, max } => {
                write!(f, "JSON document of {len} bytes exceeds maximum {max}")
            }
            JsonErrorKind::TrailingData => write!(f, "trailing data after JSON value at byte {pos}"),
            JsonErrorKind::InvalidUtf8 => write!(f, "invalid UTF-8 in JSON at byte {pos}"),
        }
    }
}

impl std::error::Error for JsonError {}
