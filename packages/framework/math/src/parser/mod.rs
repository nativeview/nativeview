//! Bounded recursive-descent LaTeX math parser with graceful error recovery.

mod commands;

use crate::ast::{
    DiagnosticSeverity, LimitsMode, MAX_INPUT_BYTES, MAX_MATH_DEPTH, MathDiagnostic, MathNode,
    MathSpace, ParseResult,
};
use crate::lexer::{Token, TokenKind, tokenize};
use crate::symbols::lookup_named_function;

/// Parses a LaTeX mathematical expression into a structured [`MathNode`] AST.
///
/// Never panics on malformed, truncated, unknown, or deeply nested TeX inputs; recoverable issues
/// are recorded in [`ParseResult::diagnostics`].
#[must_use]
pub fn parse_math(input: &str) -> ParseResult {
    let mut diagnostics = Vec::new();
    let trimmed = strip_math_delimiters(input);
    let bounded = truncate_input(trimmed, &mut diagnostics);
    let tokens = tokenize(bounded, &mut diagnostics);
    let mut parser = Parser {
        input: bounded,
        tokens: &tokens,
        pos: 0,
        num_offset: 0,
        depth: 0,
        diagnostics,
    };
    let ast = parser.parse_sequence(StopAt::Eof);
    ParseResult {
        ast,
        diagnostics: parser.diagnostics,
    }
}

/// Truncates `input` on a valid UTF-8 boundary to `MAX_INPUT_BYTES`, recording an error if needed.
fn truncate_input<'a>(input: &'a str, diagnostics: &mut Vec<MathDiagnostic>) -> &'a str {
    if input.len() <= MAX_INPUT_BYTES {
        return input;
    }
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
}

/// Strips optional outer `$ ... $`, `$$ ... $$`, `\[ ... \]`, or `\( ... \)` wrappers.
fn strip_math_delimiters(input: &str) -> &str {
    let s = input.trim();
    if let Some(inner) = s.strip_prefix("$$").and_then(|v| v.strip_suffix("$$")) {
        return inner.trim();
    }
    if s.len() >= 2
        && s.starts_with('$')
        && s.ends_with('$')
        && !is_escaped_at(s.as_bytes(), s.len() - 1)
        && !has_unescaped_dollar(&s[1..s.len() - 1])
    {
        return s[1..s.len() - 1].trim();
    }
    if let Some(inner) = s.strip_prefix("\\[").and_then(|v| v.strip_suffix("\\]")) {
        return inner.trim();
    }
    if let Some(inner) = s.strip_prefix("\\(").and_then(|v| v.strip_suffix("\\)")) {
        return inner.trim();
    }
    s
}

fn is_escaped_at(bytes: &[u8], idx: usize) -> bool {
    let mut backslashes = 0usize;
    let mut j = idx;
    while j > 0 && bytes[j - 1] == b'\\' {
        backslashes += 1;
        j -= 1;
    }
    backslashes % 2 == 1
}

fn has_unescaped_dollar(inner: &str) -> bool {
    let bytes = inner.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'$' && !is_escaped_at(bytes, i) {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StopAt {
    Eof,
    RBrace,
    RBracket,
    RightCmd,
    MatrixCell,
}

pub(super) struct Parser<'a> {
    pub(super) input: &'a str,
    pub(super) tokens: &'a [Token<'a>],
    pub(super) pos: usize,
    pub(super) num_offset: usize,
    pub(super) depth: usize,
    pub(super) diagnostics: Vec<MathDiagnostic>,
}

