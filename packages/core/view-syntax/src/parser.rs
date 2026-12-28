//! Recursive-descent `view!` parser producing [`ViewBlock`] / [`ViewNode`] ASTs.

use crate::SyntaxError;
use crate::ast::{
    CallNode, ElementNode, ExprNode, ExprSpan, TextLitNode, ViewArg, ViewBlock, ViewNode,
};
use crate::interp::analyze_string_literal;
use crate::lexer::{ByteSpan, Lex, LexTables, Tok};
use crate::scanner::{
    is_adjacent_double_pipe, is_control_keyword, skip_closure_return_type, token_expects_operand,
};

/// Parses the contents of one `view! { ... }` macro body (without surrounding braces).
pub fn parse_view_body(src: &str) -> Result<ViewBlock, SyntaxError> {
    let tables = LexTables::tokenize(src).map_err(SyntaxError::from)?;
    let lex = tables.lex(src);
    parse_block_tokens(&lex, 0, lex.len(), ByteSpan::new(0, src.len()))
}

/// Parses the path and the argument list that start at token `pos` of any Rust source: an element of
/// `view!`, a function, a constructor, or a method behind its dot.
pub fn parse_call(lex: &Lex<'_>, pos: usize) -> Result<CallNode, SyntaxError> {
    Ok(ViewParser { lex }.parse_call(pos, lex.len())?.0)
}

/// Parses the argument that starts at token `pos`, inside of an argument list.
pub fn parse_arg(lex: &Lex<'_>, pos: usize) -> Result<ViewArg, SyntaxError> {
    let parser = ViewParser { lex };
    // Lists do not nest without a delimiter, so the innermost open one ends the argument.
    let end = (0..pos)
        .rev()
        .map(|open| lex.close(open))
        .find(|&close| close > pos)
        .unwrap_or(lex.len());
    match parser
        .parse_args(pos, parser.find_arg_end(pos, end))?
        .0
        .pop()
    {
        Some(arg) => Ok(arg),
        None => Err(parser.err_at(pos, "expected an argument")),
    }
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

pub(crate) struct ViewParser<'a> {
    pub(crate) lex: &'a Lex<'a>,
}

impl<'a> ViewParser<'a> {
    pub(crate) fn err_at(&self, tok_idx: usize, msg: impl Into<String>) -> SyntaxError {
        let offset = self
            .lex
            .tokens
            .get(tok_idx)
            .map_or(self.lex.src.len(), |t| t.start);
        SyntaxError::new(offset, msg)
    }

    pub(crate) fn expr_span(&self, start: usize, end: usize) -> ExprSpan {
        let span = self.lex.range_span(start, end);
        let raw = span.slice(self.lex.src).trim().to_owned();
        ExprSpan { raw, span }
    }

