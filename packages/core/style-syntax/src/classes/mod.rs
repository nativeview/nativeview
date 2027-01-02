//! Tailwind CSS v4 + Uniwind utility class-list parser with composable variant stacks and exact
//! byte spans.

mod borders;
pub mod calc_rpn;
pub mod color;
mod effects;
mod filter;
pub mod gradient;
mod grid;
mod layout;
pub mod mask;
pub(crate) mod parse_util;
pub mod suggest;
mod text;
mod transform;
mod types;
pub mod utility;
pub mod variant;
mod visual;

use crate::classes::parse_util::MAX_DELIM_DEPTH;
use crate::classes::utility::{UtilityDecl, parse_utility};
use crate::classes::variant::{ParsedVariant, Variant, parse_variant_with_custom};
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

/// Ordered list of parsed utility classes from a whitespace-separated class string.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParsedClassList {
    /// Parsed utility entries in source order.
    pub classes: Vec<ParsedClass>,
}

impl ParsedClassList {
    /// Returns `true` when no utility tokens were parsed.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.classes.is_empty()
    }

    /// Number of parsed utility tokens.
    #[inline]
    pub fn len(&self) -> usize {
        self.classes.len()
    }
}

/// One parsed utility class token with its composable variant prefix stack and exact source spans.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedClass {
    /// Variant prefix stack in source order (for example `[Dark, Breakpoint(Md), Group(Hover)]`).
    pub variants: Vec<ParsedVariant>,
    /// Parsed utility declaration.
    pub utility: UtilityDecl,
    /// Exact byte span of the entire token (including all variant prefixes).
    pub span: ByteSpan,
    /// Exact byte span of the utility portion (after the final variant `:`).
    pub utility_span: ByteSpan,
}

/// Parses a whitespace-separated Tailwind CSS v4 / Uniwind class list into a [`ParsedClassList`].
///
/// Every parsed variant and utility retains exact [`ByteSpan`] offsets into `input`.
pub fn parse_classes(input: &str) -> Result<ParsedClassList, StyleSyntaxError> {
    parse_classes_with_custom_variants(input, &[] as &[(&str, Variant)])
}

/// Parses a whitespace-separated class list, also resolving named custom variants registered via
/// `@custom-variant`.
pub fn parse_classes_with_custom_variants<S: AsRef<str>>(
    input: &str,
    custom_variants: &[(S, Variant)],
) -> Result<ParsedClassList, StyleSyntaxError> {
    let mut classes = Vec::new();
    for (token, start) in iter_whitespace_tokens(input) {
        classes.push(parse_class_token_with_custom_variants(
            token,
            start,
            custom_variants,
        )?);
    }
    Ok(ParsedClassList { classes })
}

/// Parses a single non-whitespace class token located at byte offset `base_offset`.
pub fn parse_class_token(token: &str, base_offset: usize) -> Result<ParsedClass, StyleSyntaxError> {
    parse_class_token_with_custom_variants(token, base_offset, &[] as &[(&str, Variant)])
}

