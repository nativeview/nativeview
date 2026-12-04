//! Control-flow (`if` / `if let` / `else`, `match`, `for ... key ...`) parsing methods on
//! [`ViewParser`].

use crate::anchor::AnchorKey;
use crate::ast::{
    ExprSpan, ForNode, IfBranch, IfCond, IfNode, MatchArm, MatchNode, ViewBlock,
};
use crate::lexer::ByteSpan;
use crate::parser::ViewParser;
use crate::scanner::{
    find_binding_eq, find_fat_arrow, find_head_body_brace, token_can_end_expr, HeadKind,
};
use crate::SyntaxError;

impl<'a> ViewParser<'a> {
    pub(crate) fn parse_if(
        &mut self,
        start: usize,
        end: usize,
    ) -> Result<(IfNode, usize), SyntaxError> {
        let mut branches = Vec::new();
        let mut else_branch = None;
        let mut branch_start = start;
        let mut pos = start + 1;

        loop {
            let body_open = find_head_body_brace(self.lex, pos, end, HeadKind::IfCond)
                .ok_or_else(|| self.err_at(branch_start, "expected `{ ... }` body for `if`"))?;
            let cond = self.parse_if_cond(pos, body_open)?;
            let body_close = self.lex.close(body_open);
            let body_span = ByteSpan::new(
                self.lex.tokens[body_open].end,
                self.lex.tokens[body_close].start,
            );
            let body = self.parse_block_range(body_open + 1, body_close, body_span)?;
            let bspan = ByteSpan::new(
                self.lex.tokens[branch_start].start,
                self.lex.tokens[body_close].end,
            );
            branches.push(IfBranch {
                cond,
                body,
                span: bspan,
            });
            pos = body_close + 1;

            if pos >= end || !self.lex.is_ident(pos, "else") {
                break;
            }
            let else_tok = pos;
            pos += 1;
            if pos < end && self.lex.is_ident(pos, "if") {
                branch_start = pos;
                pos += 1;
                continue;
            }
            if pos < end && self.lex.is_punct(pos, b'{') {
                let close = self.lex.close(pos);
                let espan =
                    ByteSpan::new(self.lex.tokens[pos].end, self.lex.tokens[close].start);
                else_branch = Some(self.parse_block_range(pos + 1, close, espan)?);
                pos = close + 1;
                break;
            }
            return Err(self.err_at(else_tok, "expected `if` or `{` after `else`"));
        }

        let span = self.lex.range_span(start, pos);
        Ok((
            IfNode {
                attrs: Vec::new(),
                branches,
                else_branch,
                span,
                path: Vec::new(),
                anchor: AnchorKey::NONE,
            },
            pos,
        ))
    }

    fn parse_if_cond(&self, start: usize, end: usize) -> Result<IfCond, SyntaxError> {
        if start >= end {
            return Err(self.err_at(start, "empty condition in `if`"));
        }
        if self.has_top_level_and_let(start, end) {
            return Ok(IfCond::LetChain(self.expr_span(start, end)));
        }
        if self.lex.is_ident(start, "let") {
            let eq = find_binding_eq(self.lex, start + 1, end)
                .ok_or_else(|| self.err_at(start, "expected `=` in `if let` condition"))?;
            if eq <= start + 1 || eq + 1 >= end {
                return Err(self.err_at(eq, "incomplete `if let` pattern or expression"));
            }
            return Ok(IfCond::Let {
                pat: self.expr_span(start + 1, eq),
                expr: self.expr_span(eq + 1, end),
            });
        }
        Ok(IfCond::Expr(self.expr_span(start, end)))
    }

    fn has_top_level_and_let(&self, start: usize, end: usize) -> bool {
        let mut cur = start;
        while cur + 2 < end {
            if self.lex.is_punct(cur, b'&')
                && self.lex.is_punct(cur + 1, b'&')
                && self.lex.is_ident(cur + 2, "let")
            {
                return true;
            }
            cur = self.lex.step_over(cur);
        }
        false
    }

    fn is_empty_unit_tokens(&self, start: usize, end: usize) -> bool {
        let mut p = start;
        while p < end && self.lex.is_punct(p, b';') {
            p += 1;
        }
        if p + 1 < end && self.lex.is_punct(p, b'(') && self.lex.close(p) == p + 1 {
            p += 2;
            while p < end && self.lex.is_punct(p, b';') {
                p += 1;
            }
            return p == end;
        }
        false
    }

