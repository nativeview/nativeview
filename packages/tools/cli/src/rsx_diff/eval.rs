//! Pure evaluator for `rsx!` attribute value spans, limited to the forms that compile as
//! `nve-dioxus` RSX attribute values today: number literals (optionally negated, any suffix) and
//! static string literals. Typed constructors (`Length`, `Rgba`, keyword enums, theme tokens) do
//! not implement `IntoAttributeValue` yet; they arrive with typed `RowPatch` lowering.

use std::fmt;

use super::lexer::{Lex, Tok};
use super::strings::{has_interpolation_braces, unescape_format_braces, unescape_string_literal};

/// A literal RSX attribute value.
#[derive(Debug, Clone, PartialEq)]
pub enum TypedAttrValue {
    /// Static, interpolation-free string (format braces `{{`/`}}` already unescaped):
    /// `AttributeValue::Text`.
    String(String),
    /// Float literal: `AttributeValue::Float`.
    Float(f64),
    /// Integer literal: `AttributeValue::Int`.
    Int(i64),
}

impl fmt::Display for TypedAttrValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String(s) => write!(f, "{s:?}"),
            Self::Float(v) => write!(f, "{v:?}"),
            Self::Int(v) => write!(f, "{v}"),
        }
    }
}

/// Why a value span is not a Tier-1 patchable literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvalError {
    Empty,
    /// Variable, call, path, `bool`, block or any other non-literal expression.
    NotLiteral,
    /// Tokens after a complete literal (`8.0 * 2.0`, `8.0.max(1.0)`).
    TrailingTokens,
    /// Rust has no unary `+`; such a save cannot compile.
    UnaryPlus,
    /// `-` applied to anything but a number literal.
    UnsupportedNegation,
    InvalidNumber,
    /// Float literal that is infinite in `f64` or as the `f32` the store keeps (`1e39`).
    NonFinite,
    /// Integer literal outside `i64` or its explicit suffix range.
    IntOverflow,
    InvalidString,
    /// String literal containing `{expr}` interpolation.
    Interpolated,
}

impl EvalError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "empty value",
            Self::NotLiteral => "not a number or string literal",
            Self::TrailingTokens => "trailing tokens after the literal (arithmetic or method call)",
            Self::UnaryPlus => "Rust has no unary `+`",
            Self::UnsupportedNegation => "unary `-` on a non-number",
            Self::InvalidNumber => "invalid number literal",
            Self::NonFinite => "float literal is not finite in f32",
            Self::IntOverflow => "integer literal out of range",
            Self::InvalidString => "invalid string literal",
            Self::Interpolated => "interpolated `{expr}` string",
        }
    }
}

/// Evaluates the attribute value tokens `lex[start..end]` into a [`TypedAttrValue`].
pub(super) fn evaluate(
    lex: Lex<'_>,
    start: usize,
    end: usize,
) -> Result<TypedAttrValue, EvalError> {
    if start >= end || end > lex.len() {
        return Err(EvalError::Empty);
    }
    let single = end - start == 1;
    match lex.kind(start) {
        Tok::Punct if lex.is_punct(start, b'-') => {
            if end - start == 2 && lex.kind(start + 1) == Tok::Number {
                number(lex.text(start + 1), true)
            } else {
                Err(EvalError::UnsupportedNegation)
            }
        }
        Tok::Punct if lex.is_punct(start, b'+') => Err(EvalError::UnaryPlus),
        Tok::Number | Tok::Str | Tok::RawStr if !single => Err(EvalError::TrailingTokens),
        Tok::Number => number(lex.text(start), false),
        Tok::Str | Tok::RawStr => string(lex.text(start), lex.kind(start) == Tok::RawStr),
        Tok::Ident | Tok::Punct | Tok::OtherLit => Err(EvalError::NotLiteral),
    }
}

fn string(raw: &str, is_raw: bool) -> Result<TypedAttrValue, EvalError> {
    let value = unescape_string_literal(raw, is_raw).map_err(|_| EvalError::InvalidString)?;
    if has_interpolation_braces(&value) {
        return Err(EvalError::Interpolated);
    }
    Ok(TypedAttrValue::String(unescape_format_braces(value)))
}

