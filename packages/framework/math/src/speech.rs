//! Spoken-text English generator for screen readers (VoiceOver, TalkBack, NVDA, Orca, ARIA).

use crate::ast::{AccentKind, MathNode, MatrixEnv};
use crate::parser::parse_math;
use crate::symbols::{lookup_named_function, spoken_for_glyph};

/// Converts a parsed [`MathNode`] into natural, unambiguous spoken English for screen readers.
#[must_use]
pub fn math_to_spoken_text(node: &MathNode) -> String {
    if matches!(node, MathNode::Row(items) if items.is_empty()) {
        return String::new();
    }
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
    let mut writer = SpeechWriter {
        buf: out,
        prev_was_operand: false,
    };
    writer.write_node(node);
}

struct SpeechWriter<'a> {
    buf: &'a mut String,
    prev_was_operand: bool,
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
            MathNode::Number(n) => {
                self.push_word(n);
                self.prev_was_operand = true;
            }
            MathNode::Ident(id) => {
                if let Some(spoken) = spoken_for_glyph(id) {
                    self.push_word(spoken);
                } else {
                    self.push_word(id);
                }
                self.prev_was_operand = true;
            }
            MathNode::Operator(op) => {
                if op == "-" || op == "−" {
                    if self.prev_was_operand {
                        self.push_word("minus");
                    } else {
                        self.push_word("negative");
                    }
                    self.prev_was_operand = false;
                } else if op == "⊥" {
                    self.push_word("perpendicular to");
                    self.prev_was_operand = false;
                } else {
                    if let Some(spoken) = spoken_for_glyph(op) {
                        self.push_word(spoken);
                    } else {
                        self.push_word(op);
                    }
                    self.prev_was_operand = is_postfix_or_close_op(op);
                }
            }
            MathNode::Text(text) => {
                if text == "⊥" {
                    self.push_word("bottom");
                    self.prev_was_operand = true;
                } else if let Some(spoken) = spoken_for_glyph(text) {
                    self.push_word(spoken);
                    self.prev_was_operand = lookup_named_function(text).is_none();
                } else {
                    self.push_word(text);
                    self.prev_was_operand = true;
                }
            }
            MathNode::Frac { num, den, has_rule, .. } => {
                if !*has_rule {
                    let simple = is_simple_atom(num) && is_simple_atom(den);
                    if !simple {
                        self.push_word("binomial");
                    }
                    self.prev_was_operand = false;
                    self.write_node(num);
                    self.push_word("choose");
                    self.prev_was_operand = false;
                    self.write_node(den);
                    if !simple {
                        self.push_word("end binomial");
                    }
                } else if is_simple_atom(num) && is_simple_atom(den) {
                    self.prev_was_operand = false;
                    self.write_node(num);
                    self.push_word("over");
                    self.prev_was_operand = false;
                    self.write_node(den);
                } else {
                    self.push_word("fraction with numerator");
                    self.prev_was_operand = false;
                    self.write_node(num);
                    self.push_punct(",");
                    self.push_word("over denominator");
                    self.prev_was_operand = false;
                    self.write_node(den);
                    self.push_punct(",");
                    self.push_word("end fraction");
                }
                self.prev_was_operand = true;
            }
            MathNode::Sqrt { index, radicand } => {
                match index.as_deref() {
                    None => self.push_word("square root of"),
                    Some(idx) if is_number_str(idx, "2") => self.push_word("square root of"),
                    Some(idx) if is_number_str(idx, "3") => self.push_word("cube root of"),
                    Some(idx) => {
                        self.prev_was_operand = false;
                        self.write_node(idx);
                        self.push_punct("-th");
                        self.push_word("root of");
                    }
                }
                self.prev_was_operand = false;
                self.write_node(radicand);
                if !is_simple_atom(radicand) {
                    self.push_word("end root");
                }
                self.prev_was_operand = true;
            }
            MathNode::Script { base, sup, sub } => {
                if let MathNode::Delimited { left, right, body } = base.as_ref()
                    && left.is_empty()
                    && right == "|"
                    && (sub.is_some() || sup.is_some())
                {
                    self.prev_was_operand = false;
                    self.write_node(body);
                    match (sub.as_deref(), sup.as_deref()) {
                        (Some(lo), Some(hi)) => {
                            self.push_word("evaluated from");
                            self.prev_was_operand = false;
                            self.write_node(lo);
                            self.push_word("to");
                            self.prev_was_operand = false;
                            self.write_node(hi);
                        }
                        (Some(lo), None) => {
                            self.push_word("evaluated at");
                            self.prev_was_operand = false;
                            self.write_node(lo);
                        }
                        (None, Some(hi)) => {
                            self.push_word("evaluated at");
                            self.prev_was_operand = false;
                            self.write_node(hi);
                        }
                        (None, None) => {}
                    }
                    self.prev_was_operand = true;
                    return;
                }
                self.write_node(base);
                self.write_scripts(sub.as_deref(), sup.as_deref());
                self.prev_was_operand = true;
            }
            MathNode::BigOp {
                symbol,
                name,
                lower,
                upper,
                ..
            } => {
                let spoken_name = if name.is_empty() { symbol.as_str() } else { *name };
                self.push_word(spoken_name);
                if let Some(lo) = lower {
                    self.push_word("from");
                    self.prev_was_operand = false;
                    self.write_node(lo);
                }
                if let Some(hi) = upper {
                    self.push_word("to");
                    self.prev_was_operand = false;
                    self.write_node(hi);
                }
                self.prev_was_operand = false;
            }
            MathNode::Delimited { left, right, body } => {
                self.write_delimited(left, right, body);
                self.prev_was_operand = true;
            }
            MathNode::Accent { kind, body } => {
                self.write_accent(*kind, body);
                self.prev_was_operand = true;
            }
            MathNode::Matrix { env, rows } => {
                self.write_matrix(*env, rows);
                self.prev_was_operand = true;
            }
            MathNode::Styled { body, .. } | MathNode::Colored { body, .. } => {
                self.write_node(body);
            }
            MathNode::Space(_) => {}
        }
    }

    fn write_scripts(&mut self, sub: Option<&MathNode>, sup: Option<&MathNode>) {
        if let Some(sub_node) = sub {
            self.push_word("sub");
            self.prev_was_operand = false;
            self.write_node(sub_node);
            if !is_simple_atom(sub_node) {
                self.push_word("end sub");
            }
        }
        if let Some(sup_node) = sup {
            self.write_superscript(sup_node);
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
                self.prev_was_operand = false;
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
            self.prev_was_operand = false;
            self.write_node(body);
            self.prev_was_operand = true;
            return Some(idx + 2);
        }
        if let MathNode::Script { base, sup, sub } = next
            && let MathNode::Delimited { left, right, body } = base.as_ref()
            && left == "("
            && right == ")"
        {
            self.write_node(&items[idx]);
            self.push_word("of");
            self.prev_was_operand = false;
            self.write_node(body);
            self.write_scripts(sub.as_deref(), sup.as_deref());
            self.prev_was_operand = true;
            return Some(idx + 2);
        }
        if matches!(next, MathNode::Operator(op) if op == "(") {
            let close = find_matching_paren(items, idx + 1)?;
            self.write_node(&items[idx]);
            self.push_word("of");
            self.prev_was_operand = false;
            self.write_row(&items[idx + 2..close]);
            if let MathNode::Script { sup, sub, .. } = &items[close] {
                self.write_scripts(sub.as_deref(), sup.as_deref());
            }
            self.prev_was_operand = true;
            return Some(close + 1);
        }
        None
    }

    fn write_superscript(&mut self, sup: &MathNode) {
        if is_number_str(sup, "2") {
            self.push_word("squared");
        } else if is_number_str(sup, "3") {
            self.push_word("cubed");
        } else if let MathNode::Operator(s) = sup
            && !s.is_empty()
            && s.chars().all(|c| c == '′')
        {
            let count = s.chars().count();
            match count {
                1 => self.push_word("prime"),
                2 => self.push_word("double prime"),
                3 => self.push_word("triple prime"),
                n => {
                    self.push_usize(n);
                    self.push_word("prime");
                }
            }
        } else {
            self.push_word("to the power of");
            self.prev_was_operand = false;
            self.write_node(sup);
            if !is_simple_atom(sup) {
                self.push_word("end power");
            }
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
                self.prev_was_operand = false;
                self.write_node(body);
                self.push_word("end absolute value");
            }
            ("‖", "‖") => {
                self.push_word("norm of");
                self.prev_was_operand = false;
                self.write_node(body);
                self.push_word("end norm");
            }
            ("⌊", "⌋") => {
                self.push_word("floor of");
                self.prev_was_operand = false;
                self.write_node(body);
                self.push_word("end floor");
            }
            ("⌈", "⌉") => {
                self.push_word("ceiling of");
                self.prev_was_operand = false;
                self.write_node(body);
                self.push_word("end ceiling");
            }
            ("⟨", "⟩") => {
                self.push_word("inner product");
                self.prev_was_operand = false;
                self.write_node(body);
                self.push_word("end inner product");
            }
            ("(", ")") => {
                self.push_word("open paren");
                self.prev_was_operand = false;
                self.write_node(body);
                self.push_word("close paren");
            }
            ("[", "]") => {
                self.push_word("open bracket");
                self.prev_was_operand = false;
                self.write_node(body);
                self.push_word("close bracket");
            }
            ("{", "}") => {
                self.push_word("set");
                self.prev_was_operand = false;
                self.write_node(body);
                self.push_word("end set");
            }
            _ => {
                if !left.is_empty() {
                    self.push_word(spoken_delimiter(left));
                }
                self.prev_was_operand = false;
                self.write_node(body);
                if !right.is_empty() {
                    self.push_word(spoken_delimiter(right));
                }
            }
        }
    }

    fn write_accent(&mut self, kind: AccentKind, body: &MathNode) {
        self.prev_was_operand = false;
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
                    let mut wrote_cell = false;
                    for (c_idx, cell) in row.iter().enumerate() {
                        if c_idx > 0 && cell.is_empty() {
                            continue;
                        }
                        if wrote_cell {
                            self.push_punct(",");
                        }
                        self.prev_was_operand = false;
                        self.write_node(cell);
                        wrote_cell = true;
                    }
                }
            }
            MatrixEnv::Aligned => {
                for (r_idx, row) in rows.iter().enumerate() {
                    if r_idx > 0 {
                        self.push_punct(";");
                    }
                    self.prev_was_operand = false;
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
                        self.prev_was_operand = false;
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

fn spoken_delimiter(delim: &str) -> &str {
    match delim {
        "(" => "open paren",
        ")" => "close paren",
        "[" => "open bracket",
        "]" => "close bracket",
        "{" => "open brace",
        "}" => "close brace",
        "|" => "vertical bar",
        "‖" => "double bar",
        "⟨" => "open angle",
        "⟩" => "close angle",
        "⌊" => "open floor",
        "⌋" => "close floor",
        "⌈" => "open ceiling",
        "⌉" => "close ceiling",
        "/" => "slash",
        "\\" => "backslash",
        other => spoken_for_glyph(other).unwrap_or(other),
    }
}

fn is_postfix_or_close_op(op: &str) -> bool {
    matches!(
        op,
        ")" | "]" | "}" | "⟩" | "⌋" | "⌉" | "!" | "°"
    ) || (!op.is_empty() && op.chars().all(|c| c == '′'))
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
            MathNode::Script { base, .. }
                if matches!(base.as_ref(), MathNode::Operator(op) if op == ")") =>
            {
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
