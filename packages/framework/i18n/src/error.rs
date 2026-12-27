//! Error types for `nativeview-i18n`.

use std::fmt;

use crate::locale::LocaleId;

/// Diagnostic record emitted when a translation key cannot be found in a catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingKeyDiagnostic {
    /// Requested translation key.
    pub key: String,
    /// Active locale requested by the caller.
    pub requested_locale: LocaleId,
    /// Ordered locale fallback chain that was searched.
    pub tried_locales: Vec<LocaleId>,
}

impl fmt::Display for MissingKeyDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "missing translation key '{}' for locale '{}' (tried: ",
            self.key, self.requested_locale
        )?;
        for (idx, loc) in self.tried_locales.iter().enumerate() {
            if idx > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{loc}")?;
        }
        f.write_str(")")
    }
}

/// Errors returned by BCP-47 parsing, plural operand parsing, ICU MessageFormat,
/// calendar validation, and catalog resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum I18nError {
    /// Malformed BCP-47 locale identifier.
    InvalidLocale {
        /// Original locale tag string that failed parsing.
        input: String,
        /// Human-readable validation failure reason.
        reason: &'static str,
    },
    /// Malformed decimal or non-finite numeric input.
    InvalidNumber {
        /// Raw numeric string that could not be parsed.
        input: String,
    },
    /// Invalid Gregorian calendar date (month/day out of range).
    InvalidDate {
        /// Proleptic Gregorian year.
        year: i32,
        /// Month number (`1..=12`).
        month: u8,
        /// Day of month (`1..=31`).
        day: u8,
    },
    /// Invalid wall-clock time (hour/minute/second out of range).
    InvalidTime {
        /// Hour of day (`0..=23`).
        hour: u8,
        /// Minute of hour (`0..=59`).
        minute: u8,
        /// Second of minute (`0..=59`).
        second: u8,
    },
    /// Unknown or malformed IANA timezone identifier or UTC offset string.
    InvalidTimeZone {
        /// Raw timezone string that failed validation or resolution.
        input: String,
    },
    /// Ambiguous local wall time during a fall-back DST fold when `Disambiguation::Reject` is used.
    AmbiguousLocalTime {
        /// IANA timezone identifier or offset string.
        time_zone: String,
        /// Earlier UTC offset in seconds (typically DST).
        earlier_offset_seconds: i32,
        /// Later UTC offset in seconds (typically standard time).
        later_offset_seconds: i32,
    },
    /// Nonexistent local wall time inside a spring-forward DST gap when `Disambiguation::Reject` is used.
    NonexistentLocalTime {
        /// IANA timezone identifier or offset string.
        time_zone: String,
        /// Offset in seconds before the gap.
        before_offset_seconds: i32,
        /// Offset in seconds after the gap.
        after_offset_seconds: i32,
    },
    /// Malformed localized calendar date string.
    InvalidDateInput {
        /// Raw date string that could not be parsed.
        input: String,
    },
    /// Malformed localized currency amount or unrecognized currency symbol/code.
    InvalidCurrencyInput {
        /// Raw currency string that could not be parsed.
        input: String,
    },
    /// Unclosed `{` in an ICU MessageFormat template.
    UnmatchedOpenBrace {
        /// Byte offset of the unclosed `{`.
        offset: usize,
    },
    /// Stray `}` without a matching `{` in an ICU MessageFormat template.
    UnmatchedCloseBrace {
        /// Byte offset of the stray `}`.
        offset: usize,
    },
    /// Unclosed apostrophe-quoted literal span (`'{...`) in an ICU template.
    UnterminatedQuote {
        /// Byte offset where the quoted span began.
        offset: usize,
    },
    /// Missing or invalid argument identifier inside `{...}`.
    EmptyArgumentName {
        /// Byte offset of the empty or invalid argument name.
        offset: usize,
    },
    /// Unsupported argument format type (expected `plural`, `selectordinal`, `select`, or `number`).
    InvalidArgumentType {
        /// Unrecognized argument type token.
        arg_type: String,
        /// Byte offset of the unsupported type token.
        offset: usize,
    },
    /// Invalid plural/selectordinal selector keyword or `=N` literal.
    InvalidPluralSelector {
        /// Unrecognized selector token.
        selector: String,
        /// Byte offset of the invalid selector.
        offset: usize,
    },
    /// Duplicate branch selector inside a single `plural`, `selectordinal`, or `select` block.
    DuplicateSelector {
        /// Repeated selector key.
        selector: String,
        /// Byte offset of the duplicate branch.
        offset: usize,
    },
    /// Invalid `offset:N` clause inside a plural block.
    InvalidOffset {
        /// Byte offset of the malformed offset clause.
        offset: usize,
    },
    /// A `plural`, `selectordinal`, or `select` block is missing its mandatory `other` branch.
    MissingOtherBranch {
        /// Name of the argument whose block omitted `other`.
        arg: String,
        /// Byte offset of the block.
        offset: usize,
    },
    /// Expected a specific syntax token while parsing an ICU template.
    ExpectedToken {
        /// Description of the expected token.
        expected: &'static str,
        /// Byte offset where the token was expected.
        offset: usize,
    },
    /// ICU template exceeded the strict maximum recursion depth.
    MaxDepthExceeded {
        /// Configured maximum nesting depth limit.
        max_depth: usize,
        /// Byte offset where the limit was exceeded.
        offset: usize,
    },
    /// Required message argument was not provided when formatting.
    MissingArgument {
        /// Name of the missing argument.
        name: String,
    },
    /// Message argument had an incompatible type (e.g. non-numeric value for `plural`).
    InvalidArgumentValue {
        /// Name of the argument with an incompatible value.
        name: String,
        /// Description of the expected value type.
        expected: &'static str,
    },
    /// Translation key was not found in the catalog across the locale fallback chain.
    MissingKey(Box<MissingKeyDiagnostic>),
}

