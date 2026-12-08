//! Bounded recursive-descent LaTeX math parser with graceful error recovery.

mod commands;

use crate::ast::{
    DiagnosticSeverity, LimitsMode, MathDiagnostic, MathNode, ParseResult, MAX_MATH_DEPTH,
};
use crate::lexer::{tokenize, Token, TokenKind};

/// Parses a LaTeX mathematical expression into a structured [`MathNode`] AST.
///
/// Never panics on malformed, truncated, unknown, or deeply nested TeX inputs; recoverable issues
/// are recorded in [`ParseResult::diagnostics`].
#[must_use]
pub fn parse_math(input: &str) -> ParseResult {
    let mut diagnostics = Vec::new();
    let trimmed = strip_math_delimiters(input);
    let tokens = tokenize(trimmed, &mut diagnostics);
    let mut parser = Parser {
        input: trimmed,
        tokens: &tokens,
        pos: 0,
        depth: 0,
        diagnostics,
    };
    let ast = parser.parse_sequence(StopAt::Eof);
    ParseResult {
        ast,
        diagnostics: parser.diagnostics,
    }
}

/// Strips optional outer `$ ... $`, `$$ ... $$`, `\[ ... \]`, or `\( ... \)` wrappers.
fn strip_math_delimiters(input: &str) -> &str {
    let s = input.trim();
    if let Some(inner) = s.strip_prefix("$$").and_then(|v| v.strip_suffix("$$")) {
        return inner.trim();
    }
    if s.len() >= 2 && s.starts_with('$') && s.ends_with('$') && !s[1..s.len() - 1].contains('$') {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StopAt {
    Eof,
    RBrace,
    RightCmd,
    MatrixCell,
}

pub(super) struct Parser<'a> {
    pub(super) input: &'a str,
    pub(super) tokens: &'a [Token<'a>],
    pub(super) pos: usize,
    pub(super) depth: usize,
    pub(super) diagnostics: Vec<MathDiagnostic>,
}

impl<'a> Parser<'a> {
    pub(super) fn peek(&self) -> Option<&Token<'a>> {
        self.tokens.get(self.pos)
    }

    pub(super) fn peek_offset(&self) -> usize {
        self.peek().map_or(self.input.len(), |t| t.offset)
    }

    pub(super) fn bump(&mut self) -> Option<&Token<'a>> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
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
                        let body = if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::LBrace))
                        {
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
            let prev_pos = self.pos;
            let node = self.parse_scripted_atom();
            items.push(node);
            if self.pos == prev_pos {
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

        if let MathNode::BigOp { limits, .. } = &mut base {
            while let Some(tok) = self.peek() {
                match tok.kind {
                    TokenKind::Command("limits") => {
                        *limits = LimitsMode::Limits;
                        self.bump();
                    }
                    TokenKind::Command("nolimits") => {
                        *limits = LimitsMode::NoLimits;
                        self.bump();
                    }
                    TokenKind::Command("displaylimits") => {
                        *limits = LimitsMode::DisplayLimits;
                        self.bump();
                    }
                    _ => break,
                }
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
                    let arg = self.parse_atom();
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
                    let arg = self.parse_atom();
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

    pub(super) fn parse_atom(&mut self) -> MathNode {
        let Some(tok) = self.peek().cloned() else {
            return MathNode::Row(Vec::new());
        };

        match tok.kind {
            TokenKind::LBrace => self.parse_braced_group(),
            TokenKind::Number(n) => {
                self.bump();
                MathNode::Number(n.to_owned())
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
        let raw = self.input.get(content_start..content_end).unwrap_or("");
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