/// A parsed, sign-less number literal with its type suffix (`""` when absent).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum NumLit<'a> {
    Int { magnitude: u128, suffix: &'a str },
    Float { value: f64, suffix: &'a str },
}

const INT_SUFFIXES: [&str; 12] = [
    "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
];
/// Longest literal body accepted after removing `_` separators.
const MAX_LITERAL_DIGITS: usize = 64;

pub(super) fn parse_number_lit(lit: &str) -> Result<NumLit<'_>, EvalError> {
    if !lit.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return Err(EvalError::NotLiteral);
    }
    let (radix, body) = match lit.get(..2) {
        Some("0x") => (16, &lit[2..]),
        Some("0o") => (8, &lit[2..]),
        Some("0b") => (2, &lit[2..]),
        _ => (10, lit),
    };
    let float_suffix = radix == 10 && (body.ends_with("f32") || body.ends_with("f64"));
    let suffix = if float_suffix {
        &body[body.len() - 3..]
    } else {
        INT_SUFFIXES
            .iter()
            .find(|s| body.ends_with(*s))
            .map_or("", |s| &body[body.len() - s.len()..])
    };
    let mut buf = [0u8; MAX_LITERAL_DIGITS];
    let mut len = 0usize;
    for &b in body.as_bytes()[..body.len() - suffix.len()]
        .iter()
        .filter(|&&b| b != b'_')
    {
        *buf.get_mut(len).ok_or(EvalError::InvalidNumber)? = b;
        len += 1;
    }
    let clean = std::str::from_utf8(&buf[..len]).map_err(|_| EvalError::InvalidNumber)?;
    if clean.is_empty() {
        return Err(EvalError::InvalidNumber);
    }
    if float_suffix || (radix == 10 && clean.contains(['.', 'e', 'E'])) {
        if !suffix.is_empty() && !float_suffix {
            return Err(EvalError::InvalidNumber);
        }
        let value: f64 = clean.parse().map_err(|_| EvalError::InvalidNumber)?;
        return Ok(NumLit::Float { value, suffix });
    }
    if !clean.bytes().all(|b| (b as char).is_digit(radix)) {
        return Err(EvalError::InvalidNumber);
    }
    let magnitude = u128::from_str_radix(clean, radix).map_err(|_| EvalError::IntOverflow)?;
    Ok(NumLit::Int { magnitude, suffix })
}

/// Inclusive value range of an explicit integer suffix (bounded by `i64` storage).
fn suffix_range(suffix: &str) -> (i128, i128) {
    let max = i64::MAX as i128;
    match suffix {
        "i8" => (i8::MIN.into(), i8::MAX.into()),
        "i16" => (i16::MIN.into(), i16::MAX.into()),
        "i32" => (i32::MIN.into(), i32::MAX.into()),
        "u8" => (0, u8::MAX.into()),
        "u16" => (0, u16::MAX.into()),
        "u32" => (0, u32::MAX.into()),
        "u64" | "u128" | "usize" => (0, max),
        _ => (i64::MIN.into(), max),
    }
}

fn number(lit: &str, negative: bool) -> Result<TypedAttrValue, EvalError> {
    match parse_number_lit(lit)? {
        NumLit::Float { value, .. } => {
            let signed = if negative { -value } else { value };
            if signed.is_finite() && (signed as f32).is_finite() {
                Ok(TypedAttrValue::Float(signed))
            } else {
                Err(EvalError::NonFinite)
            }
        }
        NumLit::Int { magnitude, suffix } => {
            let magnitude = i128::try_from(magnitude).map_err(|_| EvalError::IntOverflow)?;
            let value = if negative { -magnitude } else { magnitude };
            let (min, max) = suffix_range(suffix);
            if value < min || value > max {
                return Err(EvalError::IntOverflow);
            }
            i64::try_from(value)
                .map(TypedAttrValue::Int)
                .map_err(|_| EvalError::IntOverflow)
        }
    }
}

/// Literal shape of an evaluated span: string, or number kind (int/float) with its exact suffix.
fn literal_shape(lex: Lex<'_>, end: usize) -> Option<(Tok, bool, &str)> {
    let last = end.checked_sub(1)?;
    match lex.kind(last) {
        Tok::Str | Tok::RawStr => Some((Tok::Str, false, "")),
        Tok::Number => match parse_number_lit(lex.text(last)).ok()? {
            NumLit::Int { suffix, .. } => Some((Tok::Number, false, suffix)),
            NumLit::Float { suffix, .. } => Some((Tok::Number, true, suffix)),
        },
        _ => None,
    }
}

/// Whether two evaluated value spans have the same literal shape, so only the literal value
/// changed: both strings (raw or escaped), or numbers of the same int/float kind and suffix (a
/// unary `-` may come or go). A changed kind or suffix can change the compiled type.
pub(super) fn same_shape(old: Lex<'_>, old_end: usize, new: Lex<'_>, new_end: usize) -> bool {
    let shape = literal_shape(old, old_end);
    shape.is_some() && shape == literal_shape(new, new_end)
}
