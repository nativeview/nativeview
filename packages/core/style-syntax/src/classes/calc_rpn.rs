//! Compile-time CSS math expression (`calc()`, `min()`, `max()`, `clamp()`) parser producing
//! validated RPN `Vec<CalcOp>` programs for `nv.res.calc_table`.

use nativeview_abi::num::starts_with_ignore_ascii_case;
use nativeview_tables::tables::{CalcOp, MAX_CALC_PROGRAM_WORDS, MAX_CALC_STACK};

use crate::css::value::strip_call_ci;
use crate::classes::parse_util::decode_tailwind_underscores;

const MAX_NEST: usize = 16;

/// Returns `true` if `s` starts with a CSS math function (`calc(`, `min(`, `max(`, `clamp(`).
#[inline]
pub fn is_css_math_call(s: &str) -> bool {
    let t = s.trim();
    strip_call_ci(t, "calc").is_some()
        || strip_call_ci(t, "min").is_some()
        || strip_call_ci(t, "max").is_some()
        || strip_call_ci(t, "clamp").is_some()
}

/// Parses a CSS math expression (`calc(...)`, `min(...)`, `max(...)`, `clamp(...)`) into a
/// validated RPN `Vec<CalcOp>` ready for `CalcExpr::new`.
pub fn parse_css_math_rpn(raw: &str) -> Result<Vec<CalcOp>, String> {
    let decoded = decode_tailwind_underscores(raw.trim());
    let src = decoded.trim();
    let mut p = RpnParser {
        src,
        pos: 0,
        nest: 0,
        ops: Vec::with_capacity(8),
    };
    p.parse_add_sub()?;
    p.skip_ws();
    if p.pos < p.src.len() {
        return Err(format!(
            "unexpected trailing token `{}` in CSS math expression `{raw}`",
            &p.src[p.pos..]
        ));
    }
    validate_rpn_stack(&p.ops, raw)?;
    Ok(p.ops)
}

fn validate_rpn_stack(ops: &[CalcOp], raw: &str) -> Result<(), String> {
    if ops.is_empty() {
        return Err(format!("empty CSS math expression `{raw}`"));
    }
    let mut words = 0usize;
    let mut depth = 0usize;
    for &op in ops {
        words += op.word_len();
        if words > MAX_CALC_PROGRAM_WORDS {
            return Err(format!("CSS math expression `{raw}` exceeds max program size"));
        }
        match op {
            CalcOp::Add | CalcOp::Sub | CalcOp::Mul | CalcOp::Div | CalcOp::Min | CalcOp::Max => {
                if depth < 2 {
                    return Err(format!("malformed binary operator in `{raw}`"));
                }
                depth -= 1;
            }
            CalcOp::Clamp => {
                if depth < 3 {
                    return Err(format!("malformed clamp() in `{raw}`"));
                }
                depth -= 2;
            }
            _ => {
                depth += 1;
                if depth > MAX_CALC_STACK {
                    return Err(format!("CSS math expression `{raw}` exceeds stack depth {MAX_CALC_STACK}"));
                }
            }
        }
    }
    if depth != 1 {
        return Err(format!("malformed CSS math expression `{raw}`"));
    }
    Ok(())
}

struct RpnParser<'a> {
    src: &'a str,
    pos: usize,
    nest: usize,
    ops: Vec<CalcOp>,
}

impl<'a> RpnParser<'a> {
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