    pub(crate) fn parse_block_range(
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

    pub(crate) fn parse_outer_attrs(&self, mut pos: usize, end: usize) -> (Vec<ByteSpan>, usize) {
        let mut attrs = Vec::new();
        while pos + 1 < end && self.lex.is_punct(pos, b'#') && self.lex.is_punct(pos + 1, b'[') {
            let close = self.lex.close(pos + 1);
            if close >= end {
                break;
            }
            attrs.push(ByteSpan::new(
                self.lex.tokens[pos].start,
                self.lex.tokens[close].end,
            ));
            pos = close + 1;
        }
        (attrs, pos)
    }

    pub(crate) fn parse_node(
        &mut self,
        start: usize,
        end: usize,
    ) -> Result<(ViewNode, usize), SyntaxError> {
        let (attrs, pos) = self.parse_outer_attrs(start, end);
        if pos >= end {
            return Err(self.err_at(start, "expected view node after attribute"));
        }
        let span_start = self.lex.tokens[start].start;
        if self.lex.is_ident(pos, "if") {
            let (mut node, next) = self.parse_if(pos, end)?;
            node.attrs = attrs;
            node.span.start = span_start;
            return Ok((ViewNode::If(node), next));
        }
        if self.lex.is_ident(pos, "match") {
            let (mut node, next) = self.parse_match(pos, end)?;
            node.attrs = attrs;
            node.span.start = span_start;
            return Ok((ViewNode::Match(node), next));
        }
        if self.lex.is_ident(pos, "for") {
            let (mut node, next) = self.parse_for(pos, end)?;
            node.attrs = attrs;
            node.span.start = span_start;
            return Ok((ViewNode::For(node), next));
        }
        if self.lex.is_punct(pos, b'{') {
            let close = self.lex.close(pos);
            let span = ByteSpan::new(span_start, self.lex.tokens[close].end);
            let expr = self.expr_span(pos + 1, close);
            return Ok((ViewNode::Expr(ExprNode { attrs, expr, span }), close + 1));
        }
        if self.lex.is_string_lit(pos) {
            let raw = self.lex.text(pos).to_owned();
            let is_raw = self.lex.kind(pos) == Tok::RawStr;
            let lit_span = self.lex.span(pos);
            let analysis = analyze_string_literal(&raw, is_raw).map_err(|mut e| {
                e.offset = lit_span.start.saturating_add(e.offset);
                e
            })?;
            return Ok((
                ViewNode::TextLit(TextLitNode {
                    attrs,
                    raw,
                    is_raw,
                    analysis,
                    span: ByteSpan::new(span_start, lit_span.end),
                }),
                pos + 1,
            ));
        }
        if (pos + 1 < end && self.lex.is_punct(pos, b':') && self.lex.is_punct(pos + 1, b':'))
            || self.lex.ident(pos).is_some()
        {
            if let Some(ident) = self.lex.ident(pos)
                && is_control_keyword(ident)
            {
                return Err(self.err_at(pos, format!("unexpected keyword `{ident}` in view! body")));
            }
            let (mut el, next) = self.parse_element(pos, end)?;
            el.attrs = attrs;
            el.span.start = span_start;
            return Ok((ViewNode::Element(el), next));
        }
        Err(self.err_at(
            pos,
            format!("unexpected token `{}` in view! body", self.lex.text(pos)),
        ))
    }

    /// The call at `start`, the token behind it, and the token of a string that is its first argument.
    fn parse_call(
        &self,
        start: usize,
        end: usize,
    ) -> Result<(CallNode, usize, Option<usize>), SyntaxError> {
        let mut path_segments = Vec::new();
        let mut pos = start;
        let leading_colon =
            pos + 1 < end && self.lex.is_punct(pos, b':') && self.lex.is_punct(pos + 1, b':');
        if leading_colon {
            pos += 2;
        }
        let first = self
            .lex
            .ident(pos)
            .ok_or_else(|| self.err_at(pos, "expected element or component name"))?;
        path_segments.push(first.to_owned());
        pos += 1;

        let mut generics = None;
        while pos + 2 < end && self.lex.is_punct(pos, b':') && self.lex.is_punct(pos + 1, b':') {
            if self.lex.is_punct(pos + 2, b'<') {
                let gt = self
                    .find_matching_angle_close(pos + 2, end)
                    .ok_or_else(|| self.err_at(pos + 2, "unclosed `<...>` generic arguments"))?;
                generics = Some(self.expr_span(pos + 2, gt + 1));
                pos = gt + 1;
                break;
            }
            let seg = self
                .lex
                .ident(pos + 2)
                .ok_or_else(|| self.err_at(pos + 2, "expected path segment after `::`"))?;
            path_segments.push(seg.to_owned());
            pos += 3;
        }
        let path_span = self.lex.range_span(start, pos);

        let (args, args_span, first_pos_str_tok) = if pos < end && self.lex.is_punct(pos, b'(') {
            let close = self.lex.close(pos);
            let aspan = ByteSpan::new(self.lex.tokens[pos].start, self.lex.tokens[close].end);
            let (parsed_args, first_str) = self.parse_args(pos + 1, close)?;
            pos = close + 1;
            (Some(parsed_args), Some(aspan), first_str)
        } else {
            (None, None, None)
        };
        let call = CallNode {
            leading_colon,
            path_segments,
            generics,
            path_span,
            args,
            args_span,
        };
        Ok((call, pos, first_pos_str_tok))
    }

    fn parse_element(
        &mut self,
        start: usize,
        end: usize,
    ) -> Result<(ElementNode, usize), SyntaxError> {
        let (call, mut pos, first_pos_str_tok) = self.parse_call(start, end)?;
        let CallNode {
            leading_colon,
            path_segments,
            generics,
            path_span: tag_span,
            args,
            args_span,
        } = call;

        let text_arg = if !leading_colon
            && path_segments.len() == 1
            && path_segments[0] == "Text"
            && let Some(str_tok) = first_pos_str_tok
        {
            let lit_span = self.lex.span(str_tok);
            let is_raw = self.lex.kind(str_tok) == Tok::RawStr;
            Some(
                analyze_string_literal(self.lex.text(str_tok), is_raw).map_err(|mut e| {
                    e.offset = lit_span.start.saturating_add(e.offset);
                    e
                })?,
            )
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
                attrs: Vec::new(),
                leading_colon,
                path_segments,
                generics,
                tag_span,
                args,
                args_span,
                text_arg,
                children,
                span,
            },
            pos,
        ))
    }

    fn find_matching_angle_close(&self, open: usize, limit: usize) -> Option<usize> {
        let mut cur = open + 1;
        let mut depth = 1u32;
        while cur < limit {
            if self.lex.is_punct(cur, b'<') {
                depth += 1;
                cur += 1;
                continue;
            }
            if self.lex.is_punct(cur, b'>') {
                if !(cur > open && self.lex.is_punct(cur - 1, b'-')) {
                    depth -= 1;
                    if depth == 0 {
                        return Some(cur);
                    }
                }
                cur += 1;
                continue;
            }
            cur = self.lex.step_over(cur);
        }
        None
    }

    fn parse_args(
        &self,
        start: usize,
        end: usize,
    ) -> Result<(Vec<ViewArg>, Option<usize>), SyntaxError> {
        let mut args = Vec::new();
        let mut first_pos_str_tok = None;
        let mut pos = start;
        while pos < end {
            if self.lex.is_punct(pos, b',') {
                pos += 1;
                continue;
            }
            let (attrs, arg_start) = self.parse_outer_attrs(pos, end);
            if arg_start >= end || self.lex.is_punct(arg_start, b',') {
                return Err(self.err_at(pos, "expected argument after attribute"));
            }
            let arg_end = self.find_arg_end(arg_start, end);
            if arg_start + 2 <= arg_end
                && let Some(name) = self.lex.ident(arg_start)
                && !is_control_keyword(name)
                && self.lex.is_punct(arg_start + 1, b':')
                && !self.lex.is_punct(arg_start + 2, b':')
            {
                if arg_start + 2 >= arg_end {
                    return Err(self.err_at(
                        arg_start + 1,
                        format!("missing value for argument `{name}:`"),
                    ));
                }
                let name_span = self.lex.span(arg_start);
                let value = self.expr_span(arg_start + 2, arg_end);
                args.push(ViewArg::Named {
                    attrs,
                    name: name.to_owned(),
                    name_span,
                    value,
                });
            } else {
                if args.is_empty() && arg_start + 1 == arg_end && self.lex.is_string_lit(arg_start)
                {
                    first_pos_str_tok = Some(arg_start);
                }
                args.push(ViewArg::Positional {
                    attrs,
                    value: self.expr_span(arg_start, arg_end),
                });
            }
            pos = arg_end + usize::from(arg_end < end && self.lex.is_punct(arg_end, b','));
        }
        Ok((args, first_pos_str_tok))
    }

    fn find_arg_end(&self, start: usize, limit: usize) -> usize {
        let mut cur = start;
        let mut operand_expected = true;
        let mut in_closure_params = false;
        let mut in_as_type = false;
        let mut angle_depth = 0u32;

        while cur < limit {
            if !in_closure_params && angle_depth == 0 && self.lex.is_punct(cur, b',') {
                return cur;
            }
            if self.lex.is_punct(cur, b'|') {
                if in_closure_params {
                    in_closure_params = false;
                    in_as_type = false;
                    cur = skip_closure_return_type(self.lex, cur + 1, limit);
                    operand_expected = true;
                    continue;
                } else if angle_depth == 0 && operand_expected {
                    if is_adjacent_double_pipe(self.lex, cur, limit) {
                        in_as_type = false;
                        cur = skip_closure_return_type(self.lex, cur + 2, limit);
                        operand_expected = true;
                        continue;
                    }
                    in_closure_params = true;
                    in_as_type = false;
                    operand_expected = true;
                    cur += 1;
                    continue;
                } else if angle_depth == 0 && is_adjacent_double_pipe(self.lex, cur, limit) {
                    in_as_type = false;
                    operand_expected = true;
                    cur += 2;
                    continue;
                }
            }
            if !in_closure_params {
                if angle_depth == 0 && self.lex.is_ident(cur, "as") {
                    in_as_type = true;
                    operand_expected = true;
                    cur += 1;
                    continue;
                }
                if angle_depth == 0
                    && in_as_type
                    && self.lex.is_punct(cur, b'<')
                    && let Some(gt) = self.find_type_angle_close(cur, limit)
                {
                    cur = gt + 1;
                    operand_expected = false;
                    continue;
                }
                if angle_depth == 0
                    && cur + 2 < limit
                    && self.lex.is_punct(cur, b':')
                    && self.lex.is_punct(cur + 1, b':')
                    && self.lex.is_punct(cur + 2, b'<')
                {
                    angle_depth = 1;
                    operand_expected = true;
                    cur += 3;
                    continue;
                }
                if angle_depth > 0 {
                    if self.lex.is_punct(cur, b'<') {
                        angle_depth += 1;
                        cur += 1;
                        continue;
                    }
                    if self.lex.is_punct(cur, b'>') {
                        if !(cur > start && self.lex.is_punct(cur - 1, b'-')) {
                            angle_depth -= 1;
                            operand_expected = false;
                        }
                        cur += 1;
                        continue;
                    }
                }
            }
            if in_as_type && angle_depth == 0 && !self.token_can_appear_in_type(cur, limit) {
                in_as_type = false;
            }
            let is_group = self.lex.is_punct(cur, b'(')
                || self.lex.is_punct(cur, b'[')
                || self.lex.is_punct(cur, b'{');
            operand_expected = !is_group && token_expects_operand(self.lex, cur);
            cur = self.lex.step_over(cur);
        }
        limit
    }

    /// Finds matching `>` for a type-position `<...>` after `as`, rejecting non-type comparison
    /// expressions that cross a bare named-arg `:` or `;`.
    fn find_type_angle_close(&self, open: usize, limit: usize) -> Option<usize> {
        let mut cur = open + 1;
        let mut depth = 1u32;
        while cur < limit {
            if self.lex.is_punct(cur, b';') {
                return None;
            }
            if self.lex.is_punct(cur, b':') {
                if cur + 1 < limit && self.lex.is_punct(cur + 1, b':') {
                    cur += 2;
                    continue;
                }
                // Bare `:` in a named argument (`b: ...`) is not valid in a type argument list
                // (except inside `dyn Trait + ...` or trait bounds, which don't appear in `as`).
                return None;
            }
            if self.lex.is_punct(cur, b'<') {
                depth += 1;
                cur += 1;
                continue;
            }
            if self.lex.is_punct(cur, b'>') {
                if !(cur > open && self.lex.is_punct(cur - 1, b'-')) {
                    depth -= 1;
                    if depth == 0 {
                        return Some(cur);
                    }
                }
                cur += 1;
                continue;
            }
            cur = self.lex.step_over(cur);
        }
        None
    }

    fn token_can_appear_in_type(&self, idx: usize, limit: usize) -> bool {
        if self.lex.ident(idx).is_some() {
            return true;
        }
        if self.lex.kind(idx) == Tok::OtherLit && self.lex.text(idx).starts_with('\'') {
            return true;
        }
        match self.lex.punct_byte(idx) {
            Some(b'(' | b'[' | b'&' | b'*' | b'!' | b'+') => true,
            Some(b':') => idx + 1 < limit && self.lex.is_punct(idx + 1, b':'),
            Some(b'-') => idx + 1 < limit && self.lex.is_punct(idx + 1, b'>'),
            Some(b'>') => idx > 0 && self.lex.is_punct(idx - 1, b'-'),
            _ => false,
        }
    }
}
