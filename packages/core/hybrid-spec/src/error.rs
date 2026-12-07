//! Error type for Hybrid FFI specification parsing, validation, and Rust emission.
//!
//! Preserves exact [`proc_macro2::Span`] locations for proc-macro diagnostics (`parse_hybrid_mod`)
//! alongside 1-based `(line, col)` locations for CLI / file frontends (`parse_hybrid_rust_spec`).

use std::fmt;

use proc_macro2::Span;

/// Error returned while parsing, validating, or emitting a Hybrid FFI specification.
#[derive(Debug, Clone)]
pub enum SpecError {
    /// Lexical or syntactic error with 1-based `(line, col)` and optional `proc_macro2::Span`.
    Parse {
        /// 1-based source line number.
        line: usize,
        /// 1-based source column number.
        col: usize,
        /// Optional `proc_macro2::Span` for proc-macro compiler diagnostics.
        span: Option<Span>,
        /// Human-readable parse error description.
        message: String,
    },
    /// Semantic or validation error with optional `proc_macro2::Span`.
    Validation {
        /// Optional `proc_macro2::Span` for proc-macro compiler diagnostics.
        span: Option<Span>,
        /// Human-readable validation error description.
        message: String,
    },
    /// Filesystem I/O error reading a hybrid spec `.rs` file.
    Io {
        /// Path that failed to be read.
        path: String,
        /// Underlying OS I/O error message.
        message: String,
    },
}

impl SpecError {
    /// Constructs a parse error with a 1-based `(line, col)` location and no span.
    pub fn parse(line: usize, col: usize, message: impl Into<String>) -> Self {
        Self::Parse {
            line,
            col,
            span: None,
            message: message.into(),
        }
    }

    /// Constructs a parse error anchored to `span` (recording both `span` and 1-based `(line, col)`).
    pub fn parse_at(span: Span, message: impl Into<String>) -> Self {
        let start = span.start();
        Self::Parse {
            line: start.line,
            col: start.column + 1,
            span: Some(span),
            message: message.into(),
        }
    }

    /// Constructs a semantic/validation error without a span.
    pub fn validation(message: impl Into<String>) -> Self {
        Self::Validation {
            span: None,
            message: message.into(),
        }
    }

    /// Constructs a semantic/validation error anchored to `span`.
    pub fn validation_at(span: Span, message: impl Into<String>) -> Self {
        Self::Validation {
            span: Some(span),
            message: message.into(),
        }
    }

    /// Constructs an I/O error for `path`.
    pub fn io(path: impl Into<String>, err: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            message: err.to_string(),
        }
    }

    /// Attaches `fallback` as the error span if this error does not already carry one.
    #[must_use]
    pub fn with_fallback_span(self, fallback: Span) -> Self {
        match self {
            Self::Parse {
                line,
                col,
                span: None,
                message,
            } => Self::Parse {
                line,
                col,
                span: Some(fallback),
                message,
            },
            Self::Validation {
                span: None,
                message,
            } => Self::Validation {
                span: Some(fallback),
                message,
            },
            other => other,
        }
    }

    /// Returns the attached `proc_macro2::Span`, if any.
    #[inline]
    pub fn span(&self) -> Option<Span> {
        match self {
            Self::Parse { span, .. } | Self::Validation { span, .. } => *span,
            Self::Io { .. } => None,
        }
    }

    /// Returns the raw diagnostic message without location prefix (ideal for `syn::Error::new`).
    #[inline]
    pub fn message(&self) -> &str {
        match self {
            Self::Parse { message, .. }
            | Self::Validation { message, .. }
            | Self::Io { message, .. } => message,
        }
    }
}

impl PartialEq for SpecError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Parse {
                    line: l1,
                    col: c1,
                    message: m1,
                    ..
                },
                Self::Parse {
                    line: l2,
                    col: c2,
                    message: m2,
                    ..
                },
            ) => l1 == l2 && c1 == c2 && m1 == m2,
            (
                Self::Validation { message: m1, .. },
                Self::Validation { message: m2, .. },
            ) => m1 == m2,
            (
                Self::Io {
                    path: p1,
                    message: m1,
                },
                Self::Io {
                    path: p2,
                    message: m2,
                },
            ) => p1 == p2 && m1 == m2,
            _ => false,
        }
    }
}

impl Eq for SpecError {}

impl fmt::Display for SpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse {
                line, col, message, ..
            } => write!(f, "spec parse error at {line}:{col}: {message}"),
            Self::Validation { message, .. } => write!(f, "spec validation error: {message}"),
            Self::Io { path, message } => write!(f, "I/O error for '{path}': {message}"),
        }
    }
}

impl std::error::Error for SpecError {}
