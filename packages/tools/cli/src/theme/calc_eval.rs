//! Recursive-descent CSS `calc(...)` evaluator with `var(--x[, fallback])` support.

use nativeview_style_syntax::ByteSpan;

use super::resolve::{format_span_err, resolve_value, DeclMap, ResolvedVal};

/// Evaluates a CSS `calc(...)` expression to logical pixels (`px`).
pub(crate) fn eval_calc_expr(
    raw: &str,
    span: ByteSpan,
    env: &DeclMap,
    is_dark: bool,
    depth: usize,
    src: &str,
    source_label: &str,
) -> Result<f32, String> {
    if depth > 16 {
        return Err(format_span_err(
            source_label,
            src,
            span,
            "cyclic or overly nested CSS `calc()` expression",
        ));
    }
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix("calc(")
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(trimmed);
    let mut p = CalcParser {
        expr: inner,
        pos: 0,
        span,
        env,
        is_dark,
        depth,
        src,
        source_label,
    };
    let val = p.parse_add_sub()?;
    p.skip_ws();
    if p.pos < p.expr.len() {
        return Err(format_span_err(
            source_label,
            src,
            span,
            format!("unexpected trailing token `{}` in `{raw}`", &p.expr[p.pos..]),
        ));
    }
    Ok(val)
}

struct CalcParser<'a> {
    expr: &'a str,
    pos: usize,
    span: ByteSpan,
    env: &'a DeclMap,
    is_dark: bool,
    depth: usize,
    src: &'a str,
    source_label: &'a str,
}

impl<'a> CalcParser<'a> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.expr.as_bytes().get(self.pos) {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.expr.as_bytes().get(self.pos).copied()
    }

    fn parse_add_sub(&mut self) -> Result<f32, String> {
        let mut lhs = self.parse_mul_div()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    lhs += self.parse_mul_div()?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    lhs -= self.parse_mul_div()?;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_mul_div(&mut self) -> Result<f32, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    lhs *= self.parse_unary()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    if rhs == 0.0 {
                        return Err(format_span_err(
                            self.source_label,
                            self.src,
                            self.span,
                            "division by zero in CSS `calc()`",
                        ));
                    }
                    lhs /= rhs;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<f32, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'+') => {
                self.pos += 1;
                self.parse_unary()
            }
            Some(b'-') => {
                self.pos += 1;
                Ok(-self.parse_unary()?)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<f32, String> {
        self.skip_ws();
        let rest = &self.expr[self.pos..];
        if rest.starts_with('(') {
            self.pos += 1;
            let v = self.parse_add_sub()?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return Err(format_span_err(
                    self.source_label,
                    self.src,
                    self.span,
                    "unclosed `(` in CSS `calc()`",
                ));
            }
            self.pos += 1;
            return Ok(v);
        }
        if rest.starts_with("calc(") {
            self.pos += 5;
            let v = self.parse_add_sub()?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return Err(format_span_err(
                    self.source_label,
                    self.src,
                    self.span,
                    "unclosed nested `calc(`",
                ));
            }
            self.pos += 1;
            return Ok(v);
        }
        if rest.starts_with("var(") {
            return self.parse_var();
        }
        self.parse_number_unit(rest)
    }

    fn parse_var(&mut self) -> Result<f32, String> {
        self.pos += 4;
        let start = self.pos;
        let mut depth = 1usize;
        while self.pos < self.expr.len() && depth > 0 {
            match self.expr.as_bytes()[self.pos] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            self.pos += 1;
        }
        if depth != 0 {
            return Err(format_span_err(
                self.source_label,
                self.src,
                self.span,
                "unclosed `var(` inside `calc()`",
            ));
        }
        let inner = &self.expr[start..self.pos - 1];
        let (var_name, fb) = match inner.split_once(',') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner.trim(), None),
        };
        if let Some((v, vspan)) = self.env.get(var_name) {
            if let Some(ResolvedVal::LengthPx(px)) = resolve_value(
                v,
                *vspan,
                self.env,
                self.is_dark,
                self.depth + 1,
                self.src,
                self.source_label,
            )? {
                return Ok(px);
            }
            return Err(format_span_err(
                self.source_label,
                self.src,
                self.span,
                format!("CSS variable `{var_name}` in `calc()` is not a length"),
            ));
        }
        if let Some(fb_str) = fb {
            return eval_calc_expr(
                fb_str,
                self.span,
                self.env,
                self.is_dark,
                self.depth + 1,
                self.src,
                self.source_label,
            );
        }
        Err(format_span_err(
            self.source_label,
            self.src,
            self.span,
            format!("unresolved CSS variable `{var_name}` in `calc()`"),
        ))
    }

    fn parse_number_unit(&mut self, rest: &str) -> Result<f32, String> {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() || b == b'.' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let num_str = &self.expr[start..self.pos];
        let num: f32 = num_str.parse().map_err(|_| {
            format_span_err(
                self.source_label,
                self.src,
                self.span,
                format!("expected number in CSS `calc()`, found `{rest}`"),
            )
        })?;
        let unit_start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphabetic() || b == b'%' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let unit = &self.expr[unit_start..self.pos];
        match unit {
            "" | "px" => Ok(num),
            "rem" | "em" => Ok(num * 16.0),
            "ch" => Ok(num * 8.0),
            _ => Err(format_span_err(
                self.source_label,
                self.src,
                self.span,
                format!("unsupported unit `{unit}` in CSS `calc()`"),
            )),
        }
    }
}
