//! Spoken-text English generator for screen readers (VoiceOver, TalkBack, NVDA, Orca, ARIA).

use crate::ast::{AccentKind, MathNode, MatrixEnv};
use crate::parser::parse_math;
use crate::symbols::spoken_for_glyph;

/// Converts a parsed [`MathNode`] into natural, unambiguous spoken English for screen readers.
#[must_use]
pub fn math_to_spoken_text(node: &MathNode) -> String {
    let mut out = String::with_capacity(64);
    math_to_spoken_text_into(node, &mut out);
    out
}

/// Parses `tex` and converts it directly into spoken English for screen readers.
#[must_use]
pub fn tex_to_spoken_text(tex: &str) -> String {
    let parsed = parse_math(tex);
    math_to_spoken_text(&parsed.ast)
}

/// Writes spoken English for `node` into `out`, clearing any previous contents.
///
/// Reuses `out`'s existing heap allocation so warm callers perform zero heap allocations.
pub fn math_to_spoken_text_into(node: &MathNode, out: &mut String) {
    out.clear();
    let mut writer = SpeechWriter { buf: out };
    writer.write_node(node);
}

struct SpeechWriter<'a> {
    buf: &'a mut String,
}

impl SpeechWriter<'_> {
    fn push_word(&mut self, word: &str) {
        let trimmed = word.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut first = true;
        for part in trimmed.split_whitespace() {
            if !first || self.needs_space_before(part) {
                self.buf.push(' ');
            }
            self.buf.push_str(part);
            first = false;
        }
    }

    fn push_punct(&mut self, punct: &str) {
        while self.buf.ends_with(' ') {
            self.buf.pop();
        }
        self.buf.push_str(punct);
    }

    fn needs_space_before(&self, next: &str) -> bool {
        if self.buf.is_empty() || self.buf.ends_with(' ') || self.buf.ends_with('-') {
            return false;
        }
        !matches!(next, "," | ";" | ":")
    }

    fn write_node(&mut self, node: &MathNode) {
        match node {
            MathNode::Row(items) => self.write_row(items),
            MathNode::Number(n) => self.push_word(n),
            MathNode::Ident(id) => {
                if let Some(spoken) = spoken_for_glyph(id) {
                    self.push_word(spoken);
                } else {
                    self.push_word(id);
                }
            }
            MathNode::Operator(op) => {
                if let Some(spoken) = spoken_for_glyph(op) {
                    self.push_word(spoken);
                } else {
                    self.push_word(op);
                }
            }
            MathNode::Text(text) => {
                if let Some(spoken) = spoken_for_glyph(text) {
                    self.push_word(spoken);
                } else {
                    self.push_word(text);
                }
            }
            MathNode::Frac { num, den, has_rule, .. } => {
                if !*has_rule {
                    self.write_node(num);
                    self.push_word("choose");
                    self.write_node(den);
                } else if is_simple_atom(num) && is_simple_atom(den) {
                    self.write_node(num);
                    self.push_word("over");
                    self.write_node(den);
                } else {
                    self.push_word("fraction with numerator");
                    self.write_node(num);
                    self.push_punct(",");
                    self.push_word("over denominator");
                    self.write_node(den);
                }
            }
            MathNode::Sqrt { index, radicand } => {
                match index.as_deref() {
                    None => self.push_word("square root of"),
                    Some(idx) if is_number_str(idx, "2") => self.push_word("square root of"),
                    Some(idx) if is_number_str(idx, "3") => self.push_word("cube root of"),
                    Some(idx) => {
                        self.write_node(idx);
                        self.push_punct("-th");
                        self.push_word("root of");
                    }
                }
                self.write_node(radicand);
            }
            MathNode::Script { base, sup, sub } => {
                self.write_node(base);
                if let Some(sub_node) = sub {
                    self.push_word("sub");
                    self.write_node(sub_node);
                }
                if let Some(sup_node) = sup {
                    self.write_superscript(sup_node);
                }
            }
            MathNode::BigOp {
                name,
                lower,
                upper,
                ..
            } => {
                self.push_word(name);
                if let Some(lo) = lower {
                    self.push_word("from");
                    self.write_node(lo);
                }
                if let Some(hi) = upper {
                    self.push_word("to");
                    self.write_node(hi);
                }
            }
            MathNode::Delimited { left, right, body } => {
                self.write_delimited(left, right, body);
            }
            MathNode::Accent { kind, body } => self.write_accent(*kind, body),
            MathNode::Matrix { env, rows } => self.write_matrix(*env, rows),
            MathNode::Styled { body, .. } | MathNode::Colored { body, .. } => {
                self.write_node(body);
            }
            MathNode::Space(_) => {}
        }
    }

    fn write_row(&mut self, items: &[MathNode]) {
        let mut i = 0;
        while i < items.len() {
            let item = &items[i];
            if matches!(item, MathNode::Space(_)) {
                i += 1;
                continue;
            }

            // Detect function application `f(x)` where a single-letter identifier or named function
            // is immediately followed by `(` ... `)` (either Delimited or raw `(` ... `)`).
            if let Some(next_i) = self.try_write_func_call(items, i) {
                i = next_i;
                continue;
            }

            // Detect binomial `Delimited("(", ")", Frac { has_rule: false })`.
            self.write_node(item);

            // After a big operator with bounds followed by an integrand/summand, insert "of".
            if matches!(item, MathNode::BigOp { .. }) && has_next_operand(items, i + 1) {
                self.push_word("of");
            }
            i += 1;
        }
    }

    fn try_write_func_call(&mut self, items: &[MathNode], idx: usize) -> Option<usize> {
        let is_callable = is_callable_head(&items[idx]);
        if !is_callable {
            return None;
        }
        let next = items.get(idx + 1)?;
        if let MathNode::Delimited { left, right, body } = next
            && left == "("
            && right == ")"
        {
            self.write_node(&items[idx]);
            self.push_word("of");
            self.write_node(body);
            return Some(idx + 2);
        }
        if matches!(next, MathNode::Operator(op) if op == "(") {
            let close = find_matching_paren(items, idx + 1)?;
            self.write_node(&items[idx]);
            self.push_word("of");
            self.write_row(&items[idx + 2..close]);
            return Some(close + 1);
        }
        None
    }

    fn write_superscript(&mut self, sup: &MathNode) {
        if is_number_str(sup, "2") {
            self.push_word("squared");
        } else if is_number_str(sup, "3") {
            self.push_word("cubed");
        } else if matches!(sup, MathNode::Operator(s) if s.chars().all(|c| c == '′')) {
            if let MathNode::Operator(s) = sup {
                let count = s.chars().count();
                match count {
                    1 => self.push_word("prime"),
                    2 => self.push_word("double prime"),
                    _ => self.push_word("prime"),
                }
            }
        } else {
            self.push_word("to the power of");
            self.write_node(sup);
        }
    }

    fn write_delimited(&mut self, left: &str, right: &str, body: &MathNode) {
        if let MathNode::Frac { has_rule: false, .. } = body
            && left == "("
            && right == ")"
        {
            self.write_node(body);
            return;
        }
        match (left, right) {
            ("|", "|") => {
                self.push_word("absolute value of");
                self.write_node(body);
            }
            ("‖", "‖") => {
                self.push_word("norm of");
                self.write_node(body);
            }
            ("⌊", "⌋") => {
                self.push_word("floor of");
                self.write_node(body);
            }
            ("⌈", "⌉") => {
                self.push_word("ceiling of");
                self.write_node(body);
            }
            ("⟨", "⟩") => {
                self.push_word("inner product");
                self.write_node(body);
            }
            ("(", ")") => {
                self.push_word("open paren");
                self.write_node(body);
                self.push_word("close paren");
            }
            ("[", "]") => {
                self.push_word("open bracket");
                self.write_node(body);
                self.push_word("close bracket");
            }
            ("{", "}") => {
                self.push_word("set");
                self.write_node(body);
            }
            _ => {
                self.write_node(body);
            }
        }
    }

    fn write_accent(&mut self, kind: AccentKind, body: &MathNode) {
        match kind {
            AccentKind::Vec => {
                self.push_word("vector");
                self.write_node(body);
            }
            AccentKind::Overline => {
                self.push_word("overline");
                self.write_node(body);
            }
            AccentKind::Underline => {
                self.push_word("underline");
                self.write_node(body);
            }
            AccentKind::Hat | AccentKind::WideHat => {
                self.write_node(body);
                self.push_word("hat");
            }
            AccentKind::Bar => {
                self.write_node(body);
                self.push_word("bar");
            }
            AccentKind::Tilde | AccentKind::WideTilde => {
                self.write_node(body);
                self.push_word("tilde");
            }
            AccentKind::Dot => {
                self.write_node(body);
                self.push_word("dot");
            }
            AccentKind::Ddot => {
                self.write_node(body);
                self.push_word("double dot");
            }
        }
    }

    fn write_matrix(&mut self, env: MatrixEnv, rows: &[Vec<MathNode>]) {
        if rows.is_empty() {
            self.push_word("empty matrix");
            return;
        }
        match env {
            MatrixEnv::Cases => {
                self.push_word("piecewise");
                self.push_punct(":");
                for (r_idx, row) in rows.iter().enumerate() {
                    if r_idx > 0 {
                        self.push_punct(";");
                    }
                    if let Some(expr) = row.first() {
                        self.write_node(expr);
                    }
                    if let Some(cond) = row.get(1)
                        && !cond.is_empty()
                    {
                        self.push_punct(",");
                        self.write_node(cond);
                    }
                }
            }
            MatrixEnv::Aligned => {
                for (r_idx, row) in rows.iter().enumerate() {
                    if r_idx > 0 {
                        self.push_punct(";");
                    }
                    for cell in row {
                        self.write_node(cell);
                    }
                }
            }
            _ => {
                let nrows = rows.len();
                let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
                self.push_usize(nrows);
                self.push_word("by");
                self.push_usize(ncols);
                if matches!(env, MatrixEnv::VMatrix) {
                    self.push_word("determinant");
                } else {
                    self.push_word("matrix");
                }
                self.push_punct(":");
                for (r_idx, row) in rows.iter().enumerate() {
                    if r_idx > 0 {
                        self.push_punct(";");
                    }
                    self.push_word("row");
                    self.push_usize(r_idx + 1);
                    self.push_punct(":");
                    for (c_idx, cell) in row.iter().enumerate() {
                        if c_idx > 0 {
                            self.push_punct(",");
                        }
                        self.write_node(cell);
                    }
                }
            }
        }
    }

    fn push_usize(&mut self, mut value: usize) {
        if self.needs_space_before("0") {
            self.buf.push(' ');
        }
        let mut digits = [0u8; 20];
        let mut len = 0;
        if value == 0 {
            self.buf.push('0');
            return;
        }
        while value > 0 {
            digits[len] = b'0' + (value % 10) as u8;
            value /= 10;
            len += 1;
        }
        for i in (0..len).rev() {
            self.buf.push(digits[i] as char);
        }
    }
}

