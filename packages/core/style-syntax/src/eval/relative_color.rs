//! Single-source parser and evaluator for CSS Relative Color Syntax channel math expressions
//! (`calc(l + 0.08)`, `calc(c * 0.85)`, `clamp(0.15, l - 0.1, 0.9)`, `calc(h + 180deg)`).

use nativeview_abi::num::starts_with_ignore_ascii_case;
use nativeview_abi::oklch::MAX_CHROMA;

use crate::css::OklchChannel;

/// Validates a relative OKLCH channel math expression (`calc(...)`, `min(...)`, `max(...)`,
/// `clamp(...)`, `abs(...)`, `sqrt(...)`) at parse time without evaluating divisions.
pub fn validate_relative_channel_calc(raw: &str, target: OklchChannel) -> Result<(), String> {
    let _ = run_channel_calc(raw, target, None)?;
    Ok(())
}

/// Evaluates a relative OKLCH channel math expression against origin `[l, c, h, alpha]`.
pub fn eval_relative_channel_calc(
    raw: &str,
    target: OklchChannel,
    channels: [f64; 4],
) -> Result<f64, String> {
    run_channel_calc(raw, target, Some(channels))
}

fn run_channel_calc(
    raw: &str,
    target: OklchChannel,
    channels: Option<[f64; 4]>,
) -> Result<f64, String> {
    let mut p = ChannelCalcParser {
        src: raw.trim(),
        pos: 0,
        target,
        channels,
        nest: 0,
    };
    let val = p.parse_add_sub()?;
    p.skip_ws();
    if p.pos < p.src.len() {
        return Err(format!(
            "unexpected trailing token `{}` in relative color expression `{raw}`",
            &p.src[p.pos..]
        ));
    }
    if channels.is_some() && !val.is_finite() {
        return Err(format!(
            "relative color expression `{raw}` evaluated to a non-finite number"
        ));
    }
    Ok(val)
}

struct ChannelCalcParser<'a> {
    src: &'a str,
    pos: usize,
    target: OklchChannel,
    channels: Option<[f64; 4]>,
    nest: usize,
}

impl<'a> ChannelCalcParser<'a> {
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

    fn percent_scale(&self) -> f64 {
        match self.target {
            OklchChannel::L | OklchChannel::Alpha => 1.0,
            OklchChannel::C => f64::from(MAX_CHROMA),
            OklchChannel::H => 360.0,
        }
    }

