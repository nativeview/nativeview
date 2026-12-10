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
        nest: 0,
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
    nest: usize,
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
        if self.nest > 64 {
            return Err(EvalError::new(
                self.span,
                "CSS `calc()` expression exceeds maximum nesting depth",
            ));
        }
        let rest = &self.src[self.pos..];
        if rest.starts_with('(') {
            self.pos += 1;
            self.nest += 1;
            let v = self.parse_add_sub()?;
            self.nest -= 1;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return Err(EvalError::new(self.span, "unclosed `(` in CSS `calc()`"));
            }
            self.pos += 1;
            return Ok(v);
        }
        if starts_with_ignore_ascii_case(rest, "calc(") {
            self.pos += 5;
            self.nest += 1;
            let v = self.parse_add_sub()?;
            self.nest -= 1;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return Err(EvalError::new(self.span, "unclosed `calc(` in CSS `calc()`"));
            }
            self.pos += 1;
            return Ok(v);
        }
        if starts_with_ignore_ascii_case(rest, "sqrt(") {
            self.pos += 5;
            let args = self.parse_call_args("sqrt")?;
            if args.len() != 1 {
                return Err(EvalError::new(
                    self.span,
                    format!("CSS `sqrt()` expects 1 argument, got {}", args.len()),
                ));
            }
            let x = args[0];
            if x < 0.0 {
                return Err(EvalError::new(
                    self.span,
                    format!("CSS `sqrt()` domain error: negative input `{x}`"),
                ));
            }
            return Ok(x.sqrt());
        }
        if starts_with_ignore_ascii_case(rest, "min(") {
            self.pos += 4;
            let args = self.parse_call_args("min")?;
            return Ok(args.into_iter().fold(f32::INFINITY, f32::min));
        }
        if starts_with_ignore_ascii_case(rest, "max(") {
            self.pos += 4;
            let args = self.parse_call_args("max")?;
            return Ok(args.into_iter().fold(f32::NEG_INFINITY, f32::max));
        }
        if starts_with_ignore_ascii_case(rest, "clamp(") {
            self.pos += 6;
            let args = self.parse_call_args("clamp")?;
            if args.len() != 3 {
                return Err(EvalError::new(
                    self.span,
                    format!("CSS `clamp()` expects 3 arguments, got {}", args.len()),
                ));
            }
            // CSS Values 4: `clamp(MIN, VAL, MAX)` resolves as `max(MIN, min(VAL, MAX))`.
            return Ok(args[0].max(args[1].min(args[2])));
        }
        if starts_with_ignore_ascii_case(rest, "var(") {
            return self.parse_var();
        }
        self.parse_number_unit(rest)
    }

    fn parse_call_args(&mut self, name: &str) -> Result<Vec<f32>, EvalError> {
        self.nest += 1;
        let res = self.parse_call_args_inner(name);
        self.nest -= 1;
        res
    }

    fn parse_call_args_inner(&mut self, name: &str) -> Result<Vec<f32>, EvalError> {
        self.skip_ws();
        if self.peek() == Some(b')') {
            return Err(EvalError::new(
                self.span,
                format!("CSS `{name}()` requires at least 1 argument"),
            ));
        }
        let mut args = Vec::with_capacity(3);
        loop {
            args.push(self.parse_add_sub()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b')') => {
                    self.pos += 1;
                    return Ok(args);
                }
                _ => {
                    return Err(EvalError::new(
                        self.span,
                        format!("unclosed `{name}(` in CSS `calc()`"),
                    ));
                }
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(expr: &str) -> Result<f32, EvalError> {
        let env = DeclMap::new();
        let mut visiting = Vec::new();
        eval_calc_expr(expr, ByteSpan::new(0, expr.len()), &env, false, 0, &mut visiting)
    }

    #[test]
    fn calc_supports_sqrt_min_max_and_clamp() {
        assert!((eval("calc(sqrt(2) * 10px)").unwrap() - 10.0 * core::f32::consts::SQRT_2).abs() < 1e-4);
        assert!((eval("sqrt(16)").unwrap() - 4.0).abs() < 1e-5);
        assert!((eval("min(12px, 1rem, 8px)").unwrap() - 8.0).abs() < 1e-5);
        assert!((eval("max(12px, 1rem, 8px)").unwrap() - 16.0).abs() < 1e-5);
        assert!((eval("clamp(8px, 1rem, 24px)").unwrap() - 16.0).abs() < 1e-5);
        assert!((eval("clamp(8px, 2px, 24px)").unwrap() - 8.0).abs() < 1e-5);
        assert!((eval("clamp(8px, 40px, 24px)").unwrap() - 24.0).abs() < 1e-5);
        // CSS Values 4: when MIN > MAX, MIN wins (`max(MIN, min(VAL, MAX))`).
        assert!((eval("clamp(24px, 16px, 8px)").unwrap() - 24.0).abs() < 1e-5);
        // Nested math expressions + case insensitivity.
        assert!(
            (eval("calc(clamp(4px, max(6px, sqrt(25) * 2px), min(20px, 1rem)))").unwrap() - 10.0)
                .abs()
                < 1e-4
        );
        assert!((eval("SQRT(9)").unwrap() - 3.0).abs() < 1e-5);
    }

    #[test]
    fn calc_rejects_invalid_math_function_calls() {
        assert!(eval("sqrt(-4)").is_err());
        assert!(eval("sqrt()").is_err());
        assert!(eval("sqrt(4, 9)").is_err());
        assert!(eval("min()").is_err());
        assert!(eval("max()").is_err());
        assert!(eval("clamp(1px, 2px)").is_err());
        assert!(eval("clamp(1px, 2px, 3px, 4px)").is_err());
    }
}
