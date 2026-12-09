//! Tailwind CSS v4 + Uniwind utility class-list parser with composable variant stacks and exact
//! byte spans.

pub mod color;
mod effects;
mod layout;
mod motion;
pub mod suggest;
mod types;
pub mod utility;
pub mod variant;
mod visual;

use crate::classes::utility::{UtilityDecl, parse_utility};
use crate::classes::variant::{ParsedVariant, parse_variant};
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
    let mut classes = Vec::new();
    for (token, start) in iter_whitespace_tokens(input) {
        classes.push(parse_class_token(token, start)?);
    }
    Ok(ParsedClassList { classes })
}

/// Parses a single non-whitespace class token located at byte offset `base_offset`.
pub fn parse_class_token(token: &str, base_offset: usize) -> Result<ParsedClass, StyleSyntaxError> {
    let token_span = ByteSpan::new(base_offset, base_offset + token.len());
    if token.is_empty() {
        return Err(StyleSyntaxError::new(token_span, "empty utility class token"));
    }

    // Split on top-level `:` outside `[...]` and `(...)`, validating delimiter balance in one pass.
    let mut variants = Vec::new();
    let mut seg_start = 0usize;
    let mut bracket_depth = 0usize;
    let mut paren_depth = 0usize;
    let bytes = token.as_bytes();

    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'[' => bracket_depth += 1,
            b']' => {
                if bracket_depth == 0 {
                    return Err(StyleSyntaxError::new(
                        ByteSpan::new(base_offset + i, base_offset + i + 1),
                        "unmatched `]` in utility class token",
                    ));
                }
                bracket_depth -= 1;
            }
            b'(' => paren_depth += 1,
            b')' => {
                if paren_depth == 0 {
                    return Err(StyleSyntaxError::new(
                        ByteSpan::new(base_offset + i, base_offset + i + 1),
                        "unmatched `)` in utility class token",
                    ));
                }
                paren_depth -= 1;
            }
            b':' if bracket_depth == 0 && paren_depth == 0 => {
                let raw_variant = &token[seg_start..i];
                let var_span = ByteSpan::new(base_offset + seg_start, base_offset + i);
                variants.push(parse_variant(raw_variant, var_span)?);
                seg_start = i + 1;
            }
            _ => {}
        }
    }

    if bracket_depth > 0 {
        return Err(StyleSyntaxError::new(
            token_span,
            format!("unclosed `[` in utility token `{token}`"),
        ));
    }
    if paren_depth > 0 {
        return Err(StyleSyntaxError::new(
            token_span,
            format!("unclosed `(` in utility token `{token}`"),
        ));
    }

    let raw_utility = &token[seg_start..];
    let utility_span = ByteSpan::new(base_offset + seg_start, base_offset + token.len());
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
