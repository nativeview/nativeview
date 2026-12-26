//! Structured query tokenizer and canonical serializer supporting `key:value`, `-key:value`,
//! `key:"quoted phrase"`, escaped quotes, and free-text terms.

/// One parsed filter token: either a facet (`key:value` / `-key:value`) or a free-text term
/// (`key: None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterToken {
    /// Optional facet key (`None` for free-text terms).
    pub key: Option<String>,
    /// Unquoted facet value or free-text term.
    pub value: String,
    /// Whether this token is negated (`-key:value` or `-term`).
    pub negated: bool,
}

impl FilterToken {
    /// Creates a positive `key:value` facet token.
    #[must_use]
    pub fn facet(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: Some(key.into()),
            value: value.into(),
            negated: false,
        }
    }

    /// Creates a negated `-key:value` facet token.
    #[must_use]
    pub fn negated_facet(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: Some(key.into()),
            value: value.into(),
            negated: true,
        }
    }

    /// Creates a free-text search term token (`key: None`).
    #[must_use]
    pub fn text(value: impl Into<String>) -> Self {
        Self {
            key: None,
            value: value.into(),
            negated: false,
        }
    }

    /// Returns `true` when this token has no facet key.
    #[inline]
    pub const fn is_free_text(&self) -> bool {
        self.key.is_none()
    }

    /// Formats this single token in canonical query syntax.
    pub fn display_label(&self) -> String {
        serialize_token(self)
    }
}

/// Named quick-filter preset rendered as a pill in [`super::FilterBar`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterPreset {
    /// Stable preset identifier.
    pub id: String,
    /// Human-readable pill label.
    pub label: String,
    /// Query string parsed when this preset is activated.
    pub query: String,
}

impl FilterPreset {
    /// Creates a [`FilterPreset`] with an identifier, display label, and query string.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        query: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            query: query.into(),
        }
    }
}

/// Parses a structured query string supporting `key:value`, `-key:value`,
/// `key:"quoted phrase"`, escaped quotes (`\"`, `\\`), and free-text terms.
pub fn parse_filter_query(input: &str) -> Vec<FilterToken> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();

    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            let _ = chars.next();
            continue;
        }

        let mut negated = false;
        if ch == '-' {
            let _ = chars.next();
            match chars.peek() {
                None => {
                    tokens.push(FilterToken::text("-"));
                    break;
                }
                Some(&next) if next.is_whitespace() => {
                    tokens.push(FilterToken::text("-"));
                    continue;
                }
                Some(_) => {
                    negated = true;
                }
            }
        }

        if matches!(chars.peek(), Some('"' | '\'')) {
            let Some(quote) = chars.next() else {
                break;
            };
            let val = read_quoted(&mut chars, quote);
            if !val.is_empty() {
                tokens.push(FilterToken {
                    key: None,
                    value: val,
                    negated,
                });
            }
            continue;
        }

        let mut head = String::new();
        let mut saw_colon = false;
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                break;
            }
            if c == ':' && !head.is_empty() {
                let _ = chars.next();
                saw_colon = true;
                break;
            }
            head.push(c);
            let _ = chars.next();
        }

        if !saw_colon {
            if !head.is_empty() {
                tokens.push(FilterToken {
                    key: None,
                    value: head,
                    negated,
                });
            }
            continue;
        }

        match chars.peek().copied() {
            Some(q @ ('"' | '\'')) => {
                let _ = chars.next();
                let val = read_quoted(&mut chars, q);
                tokens.push(FilterToken {
                    key: Some(head),
                    value: val,
                    negated,
                });
            }
            Some(c) if !c.is_whitespace() => {
                let mut val = String::new();
                while let Some(&vc) = chars.peek() {
                    if vc.is_whitespace() {
                        break;
                    }
                    if vc == '\\' {
                        let _ = chars.next();
                        if let Some(escaped) = chars.next() {
                            val.push(escaped);
                        } else {
                            val.push('\\');
                        }
                    } else {
                        val.push(vc);
                        let _ = chars.next();
                    }
                }
                tokens.push(FilterToken {
                    key: Some(head),
                    value: val,
                    negated,
                });
            }
            _ => {
                head.push(':');
                tokens.push(FilterToken {
                    key: None,
                    value: head,
                    negated,
                });
            }
        }
    }

    tokens
}

fn read_quoted(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, quote: char) -> String {
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(escaped) = chars.next() {
                out.push(escaped);
            } else {
                out.push('\\');
            }
        } else if c == quote {
            break;
        } else {
            out.push(c);
        }
    }
    out
}

fn format_value(val: &str, force_quote_if_empty: bool) -> String {
    let needs_quotes = (force_quote_if_empty && val.is_empty())
        || val
            .chars()
            .any(|c| c.is_whitespace() || c == '"' || c == '\'' || c == '\\');
    if !needs_quotes {
        return val.to_owned();
    }
    let mut out = String::with_capacity(val.len() + 2);
    out.push('"');
    for c in val.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn serialize_token(token: &FilterToken) -> String {
    let mut out = String::new();
    if token.negated {
        out.push('-');
    }
    if let Some(key) = &token.key {
        out.push_str(key);
        out.push(':');
        out.push_str(&format_value(&token.value, true));
    } else {
        out.push_str(&format_value(&token.value, false));
    }
    out
}

/// Serializes a slice of [`FilterToken`]s back into a canonical query string that round-trips
/// cleanly through [`parse_filter_query`].
pub fn serialize_filter_query(tokens: &[FilterToken]) -> String {
    tokens
        .iter()
        .map(serialize_token)
        .collect::<Vec<String>>()
        .join(" ")
}