    fn parse_add_sub(&mut self) -> Result<(), String> {
        self.parse_mul_div()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    self.parse_mul_div()?;
                    self.ops.push(CalcOp::Add);
                }
                Some(b'-') => {
                    self.pos += 1;
                    self.parse_mul_div()?;
                    self.ops.push(CalcOp::Sub);
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn parse_mul_div(&mut self) -> Result<(), String> {
        self.parse_unary()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    self.parse_unary()?;
                    self.ops.push(CalcOp::Mul);
                }
                Some(b'/') => {
                    self.pos += 1;
                    let before = self.ops.len();
                    self.parse_unary()?;
                    if self.ops.len() == before + 1
                        && matches!(self.ops[before], CalcOp::Number(v) | CalcOp::Px(v) if v == 0.0)
                    {
                        return Err("division by zero in CSS math expression".to_owned());
                    }
                    self.ops.push(CalcOp::Div);
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn parse_unary(&mut self) -> Result<(), String> {
        self.skip_ws();
        match self.peek() {
            Some(b'+') => {
                self.pos += 1;
                self.parse_unary()
            }
            Some(b'-') => {
                self.pos += 1;
                let before = self.ops.len();
                self.parse_unary()?;
                // Fold negation into a single pushed literal when possible; otherwise `0px - expr`.
                if self.ops.len() == before + 1 {
                    let negated = match self.ops[before] {
                        CalcOp::Px(v) => Some(CalcOp::Px(-v)),
                        CalcOp::Pct(v) => Some(CalcOp::Pct(-v)),
                        CalcOp::Vw(v) => Some(CalcOp::Vw(-v)),
                        CalcOp::Vh(v) => Some(CalcOp::Vh(-v)),
                        CalcOp::Dvh(v) => Some(CalcOp::Dvh(-v)),
                        CalcOp::Svh(v) => Some(CalcOp::Svh(-v)),
                        CalcOp::Lvh(v) => Some(CalcOp::Lvh(-v)),
                        CalcOp::Vmin(v) => Some(CalcOp::Vmin(-v)),
                        CalcOp::Vmax(v) => Some(CalcOp::Vmax(-v)),
                        CalcOp::Cqw(v) => Some(CalcOp::Cqw(-v)),
                        CalcOp::Cqh(v) => Some(CalcOp::Cqh(-v)),
                        CalcOp::Cqi(v) => Some(CalcOp::Cqi(-v)),
                        CalcOp::Cqb(v) => Some(CalcOp::Cqb(-v)),
                        CalcOp::Number(v) => Some(CalcOp::Number(-v)),
                        _ => None,
                    };
                    if let Some(op) = negated {
                        self.ops[before] = op;
                        return Ok(());
                    }
                }
                self.ops.insert(before, CalcOp::Px(0.0));
                self.ops.push(CalcOp::Sub);
                Ok(())
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<(), String> {
        self.skip_ws();
        if self.nest >= MAX_NEST {
            return Err("CSS math expression exceeds maximum nesting depth".to_owned());
        }
        let rest = &self.src[self.pos..];
        if rest.starts_with('(') {
            self.pos += 1;
            self.nest += 1;
            self.parse_add_sub()?;
            self.nest -= 1;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return Err("unclosed `(` in CSS math expression".to_owned());
            }
            self.pos += 1;
            return Ok(());
        }
        if starts_with_ignore_ascii_case(rest, "calc(") {
            self.pos += 5;
            self.nest += 1;
            self.parse_add_sub()?;
            self.nest -= 1;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return Err("unclosed `calc(` in CSS math expression".to_owned());
            }
            self.pos += 1;
            return Ok(());
        }
        if starts_with_ignore_ascii_case(rest, "min(") {
            self.pos += 4;
            let count = self.parse_variadic_args("min", CalcOp::Min)?;
            if count < 2 {
                return Err("CSS `min()` requires at least 2 arguments".to_owned());
            }
            return Ok(());
        }
        if starts_with_ignore_ascii_case(rest, "max(") {
            self.pos += 4;
            let count = self.parse_variadic_args("max", CalcOp::Max)?;
            if count < 2 {
                return Err("CSS `max()` requires at least 2 arguments".to_owned());
            }
            return Ok(());
        }
        if starts_with_ignore_ascii_case(rest, "clamp(") {
            self.pos += 6;
            self.nest += 1;
            let res = self.parse_clamp_args();
            self.nest -= 1;
            return res;
        }
        if starts_with_ignore_ascii_case(rest, "env(") {
            self.pos += 4;
            return self.parse_env();
        }
        self.parse_atom()
    }

    fn parse_variadic_args(&mut self, name: &str, combine: CalcOp) -> Result<usize, String> {
        self.nest += 1;
        let mut count = 0usize;
        let res = (|| {
            self.skip_ws();
            if self.peek() == Some(b')') {
                return Err(format!("CSS `{name}()` requires arguments"));
            }
            loop {
                self.parse_add_sub()?;
                count += 1;
                if count >= 2 {
                    self.ops.push(combine);
                }
                self.skip_ws();
                match self.peek() {
                    Some(b',') => self.pos += 1,
                    Some(b')') => {
                        self.pos += 1;
                        return Ok(count);
                    }
                    _ => return Err(format!("unclosed `{name}(` in CSS math expression")),
                }
            }
        })();
        self.nest -= 1;
        res
    }

    fn parse_clamp_args(&mut self) -> Result<(), String> {
        for idx in 0..3 {
            self.parse_add_sub()?;
            self.skip_ws();
            let expected = if idx < 2 { b',' } else { b')' };
            if self.peek() != Some(expected) {
                return Err("CSS `clamp()` expects exactly 3 comma-separated arguments".to_owned());
            }
            self.pos += 1;
        }
        self.ops.push(CalcOp::Clamp);
        Ok(())
    }

    fn parse_env(&mut self) -> Result<(), String> {
        self.skip_ws();
        let start = self.pos;
        while let Some(&b) = self.src.as_bytes().get(self.pos) {
            if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let ident = &self.src[start..self.pos];
        let op = match ident {
            "safe-area-inset-top" => CalcOp::SafeTop,
            "safe-area-inset-right" => CalcOp::SafeRight,
            "safe-area-inset-bottom" => CalcOp::SafeBottom,
            "safe-area-inset-left" => CalcOp::SafeLeft,
            "keyboard-inset-height" => CalcOp::KbBottom,
            _ => return Err(format!("unsupported CSS `env({ident})` in math expression")),
        };
        self.skip_ws();
        // Skip optional fallback (e.g. `env(safe-area-inset-top, 0px)`).
        if self.peek() == Some(b',') {
            self.pos += 1;
            let mut depth = 0usize;
            while let Some(&b) = self.src.as_bytes().get(self.pos) {
                if b == b'(' {
                    depth += 1;
                } else if b == b')' {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                self.pos += 1;
            }
        }
        if self.peek() != Some(b')') {
            return Err("unclosed `env(` in CSS math expression".to_owned());
        }
        self.pos += 1;
        self.ops.push(op);
        Ok(())
    }

    fn parse_atom(&mut self) -> Result<(), String> {
        let rest = &self.src[self.pos..];
        let num_end = scan_unsigned_number(rest).ok_or_else(|| {
            format!("expected number or CSS math call near `{rest}`")
        })?;
        let val: f32 = rest[..num_end]
            .parse()
            .map_err(|_| format!("invalid number `{}` in CSS math expression", &rest[..num_end]))?;
        if !val.is_finite() {
            return Err("non-finite number in CSS math expression".to_owned());
        }
        self.pos += num_end;
        let unit_start = self.pos;
        if self.peek() == Some(b'%') {
            self.pos += 1;
            self.ops.push(CalcOp::Pct(val));
            return Ok(());
        }
        while let Some(&b) = self.src.as_bytes().get(self.pos) {
            if b.is_ascii_alphabetic() {
                self.pos += 1;
            } else {
                break;
            }
        }
        let unit = &self.src[unit_start..self.pos];
        let op = match unit {
            "" => {
                if val == 0.0 {
                    CalcOp::Px(0.0)
                } else {
                    CalcOp::Number(val)
                }
            }
            "px" => CalcOp::Px(val),
            "rem" | "em" => CalcOp::Px(val * 16.0),
            "ch" => CalcOp::Px(val * 8.0),
            "vw" | "dvw" | "svw" | "lvw" => CalcOp::Vw(val),
            "vh" => CalcOp::Vh(val),
            "dvh" => CalcOp::Dvh(val),
            "svh" => CalcOp::Svh(val),
            "lvh" => CalcOp::Lvh(val),
            "vmin" => CalcOp::Vmin(val),
            "vmax" => CalcOp::Vmax(val),
            "cqw" => CalcOp::Cqw(val),
            "cqh" => CalcOp::Cqh(val),
            "cqi" => CalcOp::Cqi(val),
            "cqb" => CalcOp::Cqb(val),
            _ => return Err(format!("unsupported unit `{unit}` in CSS math expression")),
        };
        self.ops.push(op);
        Ok(())
    }
}

fn scan_unsigned_number(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut digits = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        digits = true;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            digits = true;
            i += 1;
        }
    }
    digits.then_some(i)
}