    pub(crate) fn parse_match(
        &mut self,
        start: usize,
        end: usize,
    ) -> Result<(MatchNode, usize), SyntaxError> {
        let arms_open = find_head_body_brace(self.lex, start + 1, end, HeadKind::MatchScrutinee)
            .ok_or_else(|| self.err_at(start, "expected `{ ... }` arms for `match`"))?;
        if arms_open <= start + 1 {
            return Err(self.err_at(start, "missing scrutinee expression after `match`"));
        }
        let scrutinee = self.expr_span(start + 1, arms_open);
        let arms_close = self.lex.close(arms_open);
        let mut arms = Vec::new();
        let mut pos = arms_open + 1;

        while pos < arms_close {
            if self.lex.is_punct(pos, b',') {
                pos += 1;
                continue;
            }
            let arm_start = pos;
            let (arm_attrs, pat_start) = self.parse_outer_attrs(pos, arms_close);
            let arrow = find_fat_arrow(self.lex, pat_start, arms_close)
                .ok_or_else(|| self.err_at(pat_start, "expected `=>` in `match` arm"))?;
            let (pat, guard) = self.split_match_pat_guard(pat_start, arrow)?;
            let body_start = arrow + 2;
            if body_start >= arms_close {
                return Err(self.err_at(arrow, "missing body after `=>` in `match` arm"));
            }
            let (body, next) = if self.lex.is_punct(body_start, b'{') {
                let close = self.lex.close(body_start);
                let bspan = ByteSpan::new(
                    self.lex.tokens[body_start].end,
                    self.lex.tokens[close].start,
                );
                let block = if self.is_empty_unit_tokens(body_start + 1, close) {
                    ViewBlock {
                        children: Vec::new(),
                        span: bspan,
                    }
                } else {
                    self.parse_block_range(body_start + 1, close, bspan)?
                };
                (block, close + 1)
            } else if self.lex.is_punct(body_start, b'(')
                && self.lex.close(body_start) == body_start + 1
            {
                let uspan = ByteSpan::new(
                    self.lex.tokens[body_start].start,
                    self.lex.tokens[body_start + 1].end,
                );
                (
                    ViewBlock {
                        children: Vec::new(),
                        span: uspan,
                    },
                    body_start + 2,
                )
            } else {
                let (node, next) = self.parse_node(body_start, arms_close)?;
                let nspan = node.span();
                (
                    ViewBlock {
                        children: vec![node],
                        span: nspan,
                    },
                    next,
                )
            };
            let arm_span = self.lex.range_span(arm_start, next);
            arms.push(MatchArm {
                attrs: arm_attrs,
                pat,
                guard,
                body,
                span: arm_span,
            });
            pos = next;
            if pos < arms_close && self.lex.is_punct(pos, b',') {
                pos += 1;
            }
        }

        let span = ByteSpan::new(
            self.lex.tokens[start].start,
            self.lex.tokens[arms_close].end,
        );
        Ok((
            MatchNode {
                attrs: Vec::new(),
                scrutinee,
                arms,
                span,
                path: Vec::new(),
                anchor: AnchorKey::NONE,
            },
            arms_close + 1,
        ))
    }

    fn split_match_pat_guard(
        &self,
        start: usize,
        arrow: usize,
    ) -> Result<(ExprSpan, Option<ExprSpan>), SyntaxError> {
        if start >= arrow {
            return Err(self.err_at(start, "empty pattern in `match` arm"));
        }
        let mut cur = start;
        while cur < arrow {
            if self.lex.is_ident(cur, "if") {
                if cur + 1 >= arrow {
                    return Err(self.err_at(cur, "empty `if` guard in `match` arm"));
                }
                return Ok((
                    self.expr_span(start, cur),
                    Some(self.expr_span(cur + 1, arrow)),
                ));
            }
            cur = self.lex.step_over(cur);
        }
        Ok((self.expr_span(start, arrow), None))
    }

    pub(crate) fn parse_for(
        &mut self,
        start: usize,
        end: usize,
    ) -> Result<(ForNode, usize), SyntaxError> {
        let mut in_tok = start + 1;
        while in_tok < end && !self.lex.is_ident(in_tok, "in") {
            in_tok = self.lex.step_over(in_tok);
        }
        if in_tok >= end {
            return Err(self.err_at(start, "expected `in` keyword in `for` loop"));
        }
        if in_tok <= start + 1 {
            return Err(self.err_at(start, "missing pattern before `in` in `for` loop"));
        }
        let pat = self.expr_span(start + 1, in_tok);
        let iter_start = in_tok + 1;
        let body_open = find_head_body_brace(self.lex, iter_start, end, HeadKind::ForTail)
            .ok_or_else(|| self.err_at(start, "expected `{ ... }` body for `for` loop"))?;
        if body_open <= iter_start {
            return Err(self.err_at(in_tok, "missing iterator expression after `in`"));
        }

        let mut key_tok = None;
        let mut cur = iter_start;
        while cur < body_open {
            if self.lex.is_ident(cur, "key")
                && cur > iter_start
                && token_can_end_expr(self.lex, cur - 1)
            {
                key_tok = Some(cur);
                break;
            }
            cur = self.lex.step_over(cur);
        }
        let (iter, key) = match key_tok {
            Some(kt) => {
                if kt <= iter_start {
                    return Err(self.err_at(kt, "missing iterator expression before `key`"));
                }
                if kt + 1 >= body_open {
                    return Err(self.err_at(kt, "missing key expression after `key`"));
                }
                (
                    self.expr_span(iter_start, kt),
                    Some(self.expr_span(kt + 1, body_open)),
                )
            }
            None => (self.expr_span(iter_start, body_open), None),
        };

        let body_close = self.lex.close(body_open);
        let body_span = ByteSpan::new(
            self.lex.tokens[body_open].end,
            self.lex.tokens[body_close].start,
        );
        let body = self.parse_block_range(body_open + 1, body_close, body_span)?;
        let span = ByteSpan::new(
            self.lex.tokens[start].start,
            self.lex.tokens[body_close].end,
        );
        Ok((
            ForNode {
                attrs: Vec::new(),
                pat,
                iter,
                key,
                body,
                span,
                path: Vec::new(),
                anchor: AnchorKey::NONE,
            },
            body_close + 1,
        ))
    }
}
