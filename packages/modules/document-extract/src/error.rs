//! Error types for document text extraction and OCR.

use std::fmt;
use std::io;

/// Error returned when a document cannot be inspected, decoded, or OCR'd.
#[derive(Debug)]
pub enum ExtractError {
    /// Underlying filesystem or I/O failure.
    Io(io::Error),
    /// Input exceeded [`crate::ExtractOptions::max_file_bytes`].
    FileTooLarge {
        /// Actual byte size of the input.
        size_bytes: u64,
        /// Configured byte limit.
        limit_bytes: u64,
    },
    /// Format or OCR backend is unsupported on this platform/configuration.
    UnsupportedFormat(String),
    /// ZIP container structure is invalid or truncated.
    MalformedArchive(String),
    /// ZIP or compressed stream exceeded safety limits (zip-bomb protection).
    ZipBomb(String),
    /// Document payload (XML, PDF, image) is malformed or unreadable.
    MalformedDocument(String),
    /// Document is encrypted or password-protected and cannot be opened without credentials.
    EncryptedDocument(String),
    /// OCR backend failed to recognize text.
    OcrFailed(String),
    /// Caller passed an invalid option or argument.
    InvalidArgument(String),
}

impl fmt::Display for ExtractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::FileTooLarge {
                size_bytes,
                limit_bytes,
            } => write!(
                f,
                "document size ({size_bytes} bytes) exceeds max_file_bytes limit ({limit_bytes} bytes)"
            ),
            Self::UnsupportedFormat(msg) => write!(f, "unsupported document format: {msg}"),
            Self::MalformedArchive(msg) => write!(f, "malformed archive: {msg}"),
            Self::ZipBomb(msg) => write!(f, "archive rejected by decompression safety limits: {msg}"),
            Self::MalformedDocument(msg) => write!(f, "malformed document: {msg}"),
            Self::EncryptedDocument(msg) => write!(f, "encrypted document: {msg}"),
            Self::OcrFailed(msg) => write!(f, "OCR failed: {msg}"),
            Self::InvalidArgument(msg) => write!(f, "invalid argument: {msg}"),
        }
    }
}

impl std::error::Error for ExtractError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for ExtractError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}