    fn parse_add_sub(&mut self) -> Result<f64, String> {
        let mut lhs = self.parse_mul_div()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    let rhs = self.parse_mul_div()?;
                    lhs += rhs;
                }
                Some(b'-') => {
                    self.pos += 1;
                    let rhs = self.parse_mul_div()?;
                    lhs -= rhs;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_mul_div(&mut self) -> Result<f64, String> {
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
                    if self.channels.is_some() {
                        if rhs == 0.0 {
                            return Err("division by zero in relative color `calc()`".to_owned());
                        }
                        lhs /= rhs;
                    }
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<f64, String> {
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

    fn parse_primary(&mut self) -> Result<f64, String> {
        self.skip_ws();
        if self.nest > 64 {
            return Err("relative color `calc()` expression exceeds maximum nesting depth".to_owned());
        }
        let rest = &self.src[self.pos..];
        if rest.starts_with('(') {
            self.pos += 1;
            self.nest += 1;
            let v = self.parse_add_sub()?;
            self.nest -= 1;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return Err("unclosed `(` in relative color `calc()`".to_owned());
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
                return Err("unclosed `calc(` in relative color expression".to_owned());
            }
            self.pos += 1;
            return Ok(v);
        }
        if starts_with_ignore_ascii_case(rest, "min(") {
            self.pos += 4;
            let args = self.parse_call_args("min")?;
            return Ok(args.into_iter().fold(f64::INFINITY, f64::min));
        }
        if starts_with_ignore_ascii_case(rest, "max(") {
            self.pos += 4;
            let args = self.parse_call_args("max")?;
            return Ok(args.into_iter().fold(f64::NEG_INFINITY, f64::max));
        }
        if starts_with_ignore_ascii_case(rest, "clamp(") {
            self.pos += 6;
            let args = self.parse_call_args("clamp")?;
            if args.len() != 3 {
                return Err(format!(
                    "CSS `clamp()` in relative color expects 3 arguments, got {}",
                    args.len()
                ));
            }
            return Ok(args[0].max(args[1].min(args[2])));
        }
        if starts_with_ignore_ascii_case(rest, "abs(") {
            self.pos += 4;
            let args = self.parse_call_args("abs")?;
            if args.len() != 1 {
                return Err(format!(
                    "CSS `abs()` in relative color expects 1 argument, got {}",
                    args.len()
                ));
            }
            return Ok(args[0].abs());
        }
        if starts_with_ignore_ascii_case(rest, "sqrt(") {
            self.pos += 5;
            let args = self.parse_call_args("sqrt")?;
            if args.len() != 1 {
                return Err(format!(
                    "CSS `sqrt()` in relative color expects 1 argument, got {}",
                    args.len()
                ));
            }
            if self.channels.is_some() && args[0] < 0.0 {
                return Err(format!("CSS `sqrt()` domain error: negative input `{}`", args[0]));
            }
            return Ok(args[0].max(0.0).sqrt());
        }

        if let Some(b) = self.peek()
            && b.is_ascii_alphabetic()
        {
            let start = self.pos;
            while let Some(c) = self.peek() {
                if c.is_ascii_alphanumeric() || c == b'-' || c == b'_' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            let ident = &self.src[start..self.pos];
            let vals = self.channels.unwrap_or([0.5, 0.1, 180.0, 1.0]);
            if ident.eq_ignore_ascii_case("l") {
                return Ok(vals[0]);
            }
            if ident.eq_ignore_ascii_case("c") {
                return Ok(vals[1]);
            }
            if ident.eq_ignore_ascii_case("h") {
                return Ok(vals[2]);
            }
            if ident.eq_ignore_ascii_case("alpha") {
                return Ok(vals[3]);
            }
            if ident.eq_ignore_ascii_case("none") {
                return Err(
                    "CSS keyword `none` is not valid inside `calc()` in relative `oklch()`"
                        .to_owned(),
                );
            }
            if ident.eq_ignore_ascii_case("pi") {
                return Ok(core::f64::consts::PI);
            }
            if ident.eq_ignore_ascii_case("e") {
                return Ok(core::f64::consts::E);
            }
            return Err(format!(
                "unknown channel or identifier `{ident}` in relative `oklch()` expression"
            ));
        }

        self.parse_number_unit(rest)
    }

    fn parse_call_args(&mut self, name: &str) -> Result<Vec<f64>, String> {
        self.nest += 1;
        let res = self.parse_call_args_inner(name);
        self.nest -= 1;
        res
    }

    fn parse_call_args_inner(&mut self, name: &str) -> Result<Vec<f64>, String> {
        self.skip_ws();
        if self.peek() == Some(b')') {
            return Err(format!("CSS `{name}()` requires at least 1 argument"));
        }
        let mut args = Vec::with_capacity(3);
        loop {
            args.push(self.parse_add_sub()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b')') => {
                    self.pos += 1;
                    return Ok(args);
                }
                _ => return Err(format!("unclosed `{name}(` in relative color expression")),
            }
        }
    }

    fn parse_number_unit(&mut self, rest: &str) -> Result<f64, String> {
        let start = self.pos;
        let mut saw_dot = false;
        let mut saw_digit = false;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                saw_digit = true;
                self.pos += 1;
            } else if b == b'.' && !saw_dot {
                saw_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        // Scientific notation: `[eE][+-]?[0-9]+` (peek ahead so units like `em` stay untouched).
        if saw_digit && matches!(self.peek(), Some(b'e' | b'E')) {
            let bytes = self.src.as_bytes();
            let mut exp_pos = self.pos + 1;
            if matches!(bytes.get(exp_pos), Some(b'+' | b'-')) {
                exp_pos += 1;
            }
            if bytes.get(exp_pos).is_some_and(u8::is_ascii_digit) {
                while bytes.get(exp_pos).is_some_and(u8::is_ascii_digit) {
                    exp_pos += 1;
                }
                self.pos = exp_pos;
            }
        }
        let num_str = &self.src[start..self.pos];
        let num: f64 = num_str.parse().map_err(|_| {
            format!("expected number or channel keyword in relative `oklch()`, found `{rest}`")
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
        if unit.is_empty() {
            Ok(num)
        } else if unit == "%" {
            if self.target == OklchChannel::H {
                return Err(
                    "percentage `%` is not valid for relative `oklch()` hue channel `h`".to_owned(),
                );
            }
            Ok((num / 100.0) * self.percent_scale())
        } else if unit.eq_ignore_ascii_case("deg")
            || unit.eq_ignore_ascii_case("turn")
            || unit.eq_ignore_ascii_case("grad")
            || unit.eq_ignore_ascii_case("rad")
        {
            if self.target != OklchChannel::H {
                return Err(format!(
                    "angle unit `{unit}` is only valid for relative `oklch()` hue channel `h`, not `{:?}`",
                    self.target
                ));
            }
            if unit.eq_ignore_ascii_case("deg") {
                Ok(num)
            } else if unit.eq_ignore_ascii_case("turn") {
                Ok(num * 360.0)
            } else if unit.eq_ignore_ascii_case("grad") {
                Ok(num * 0.9)
            } else {
                Ok(num.to_degrees())
            }
        } else {
            Err(format!(
                "unsupported unit `{unit}` in relative `oklch()` expression"
            ))
        }
    }
}