fn is_callable_head(node: &MathNode) -> bool {
    match node {
        MathNode::Ident(s) => matches!(s.as_str(), "f" | "g" | "h" | "p" | "q" | "P" | "F"),
        MathNode::Text(s) => spoken_for_glyph(s).is_some(),
        MathNode::Script { base, .. } => is_callable_head(base),
        _ => false,
    }
}

fn is_simple_atom(node: &MathNode) -> bool {
    matches!(
        node,
        MathNode::Number(_) | MathNode::Ident(_) | MathNode::Text(_)
    )
}

fn is_number_str(node: &MathNode, expected: &str) -> bool {
    matches!(node, MathNode::Number(n) if n == expected)
}

fn has_next_operand(items: &[MathNode], start: usize) -> bool {
    for item in items.get(start..).unwrap_or(&[]) {
        match item {
            MathNode::Space(_) => continue,
            MathNode::Operator(op) if matches!(op.as_str(), "=" | "," | ";" | ")" | "]") => {
                return false;
            }
            _ => return true,
        }
    }
    false
}

fn find_matching_paren(items: &[MathNode], open_idx: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, item) in items.iter().enumerate().skip(open_idx) {
        match item {
            MathNode::Operator(op) if op == "(" => depth += 1,
            MathNode::Operator(op) if op == ")" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}
