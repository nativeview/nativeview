//! Compile-time CSS `calc(...)` recursive-descent evaluator with `var(--x[, fallback])` support.

use nativeview_abi::num::starts_with_ignore_ascii_case;

use crate::span::ByteSpan;

use super::theme::{resolve_value, DeclMap, EvalError, ResolvedVal};

/// Evaluates a CSS `calc(...)` length expression to logical pixels (`px`).
pub fn eval_calc_expr(
    raw: &str,
    span: ByteSpan,
    env: &DeclMap,
    is_dark: bool,
    depth: usize,
    visiting: &mut Vec<String>,
) -> Result<f32, EvalError> {
    if depth > 16 {
        return Err(EvalError::new(
            span,
            "cyclic CSS `var()` or `calc()` reference detected in theme stylesheet",
        ));
    }
    let mut p = CalcParser {
        src: raw.trim(),
        pos: 0,
        span,
        env,
        is_dark,
        depth,
        visiting,
    };
    let val = p.parse_add_sub()?;
    p.skip_ws();
    if p.pos < p.src.len() {
        return Err(EvalError::new(
            span,
            format!("unexpected trailing token `{}` in `{raw}`", &p.src[p.pos..]),
        ));
    }
    if !val.is_finite() {
        return Err(EvalError::new(
            span,
            format!("CSS `calc()` expression `{raw}` evaluated to a non-finite number"),
        ));
    }
    Ok(val)
}

struct CalcParser<'a> {
    src: &'a str,
    pos: usize,
    span: ByteSpan,
    env: &'a DeclMap,
    is_dark: bool,
    depth: usize,
    visiting: &'a mut Vec<String>,
}

impl<'a> CalcParser<'a> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.src.as_bytes().get(self.pos) {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn parse_add_sub(&mut self) -> Result<f32, EvalError> {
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

    fn parse_mul_div(&mut self) -> Result<f32, EvalError> {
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
                        return Err(EvalError::new(self.span, "division by zero in CSS `calc()`"));
                    }
                    lhs /= rhs;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<f32, EvalError> {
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

    fn parse_primary(&mut self) -> Result<f32, EvalError> {
        self.skip_ws();
        let rest = &self.src[self.pos..];
        if rest.starts_with('(') {
            self.pos += 1;
            let v = self.parse_add_sub()?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return Err(EvalError::new(self.span, "unclosed `(` in CSS `calc()`"));
            }
            self.pos += 1;
            return Ok(v);
        }
        if starts_with_ignore_ascii_case(rest, "calc(") {
            self.pos += 5;
            let v = self.parse_add_sub()?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return Err(EvalError::new(self.span, "unclosed `calc(` in CSS `calc()`"));
            }
            self.pos += 1;
            return Ok(v);
        }
        if starts_with_ignore_ascii_case(rest, "var(") {
            return self.parse_var();
        }
        self.parse_number_unit(rest)
    }

    fn parse_var(&mut self) -> Result<f32, EvalError> {
        self.pos += 4;
        let start = self.pos;
        let mut depth = 1usize;
        while self.pos < self.src.len() && depth > 0 {
            match self.src.as_bytes()[self.pos] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            self.pos += 1;
        }
        if depth != 0 {
            return Err(EvalError::new(self.span, "unclosed `var(` inside `calc()`"));
        }
        let inner = &self.src[start..self.pos - 1];
        let (var_name, fb) = match inner.split_once(',') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner.trim(), None),
        };
        if let Some((v, target_span)) = self.env.get(var_name) {
            if self.visiting.iter().any(|k| k == var_name) {
                return Err(EvalError::new(
                    self.span,
                    format!("cyclic CSS `var()` reference involving `{var_name}` in `calc()`"),
                ));
            }
            self.visiting.push(var_name.to_owned());
            let resolved = resolve_value(
                v,
                *target_span,
                self.env,
                self.is_dark,
                self.depth + 1,
                self.visiting,
            );
            self.visiting.pop();
            if let Some(ResolvedVal::LengthPx(px)) = resolved? {
                return Ok(px);
            }
            return Err(EvalError::new(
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
                self.visiting,
            );
        }
        Err(EvalError::new(
            self.span,
            format!("unresolved CSS variable `{var_name}` in `calc()`"),
        ))
    }

    fn parse_number_unit(&mut self, rest: &str) -> Result<f32, EvalError> {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() || b == b'.' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let num_str = &self.src[start..self.pos];
        let num: f32 = num_str.parse().map_err(|_| {
            EvalError::new(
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
        let unit = &self.src[unit_start..self.pos];
        match unit {
            "" | "px" => Ok(num),
            "rem" | "em" => Ok(num * 16.0),
            "ch" => Ok(num * 8.0),
            _ => Err(EvalError::new(
                self.span,
                format!("unsupported unit `{unit}` in CSS `calc()`"),
            )),
        }
    }
}
