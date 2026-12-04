//! Recursive-descent `view!` parser producing [`ViewBlock`] / [`ViewNode`] ASTs.

use crate::anchor::AnchorKey;
use crate::ast::{
    ElementNode, ExprNode, ExprSpan, ForNode, IfBranch, IfCond, IfNode, MatchArm, MatchNode,
    TextLitNode, ViewArg, ViewBlock, ViewNode,
};
use crate::interp::analyze_string_literal;
use crate::lexer::{ByteSpan, Lex, Tok};
use crate::scanner::{find_binding_eq, find_fat_arrow, find_head_body_brace, is_control_keyword};
use crate::SyntaxError;

/// Parses the contents of one `view! { ... }` macro body (without surrounding braces).
pub fn parse_view_body(src: &str) -> Result<ViewBlock, SyntaxError> {
    let lex = Lex::tokenize(src).map_err(SyntaxError::from)?;
    parse_block_tokens(&lex, 0, lex.len(), ByteSpan::new(0, src.len()))
}

pub(crate) fn parse_block_tokens(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    span: ByteSpan,
) -> Result<ViewBlock, SyntaxError> {
    let mut parser = ViewParser { lex };
    parser.parse_block_range(start, end, span)
}

struct ViewParser<'a> {
    lex: &'a Lex<'a>,
}

impl<'a> ViewParser<'a> {
    fn err_at(&self, tok_idx: usize, msg: impl Into<String>) -> SyntaxError {
        let offset = self
            .lex
            .tokens
            .get(tok_idx)
            .map_or(self.lex.src.len(), |t| t.start);
        SyntaxError::new(offset, msg)
    }

    fn expr_span(&self, start: usize, end: usize) -> ExprSpan {
        let span = self.lex.range_span(start, end);
        let raw = span.slice(self.lex.src).trim().to_owned();
        ExprSpan { raw, span }
    }

    fn parse_block_range(
        &mut self,
        start: usize,
        end: usize,
        span: ByteSpan,
    ) -> Result<ViewBlock, SyntaxError> {
        let mut children = Vec::new();
        let mut pos = start;
        while pos < end {
            if self.lex.is_punct(pos, b',') || self.lex.is_punct(pos, b';') {
                pos += 1;
                continue;
            }
            let (node, next) = self.parse_node(pos, end)?;
            children.push(node);
            pos = next;
        }
        Ok(ViewBlock { children, span })
    }

    fn parse_node(&mut self, pos: usize, end: usize) -> Result<(ViewNode, usize), SyntaxError> {
        if self.lex.is_ident(pos, "if") {
            let (node, next) = self.parse_if(pos, end)?;
            return Ok((ViewNode::If(node), next));
        }
        if self.lex.is_ident(pos, "match") {
            let (node, next) = self.parse_match(pos, end)?;
            return Ok((ViewNode::Match(node), next));
        }
        if self.lex.is_ident(pos, "for") {
            let (node, next) = self.parse_for(pos, end)?;
            return Ok((ViewNode::For(node), next));
        }
        if self.lex.is_punct(pos, b'{') {
            let close = self.lex.close(pos);
            let span = ByteSpan::new(self.lex.tokens[pos].start, self.lex.tokens[close].end);
            let expr = self.expr_span(pos + 1, close);
            return Ok((
                ViewNode::Expr(ExprNode {
                    expr,
                    span,
                    path: Vec::new(),
                    anchor: AnchorKey::NONE,
                }),
                close + 1,
            ));
        }
        if self.lex.is_string_lit(pos) {
            let raw = self.lex.text(pos).to_owned();
            let is_raw = self.lex.kind(pos) == Tok::RawStr;
            let span = self.lex.span(pos);
            let analysis = analyze_string_literal(&raw, is_raw).map_err(|mut e| {
                e.offset = span.start.saturating_add(e.offset);
                e
            })?;
            return Ok((
                ViewNode::TextLit(TextLitNode {
                    raw,
                    is_raw,
                    analysis,
                    span,
                    path: Vec::new(),
                    anchor: AnchorKey::NONE,
                }),
                pos + 1,
            ));
        }
        if let Some(ident) = self.lex.ident(pos) {
            if is_control_keyword(ident) {
                return Err(self.err_at(pos, format!("unexpected keyword `{ident}` in view! body")));
            }
            let (el, next) = self.parse_element(pos, end)?;
            return Ok((ViewNode::Element(el), next));
        }
        Err(self.err_at(
            pos,
            format!("unexpected token `{}` in view! body", self.lex.text(pos)),
        ))
    }

