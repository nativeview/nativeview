//! Compile-time CSS `calc(...)` recursive-descent evaluator with `var(--x[, fallback])` support.

use std::collections::BTreeMap;

use nativeview_style_syntax::CssValue;
use proc_macro2::Span;

use crate::css_theme::{resolve_value, ResolvedVal};

/// Evaluates a CSS `calc(...)` length expression to logical pixels (`px`) at compile time.
pub(crate) fn eval_calc_expr(
    raw: &str,
    env: &BTreeMap<String, CssValue>,
    is_dark: bool,
    depth: usize,
    visiting: &mut Vec<String>,
    span: Span,
) -> syn::Result<f32> {
    if depth > 16 {
        return Err(syn::Error::new(
            span,
            "cyclic CSS `var()` or `calc()` reference detected in theme stylesheet",
        ));
    }
    let mut p = CalcParser {
        src: raw.trim(),
        pos: 0,
        env,
        is_dark,
        depth,
        visiting,
        span,
    };
    let val = p.parse_add_sub()?;
    p.skip_ws();
    if p.pos < p.src.len() {
        return Err(syn::Error::new(
            span,
            format!("unexpected trailing token `{}` in `{raw}`", &p.src[p.pos..]),
        ));
    }
    if !val.is_finite() {
        return Err(syn::Error::new(
            span,
            format!("CSS `calc()` expression `{raw}` evaluated to a non-finite number"),
        ));
    }
    Ok(val)
}

struct CalcParser<'a> {
    src: &'a str,
    pos: usize,
    env: &'a BTreeMap<String, CssValue>,
    is_dark: bool,
    depth: usize,
    visiting: &'a mut Vec<String>,
    span: Span,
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

    fn parse_add_sub(&mut self) -> syn::Result<f32> {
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

    fn parse_mul_div(&mut self) -> syn::Result<f32> {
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
                        return Err(syn::Error::new(self.span, "division by zero in CSS `calc()`"));
                    }
                    lhs /= rhs;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> syn::Result<f32> {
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

    fn parse_primary(&mut self) -> syn::Result<f32> {
        self.skip_ws();
        let rest = &self.src[self.pos..];
        if rest.starts_with('(') {
            self.pos += 1;
            let v = self.parse_add_sub()?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return Err(syn::Error::new(self.span, "unclosed `(` in CSS `calc()`"));
            }
            self.pos += 1;
            return Ok(v);
        }
        if starts_with_ascii_ci(rest, "calc(") {
            self.pos += 5;
            let v = self.parse_add_sub()?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return Err(syn::Error::new(self.span, "unclosed `calc(` in CSS `calc()`"));
            }
            self.pos += 1;
            return Ok(v);
        }
        if starts_with_ascii_ci(rest, "var(") {
            return self.parse_var();
        }
        self.parse_number_unit(rest)
    }

    fn parse_var(&mut self) -> syn::Result<f32> {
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
            return Err(syn::Error::new(self.span, "unclosed `var(` inside `calc()`"));
        }
        let inner = &self.src[start..self.pos - 1];
        let (var_name, fb) = match inner.split_once(',') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner.trim(), None),
        };
        if let Some(v) = self.env.get(var_name) {
            if self.visiting.iter().any(|k| k == var_name) {
                return Err(syn::Error::new(
                    self.span,
                    format!("cyclic CSS `var()` reference involving `{var_name}` in `calc()`"),
                ));
            }
            self.visiting.push(var_name.to_owned());
            let resolved = resolve_value(
                v,
                self.env,
                self.is_dark,
                self.depth + 1,
                self.visiting,
                self.span,
            );
            self.visiting.pop();
            if let Some(ResolvedVal::LengthPx(px)) = resolved? {
                return Ok(px);
            }
            return Err(syn::Error::new(
                self.span,
                format!("CSS variable `{var_name}` in `calc()` is not a length"),
            ));
        }
        if let Some(fb_str) = fb {
            return eval_calc_expr(
                fb_str,
                self.env,
                self.is_dark,
                self.depth + 1,
                self.visiting,
                self.span,
            );
        }
        Err(syn::Error::new(
            self.span,
            format!("unresolved CSS variable `{var_name}` in `calc()`"),
        ))
    }

    fn parse_number_unit(&mut self, rest: &str) -> syn::Result<f32> {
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
            syn::Error::new(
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
            _ => Err(syn::Error::new(
                self.span,
                format!("unsupported unit `{unit}` in CSS `calc()`"),
            )),
        }
    }
}

fn starts_with_ascii_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}