/// Parses a single non-whitespace class token with additional `@custom-variant` definitions.
pub fn parse_class_token_with_custom_variants<S: AsRef<str>>(
    token: &str,
    base_offset: usize,
    custom_variants: &[(S, Variant)],
) -> Result<ParsedClass, StyleSyntaxError> {
    let token_span = ByteSpan::new(base_offset, base_offset.saturating_add(token.len()));
    if token.is_empty() {
        return Err(StyleSyntaxError::new(token_span, "empty utility class token"));
    }

    // Split on top-level `:` outside `[...]` and `(...)`, enforcing strict LIFO delimiter balance,
    // quoted-string awareness inside brackets/parens, and a bounded nesting depth in one pass.
    let mut variants = Vec::new();
    let mut seg_start = 0usize;
    let mut stack = [0u8; MAX_DELIM_DEPTH];
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let bytes = token.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                if i + 1 >= bytes.len() {
                    return Err(StyleSyntaxError::new(
                        token_span,
                        format!("unterminated escape in utility token `{token}`"),
                    ));
                }
                // Advance past the escaped UTF-8 character safely.
                let next_len = token[i + 1..].chars().next().map_or(1, char::len_utf8);
                i += 1 + next_len;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }

        match b {
            b'"' | b'\'' if depth > 0 => {
                quote = Some(b);
            }
            b'[' | b'(' => {
                if depth >= MAX_DELIM_DEPTH {
                    return Err(StyleSyntaxError::new(
                        ByteSpan::new(
                            base_offset.saturating_add(i),
                            base_offset.saturating_add(i + 1),
                        ),
                        format!(
                            "delimiter nesting depth exceeds maximum ({MAX_DELIM_DEPTH}) in `{token}`"
                        ),
                    ));
                }
                stack[depth] = b;
                depth += 1;
            }
            b']' | b')' => {
                let expected_open = if b == b']' { b'[' } else { b'(' };
                if depth == 0 {
                    return Err(StyleSyntaxError::new(
                        ByteSpan::new(
                            base_offset.saturating_add(i),
                            base_offset.saturating_add(i + 1),
                        ),
                        format!("unmatched `{}` in utility class token", b as char),
                    ));
                }
                if stack[depth - 1] != expected_open {
                    let expected_close = if stack[depth - 1] == b'[' { ']' } else { ')' };
                    return Err(StyleSyntaxError::new(
                        ByteSpan::new(
                            base_offset.saturating_add(i),
                            base_offset.saturating_add(i + 1),
                        ),
                        format!(
                            "mismatched `{}` (expected `{expected_close}`) in utility class token",
                            b as char
                        ),
                    ));
                }
                depth -= 1;
            }
            b':' if depth == 0 => {
                let raw_variant = &token[seg_start..i];
                let var_span = ByteSpan::new(
                    base_offset.saturating_add(seg_start),
                    base_offset.saturating_add(i),
                );
                variants.push(parse_variant_with_custom(
                    raw_variant,
                    var_span,
                    custom_variants,
                )?);
                seg_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }

    if let Some(q) = quote {
        return Err(StyleSyntaxError::new(
            token_span,
            format!("unclosed `{}` in utility token `{token}`", q as char),
        ));
    }
    if depth > 0 {
        let opener = stack[depth - 1] as char;
        return Err(StyleSyntaxError::new(
            token_span,
            format!("unclosed `{opener}` in utility token `{token}`"),
        ));
    }

    let raw_utility = &token[seg_start..];
    let utility_span = ByteSpan::new(
        base_offset.saturating_add(seg_start),
        base_offset.saturating_add(token.len()),
    );
    if raw_utility.is_empty() {
        return Err(StyleSyntaxError::new(
            token_span,
            format!("missing utility class after variant prefix in `{token}`"),
        ));
    }

    let utility = parse_utility(raw_utility, utility_span)?;

    Ok(ParsedClass {
        variants,
        utility,
        span: token_span,
        utility_span,
    })
}

/// Iterates over whitespace-separated tokens in `src`, yielding `(slice, byte_start)` with zero
/// heap allocations.
pub fn iter_whitespace_tokens(src: &str) -> impl Iterator<Item = (&str, usize)> {
    let mut pos = 0usize;
    let bytes = src.as_bytes();
    core::iter::from_fn(move || {
        // Skip leading whitespace (ASCII fast path + Unicode fallback).
        while pos < bytes.len() {
            if bytes[pos].is_ascii_whitespace() {
                pos += 1;
            } else if bytes[pos] >= 0x80 {
                let ch = src[pos..].chars().next()?;
                if ch.is_whitespace() {
                    pos += ch.len_utf8();
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        if pos >= bytes.len() {
            return None;
        }
        let start = pos;
        while pos < bytes.len() {
            if bytes[pos].is_ascii_whitespace() {
                break;
            } else if bytes[pos] >= 0x80 {
                let ch = src[pos..].chars().next()?;
                if ch.is_whitespace() {
                    break;
                }
                pos += ch.len_utf8();
            } else {
                pos += 1;
            }
        }
        Some((&src[start..pos], start))
    })
}