    fn parse_element(
        &mut self,
        start: usize,
        end: usize,
    ) -> Result<(ElementNode, usize), SyntaxError> {
        let mut path_segments = Vec::new();
        let mut pos = start;
        let first = self
            .lex
            .ident(pos)
            .ok_or_else(|| self.err_at(pos, "expected element or component name"))?;
        path_segments.push(first.to_owned());
        pos += 1;

        while pos + 2 < end
            && self.lex.is_punct(pos, b':')
            && self.lex.is_punct(pos + 1, b':')
        {
            let seg = self
                .lex
                .ident(pos + 2)
                .ok_or_else(|| self.err_at(pos + 2, "expected path segment after `::`"))?;
            path_segments.push(seg.to_owned());
            pos += 3;
        }

        let args = if pos < end && self.lex.is_punct(pos, b'(') {
            let close = self.lex.close(pos);
            let parsed_args = self.parse_args(pos + 1, close)?;
            pos = close + 1;
            Some(parsed_args)
        } else {
            None
        };

        let children = if pos < end && self.lex.is_punct(pos, b'{') {
            let close = self.lex.close(pos);
            let body_span = ByteSpan::new(self.lex.tokens[pos].end, self.lex.tokens[close].start);
            let block = self.parse_block_range(pos + 1, close, body_span)?;
            pos = close + 1;
            Some(block)
        } else {
            None
        };

        if args.is_none() && children.is_none() {
            return Err(self.err_at(
                start,
                format!(
                    "expected `(...)` or `{{ ... }}` after `{}` in view! body",
                    path_segments.join("::")
                ),
            ));
        }

        let span = self.lex.range_span(start, pos);
        Ok((
            ElementNode {
                path_segments,
                args,
                children,
                span,
                path: Vec::new(),
                anchor: AnchorKey::NONE,
            },
            pos,
        ))
    }

    fn parse_args(&mut self, start: usize, end: usize) -> Result<Vec<ViewArg>, SyntaxError> {
        let mut args = Vec::new();
        let mut pos = start;
        while pos < end {
            if self.lex.is_punct(pos, b',') {
                pos += 1;
                continue;
            }
            let arg_end = self.find_arg_end(pos, end);
            if pos + 2 <= arg_end
                && let Some(name) = self.lex.ident(pos)
                && !is_control_keyword(name)
                && self.lex.is_punct(pos + 1, b':')
                && !self.lex.is_punct(pos + 2, b':')
            {
                if pos + 2 >= arg_end {
                    return Err(
                        self.err_at(pos + 1, format!("missing value for argument `{name}:`")),
                    );
                }
                let name_span = self.lex.span(pos);
                let value = self.expr_span(pos + 2, arg_end);
                args.push(ViewArg::Named {
                    name: name.to_owned(),
                    name_span,
                    value,
                });
            } else {
                args.push(ViewArg::Positional(self.expr_span(pos, arg_end)));
            }
            pos = arg_end + usize::from(arg_end < end && self.lex.is_punct(arg_end, b','));
        }
        Ok(args)
    }

    fn find_arg_end(&self, start: usize, limit: usize) -> usize {
        let mut cur = start;
        while cur < limit {
            if self.lex.is_punct(cur, b',') {
                return cur;
            }
            cur = self.lex.step_over(cur);
        }
        limit
    }

    fn parse_if(&mut self, start: usize, end: usize) -> Result<(IfNode, usize), SyntaxError> {
        let mut branches = Vec::new();
        let mut else_branch = None;
        let mut branch_start = start;
        let mut pos = start + 1;

        loop {
            let body_open = find_head_body_brace(self.lex, pos, end, false)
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

    fn parse_match(&mut self, start: usize, end: usize) -> Result<(MatchNode, usize), SyntaxError> {
        let arms_open = find_head_body_brace(self.lex, start + 1, end, false)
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
            let arrow = find_fat_arrow(self.lex, pos, arms_close)
                .ok_or_else(|| self.err_at(pos, "expected `=>` in `match` arm"))?;
            let (pat, guard) = self.split_match_pat_guard(arm_start, arrow)?;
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
                let block = self.parse_block_range(body_start + 1, close, bspan)?;
                (block, close + 1)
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

    fn parse_for(&mut self, start: usize, end: usize) -> Result<(ForNode, usize), SyntaxError> {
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
        let body_open = find_head_body_brace(self.lex, iter_start, end, true)
            .ok_or_else(|| self.err_at(start, "expected `{ ... }` body for `for` loop"))?;
        if body_open <= iter_start {
            return Err(self.err_at(in_tok, "missing iterator expression after `in`"));
        }

        let mut key_tok = None;
        let mut cur = iter_start;
        while cur < body_open {
            if self.lex.is_ident(cur, "key")
                && !(cur > iter_start
                    && (self.lex.is_punct(cur - 1, b'.') || self.lex.is_punct(cur - 1, b':')))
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
