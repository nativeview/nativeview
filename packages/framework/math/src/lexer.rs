//! Bounded LaTeX math tokenizer.

use crate::ast::{DiagnosticSeverity, MAX_INPUT_BYTES, MAX_TOKENS, MathDiagnostic};

/// Token emitted by the LaTeX math lexer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TokenKind<'a> {
    /// Control sequence without leading backslash (`\frac` -> `"frac"`, `\,` -> `","`, `\\` -> `"\\"`).
    Command(&'a str),
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `[`
    LBracket,
    /// `]`
    RBracket,
    /// `^`
    Caret,
    /// `_`
    Underscore,
    /// `&`
    Ampersand,
    /// `'` (prime shorthand)
    Prime,
    /// Contiguous numeric literal (`42`, `3.14`).
    Number(&'a str),
    /// Single alphabetic letter (in TeX math mode, `ab` is `a` followed by `b`).
    Letter(char),
    /// Single operator, delimiter, or punctuation character.
    Char(char),
}

/// Positioned lexer token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token<'a> {
    pub(crate) kind: TokenKind<'a>,
    pub(crate) offset: usize,
    pub(crate) end: usize,
}

/// Tokenizes a LaTeX math input slice under strict byte and token limits.
pub(crate) fn tokenize<'a>(
    input: &'a str,
    diagnostics: &mut Vec<MathDiagnostic>,
) -> Vec<Token<'a>> {
    let slice = if input.len() > MAX_INPUT_BYTES {
        diagnostics.push(MathDiagnostic {
            offset: MAX_INPUT_BYTES,
            severity: DiagnosticSeverity::Error,
            message: format!(
                "input exceeded maximum length of {MAX_INPUT_BYTES} bytes and was truncated"
            ),
        });
        let mut end = MAX_INPUT_BYTES;
        while end > 0 && !input.is_char_boundary(end) {
            end -= 1;
        }
        &input[..end]
    } else {
        input
    };

    let bytes = slice.as_bytes();
    let mut tokens = Vec::with_capacity((slice.len() / 2).min(256));
    let mut i = 0;

    while i < bytes.len() {
        if tokens.len() >= MAX_TOKENS {
            diagnostics.push(MathDiagnostic {
                offset: i,
                severity: DiagnosticSeverity::Error,
                message: format!("input exceeded maximum token limit of {MAX_TOKENS}"),
            });
            break;
        }

        let b = bytes[i];
        // Skip whitespace and TeX comments (`% ... \n`).
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'%' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        let start = i;
        match b {
            b'{' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::LBrace,
                    offset: start,
                    end: i,
                });
            }
            b'}' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::RBrace,
                    offset: start,
                    end: i,
                });
            }
            b'[' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::LBracket,
                    offset: start,
                    end: i,
                });
            }
            b']' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::RBracket,
                    offset: start,
                    end: i,
                });
            }
            b'^' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Caret,
                    offset: start,
                    end: i,
                });
            }
            b'_' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Underscore,
                    offset: start,
                    end: i,
                });
            }
            b'&' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Ampersand,
                    offset: start,
                    end: i,
                });
            }
            b'\'' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Prime,
                    offset: start,
                    end: i,
                });
            }
            b'\\' => {
                i += 1;
                if i >= bytes.len() {
                    diagnostics.push(MathDiagnostic {
                        offset: start,
                        severity: DiagnosticSeverity::Warning,
                        message: "trailing backslash at end of input".to_owned(),
                    });
                    break;
                }
                let cmd_start = i;
                if bytes[i].is_ascii_alphabetic() {
                    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    // Optional star suffix (e.g. `\operatorname*`, `\begin{align*}` handled via braces)
                    tokens.push(Token {
                        kind: TokenKind::Command(&slice[cmd_start..i]),
                        offset: start,
                        end: i,
                    });
                } else {
                    // Single non-ASCII or punctuation control symbol (`\,`, `\{`, `\\`, `\ `, `\|`, etc.)
                    let Some(ch) = slice[cmd_start..].chars().next() else {
                        break;
                    };
                    i += ch.len_utf8();
                    tokens.push(Token {
                        kind: TokenKind::Command(&slice[cmd_start..i]),
                        offset: start,
                        end: i,
                    });
                }
            }
            b'0'..=b'9' => {
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                    i += 1;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                tokens.push(Token {
                    kind: TokenKind::Number(&slice[start..i]),
                    offset: start,
                    end: i,
                });
            }
            _ => {
                let Some(ch) = slice[start..].chars().next() else {
                    break;
                };
                i += ch.len_utf8();
                let kind = if ch.is_alphabetic() {
                    TokenKind::Letter(ch)
                } else {
                    TokenKind::Char(ch)
                };
                tokens.push(Token {
                    kind,
                    offset: start,
                    end: i,
                });
            }
        }
    }

    tokens
}