impl fmt::Display for I18nError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLocale { input, reason } => {
                write!(f, "invalid BCP-47 locale '{input}': {reason}")
            }
            Self::InvalidNumber { input } => write!(f, "invalid numeric value '{input}'"),
            Self::InvalidDate { year, month, day } => {
                write!(f, "invalid calendar date {year:04}-{month:02}-{day:02}")
            }
            Self::InvalidTime {
                hour,
                minute,
                second,
            } => {
                write!(f, "invalid wall-clock time {hour:02}:{minute:02}:{second:02}")
            }
            Self::InvalidTimeZone { input } => write!(f, "invalid time zone '{input}'"),
            Self::AmbiguousLocalTime {
                time_zone,
                earlier_offset_seconds,
                later_offset_seconds,
            } => write!(
                f,
                "ambiguous local time in '{time_zone}' (offsets {earlier_offset_seconds}s / {later_offset_seconds}s)"
            ),
            Self::NonexistentLocalTime {
                time_zone,
                before_offset_seconds,
                after_offset_seconds,
            } => write!(
                f,
                "nonexistent local time in '{time_zone}' (spring-forward gap {before_offset_seconds}s -> {after_offset_seconds}s)"
            ),
            Self::InvalidDateInput { input } => write!(f, "invalid date input '{input}'"),
            Self::InvalidCurrencyInput { input } => write!(f, "invalid currency input '{input}'"),
            Self::UnmatchedOpenBrace { offset } => {
                write!(f, "unmatched '{{' at byte offset {offset}")
            }
            Self::UnmatchedCloseBrace { offset } => {
                write!(f, "unmatched '}}' at byte offset {offset}")
            }
            Self::UnterminatedQuote { offset } => {
                write!(f, "unterminated quoted literal starting at byte offset {offset}")
            }
            Self::EmptyArgumentName { offset } => {
                write!(f, "empty or invalid argument name at byte offset {offset}")
            }
            Self::InvalidArgumentType { arg_type, offset } => {
                write!(f, "unsupported argument type '{arg_type}' at byte offset {offset}")
            }
            Self::InvalidPluralSelector { selector, offset } => {
                write!(f, "invalid plural selector '{selector}' at byte offset {offset}")
            }
            Self::DuplicateSelector { selector, offset } => {
                write!(f, "duplicate selector '{selector}' at byte offset {offset}")
            }
            Self::InvalidOffset { offset } => {
                write!(f, "invalid plural offset at byte offset {offset}")
            }
            Self::MissingOtherBranch { arg, offset } => {
                write!(f, "missing required 'other' branch for argument '{arg}' at byte offset {offset}")
            }
            Self::ExpectedToken { expected, offset } => {
                write!(f, "expected {expected} at byte offset {offset}")
            }
            Self::MaxDepthExceeded { max_depth, offset } => {
                write!(f, "message nesting exceeded max depth {max_depth} at byte offset {offset}")
            }
            Self::MissingArgument { name } => write!(f, "missing message argument '{name}'"),
            Self::InvalidArgumentValue { name, expected } => {
                write!(f, "argument '{name}' requires {expected}")
            }
            Self::MissingKey(diag) => fmt::Display::fmt(diag, f),
        }
    }
}

impl std::error::Error for I18nError {}