impl<'a> Parser<'a> {
    pub(super) fn peek(&self) -> Option<&Token<'a>> {
        self.tokens.get(self.pos)
    }

    pub(super) fn peek_offset(&self) -> usize {
        self.peek().map_or(self.input.len(), |t| {
            t.offset.saturating_add(self.num_offset)
        })
    }

    pub(super) fn bump(&mut self) -> Option<&Token<'a>> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        self.num_offset = 0;
        Some(tok)
    }

    pub(super) fn warn(&mut self, offset: usize, message: impl Into<String>) {
        self.diagnostics.push(MathDiagnostic {
            offset,
            severity: DiagnosticSeverity::Warning,
            message: message.into(),
        });
    }

    pub(super) fn err(&mut self, offset: usize, message: impl Into<String>) {
        self.diagnostics.push(MathDiagnostic {
            offset,
            severity: DiagnosticSeverity::Error,
            message: message.into(),
        });
    }

    pub(super) fn enter_depth(&mut self) -> bool {
        if self.depth >= MAX_MATH_DEPTH {
            let offset = self.peek_offset();
            self.err(
                offset,
                format!("expression exceeded maximum nesting depth of {MAX_MATH_DEPTH}"),
            );
            return false;
        }
        self.depth += 1;
        true
    }

    pub(super) fn leave_depth(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn at_stop(&self, stop: StopAt) -> bool {
        let Some(tok) = self.peek() else {
            return true;
        };
        match stop {
            StopAt::Eof => false,
            StopAt::RBrace => matches!(tok.kind, TokenKind::RBrace),
            StopAt::RBracket => matches!(tok.kind, TokenKind::RBracket | TokenKind::RBrace),
            StopAt::RightCmd => matches!(tok.kind, TokenKind::Command("right")),
            StopAt::MatrixCell => matches!(
                tok.kind,
                TokenKind::Ampersand
                    | TokenKind::Command("\\")
                    | TokenKind::Command("cr")
                    | TokenKind::Command("end")
            ),
        }
    }

    pub(super) fn parse_sequence(&mut self, stop: StopAt) -> MathNode {
        if !self.enter_depth() {
            self.skip_to_stop(stop);
            return MathNode::Row(Vec::new());
        }

        let mut items = Vec::new();
        while !self.at_stop(stop) {
            if let Some(tok) = self.peek() {
                match tok.kind {
                    TokenKind::RBrace if stop != StopAt::RBrace => {
                        let off = tok.offset;
                        self.bump();
                        self.warn(off, "unexpected closing brace `}`");
                        continue;
                    }
                    TokenKind::Command("right") if stop != StopAt::RightCmd => {
                        let off = tok.offset;
                        self.bump();
                        let _ = self.parse_delimiter_token();
                        self.warn(off, "unmatched `\\right` delimiter");
                        continue;
                    }
                    TokenKind::Command("color") => {
                        let color_off = tok.offset;
                        self.bump();
                        let raw_color = self.read_raw_brace_arg().unwrap_or_default();
                        let body =
                            if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::LBrace)) {
                                self.parse_atom()
                            } else {
                                self.parse_sequence(stop)
                            };
                        items.push(self.wrap_color(color_off, raw_color, body));
                        continue;
                    }
                    _ => {}
                }
            }
            let prev_pos = (self.pos, self.num_offset);
            let node = self.parse_scripted_atom();
            items.push(node);
            if (self.pos, self.num_offset) == prev_pos {
                self.bump();
            }
        }

        self.leave_depth();
        simplify_row(items)
    }

    fn skip_to_stop(&mut self, stop: StopAt) {
        let mut brace_level = 0usize;
        while let Some(tok) = self.peek() {
            if brace_level == 0 && self.at_stop(stop) {
                break;
            }
            match tok.kind {
                TokenKind::LBrace => brace_level += 1,
                TokenKind::RBrace => brace_level = brace_level.saturating_sub(1),
                _ => {}
            }
            self.bump();
        }
    }

    pub(super) fn parse_scripted_atom(&mut self) -> MathNode {
        let mut base = self.parse_atom();

        while let Some(tok) = self.peek() {
            let new_mode = match tok.kind {
                TokenKind::Command("limits") => Some(LimitsMode::Limits),
                TokenKind::Command("nolimits") => Some(LimitsMode::NoLimits),
                TokenKind::Command("displaylimits") => Some(LimitsMode::DisplayLimits),
                _ => None,
            };
            let Some(mode) = new_mode else {
                break;
            };
            self.bump();
            match &mut base {
                MathNode::BigOp { limits, .. } => {
                    *limits = mode;
                }
                MathNode::Text(sym) => {
                    let symbol = std::mem::take(sym);
                    let name = lookup_named_function(&symbol).unwrap_or("");
                    base = MathNode::BigOp {
                        symbol,
                        name,
                        lower: None,
                        upper: None,
                        limits: mode,
                    };
                }
                _ => {}
            }
        }

        let mut sup: Option<MathNode> = None;
        let mut sub: Option<MathNode> = None;
        let mut primes = 0usize;

        loop {
            match self.peek().map(|t| &t.kind) {
                Some(TokenKind::Prime) => {
                    self.bump();
                    primes += 1;
                }
                Some(TokenKind::Caret) => {
                    let off = self.peek_offset();
                    self.bump();
                    let arg = self.parse_single_arg();
                    if sup.is_some() {
                        self.warn(off, "duplicate superscript `^` on same base");
                        if let Some(existing) = sup.take() {
                            sup = Some(MathNode::Row(vec![existing, arg]));
                        }
                    } else {
                        sup = Some(arg);
                    }
                }
                Some(TokenKind::Underscore) => {
                    let off = self.peek_offset();
                    self.bump();
                    let arg = self.parse_single_arg();
                    if sub.is_some() {
                        self.warn(off, "duplicate subscript `_` on same base");
                        if let Some(existing) = sub.take() {
                            sub = Some(MathNode::Row(vec![existing, arg]));
                        }
                    } else {
                        sub = Some(arg);
                    }
                }
                _ => break,
            }
        }

        if primes > 0 {
            let prime_node = MathNode::Operator("′".repeat(primes));
            sup = Some(match sup {
                Some(existing) => MathNode::Row(vec![prime_node, existing]),
                None => prime_node,
            });
        }

        if sup.is_none() && sub.is_none() {
            return base;
        }

        if let MathNode::BigOp {
            symbol,
            name,
            lower,
            upper,
            limits,
        } = base
        {
            return MathNode::BigOp {
                symbol,
                name,
                lower: sub.map(Box::new).or(lower),
                upper: sup.map(Box::new).or(upper),
                limits,
            };
        }

        MathNode::Script {
            base: Box::new(base),
            sup: sup.map(Box::new),
            sub: sub.map(Box::new),
        }
    }

    /// Parses a single TeX macro or script argument (`\frac12`, `\binom52`, `x^10`, `x_12`).
    ///
    /// When the next token is an unbraced multi-digit numeric literal, consumes only its next
    /// single ASCII digit/character, matching TeX's single-token argument rule.
    pub(super) fn parse_single_arg(&mut self) -> MathNode {
        if let Some(Token {
            kind: TokenKind::Number(n),
            ..
        }) = self.peek().cloned()
        {
            let start = self.num_offset;
            if start < n.len() {
                let single = &n[start..start + 1];
                self.num_offset = start + 1;
                if self.num_offset >= n.len() {
                    self.bump();
                }
                return if single == "." {
                    MathNode::Operator(".".to_owned())
                } else {
                    MathNode::Number(single.to_owned())
                };
            }
        }
        self.parse_atom()
    }

    pub(super) fn parse_atom(&mut self) -> MathNode {
        let Some(tok) = self.peek().cloned() else {
            return MathNode::Row(Vec::new());
        };

        match tok.kind {
            TokenKind::LBrace => self.parse_braced_group(),
            TokenKind::Number(n) => {
                let rem = n.get(self.num_offset..).unwrap_or(n);
                self.bump();
                MathNode::Number(rem.to_owned())
            }
            TokenKind::Letter(ch) => {
                self.bump();
                let mut s = String::with_capacity(ch.len_utf8());
                s.push(ch);
                MathNode::Ident(s)
            }
            TokenKind::Char('-') => {
                self.bump();
                MathNode::Operator("−".to_owned())
            }
            TokenKind::Char('~') => {
                self.bump();
                MathNode::Space(MathSpace::Normal)
            }
            TokenKind::Char(ch) => {
                self.bump();
                let mut s = String::with_capacity(ch.len_utf8());
                s.push(ch);
                MathNode::Operator(s)
            }
            TokenKind::LBracket => {
                self.bump();
                MathNode::Operator("[".to_owned())
            }
            TokenKind::RBracket => {
                self.bump();
                MathNode::Operator("]".to_owned())
            }
            TokenKind::Ampersand => {
                self.bump();
                MathNode::Operator("&".to_owned())
            }
            TokenKind::Prime => {
                self.bump();
                MathNode::Operator("′".to_owned())
            }
            TokenKind::Caret | TokenKind::Underscore => MathNode::Row(Vec::new()),
            TokenKind::RBrace => {
                self.warn(tok.offset, "expected expression before `}`");
                MathNode::Row(Vec::new())
            }
            TokenKind::Command(cmd) => {
                self.bump();
                self.parse_command(cmd, tok.offset)
            }
        }
    }

    fn parse_braced_group(&mut self) -> MathNode {
        let open_off = self.peek_offset();
        self.bump();
        let body = self.parse_sequence(StopAt::RBrace);
        if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::RBrace)) {
            self.bump();
        } else {
            self.warn(open_off, "unclosed `{` group");
        }
        body
    }

    pub(super) fn read_raw_brace_arg(&mut self) -> Option<String> {
        let open = self.peek()?.clone();
        if !matches!(open.kind, TokenKind::LBrace) {
            return None;
        }
        self.bump();
        let content_start = open.end;
        let mut depth = 1usize;
        let mut content_end = self.input.len();
        while let Some(tok) = self.peek().cloned() {
            match tok.kind {
                TokenKind::LBrace => {
                    depth += 1;
                    self.bump();
                }
                TokenKind::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        content_end = tok.offset;
                        self.bump();
                        break;
                    }
                    self.bump();
                }
                _ => {
                    self.bump();
                }
            }
        }
        if depth > 0 {
            self.warn(open.offset, "unclosed `{` in text argument");
        }
        let clamped_end = content_end.min(self.input.len());
        let raw = self.input.get(content_start..clamped_end).unwrap_or("");
        Some(unescape_text_arg(raw))
    }
}

pub(super) fn simplify_row(mut items: Vec<MathNode>) -> MathNode {
    if items.len() == 1
        && let Some(only) = items.pop()
    {
        return only;
    }
    MathNode::Row(items)
}

fn unescape_text_arg(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(ch);
        }
    }
    out
}
