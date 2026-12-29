//! The printer's state and its low level output: indentation, spacing, statement ends and
//! source map positions.

use super::*;

/// The source map half of the printer's state. Absent unless a map was asked for.
pub(super) struct MapState {
    /// Emitted JavaScript name to the Rust name behind it. See [`program_to_string_mapped`].
    pub(super) names: BTreeMap<String, String>,
    /// The location the next statement will be mapped to, set by a [`Stmt::Loc`] marker.
    pub(super) pending: Option<Loc>,
    /// The location in effect, so that a run of statements from one line emits one mapping.
    pub(super) current: Option<Loc>,
    /// Whether the last mapping carried a name. A named mapping must not bleed onto the text after
    /// the identifier — Chrome reads the name of whatever mapping covers a variable — so the next
    /// mapping is emitted even when the location did not change (js_of_ocaml does the same).
    pub(super) named: bool,
    /// Mappings by *byte offset* into `out`, resolved to line and column once printing is done.
    pub(super) raw: Vec<(usize, Loc, Option<String>)>,
}

/// The rendering state: an output buffer and the current indentation depth.
pub(super) struct Printer {
    pub(super) out: String,
    pub(super) indent: usize,
    pub(super) maps: Option<MapState>,
    pub(super) style: Style,
}

/// Whether two characters that met in the output would read as one token, or as the start of a
/// comment, and so need a space between them.
///
/// js_of_ocaml's table (`js_output.ml`): two identifier characters fuse into one identifier, `//`
/// opens a comment, `--` and `++` are operators of their own, and `<!`/`-->` are the HTML comment
/// delimiters that a `<script>` body still honours.
pub(super) fn need_space(a: char, b: char) -> bool {
    let part_of_ident =
        |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$' || !c.is_ascii();
    if part_of_ident(a) && part_of_ident(b) {
        return true;
    }
    matches!((a, b), ('/', '/') | ('-', '-') | ('+', '+') | ('-', '>') | ('<', '!'))
}

/// Turns the byte offsets the printer recorded into generated line and column positions.
///
/// The offsets only ever increase, so one walk over the text serves all of them. Columns count
/// UTF-16 code units — a non-ASCII character in a string literal is one unit, an astral one is two
/// — because that is the unit the source map format and the browser's view of the file agree on.
pub(super) fn resolve_offsets(out: &str, raw: Vec<(usize, Loc, Option<String>)>) -> Vec<Mapping> {
    let mut mappings = Vec::with_capacity(raw.len());
    let mut cursor = 0usize;
    let mut line = 0u32;
    let mut col = 0u32;
    for (offset, loc, name) in raw {
        let offset = offset.min(out.len());
        while cursor < offset {
            // The text is UTF-8 and every offset the printer records is a character boundary, so
            // stepping by character is safe and the width in UTF-16 units is the character's.
            let Some(ch) = out[cursor..].chars().next() else {
                break;
            };
            cursor += ch.len_utf8();
            if ch == '\n' {
                line += 1;
                col = 0;
            } else {
                col += ch.len_utf16() as u32;
            }
        }
        mappings.push(Mapping { gen_line: line, gen_col: col, loc, name });
    }
    mappings
}

/// Writes a number as a JavaScript literal.
pub(super) fn write_number(out: &mut String, n: f64) {
    if n.is_nan() {
        out.push_str("NaN");
    } else if n.is_infinite() {
        out.push_str(if n > 0.0 { "Infinity" } else { "-Infinity" });
    } else if n == 0.0 && n.is_sign_negative() {
        out.push_str("-0");
    } else {
        // The `Display` impl for `f64` is the shortest form that round trips, and it never
        // uses exponent notation, so it is always a valid JavaScript literal.
        out.push_str(&n.to_string());
    }
}

/// Writes a number in compact mode using scientific notation (`1e6`, `25e4`, `1e-4`) whenever it
/// is strictly shorter and bit-for-bit identical upon IEEE-754 `f64` parsing.
pub(super) fn write_number_compact(out: &mut String, n: f64) {
    if !n.is_finite() || n == 0.0 {
        write_number(out, n);
        return;
    }
    let default = n.to_string();
    let (sign, mag) = match default.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", default.as_str()),
    };
    let mut best = default.clone();
    if let Some((whole, frac)) = mag.split_once('.') {
        if whole == "0" {
            let zeros = frac.bytes().take_while(|&b| b == b'0').count();
            if zeros >= 2 {
                let coeff = frac[zeros..].trim_end_matches('0');
                if !coeff.is_empty() {
                    let exp = zeros + coeff.len();
                    let cand = format!("{sign}{coeff}e-{exp}");
                    if cand.len() < best.len()
                        && cand.parse::<f64>().ok().is_some_and(|v| v.to_bits() == n.to_bits())
                    {
                        best = cand;
                    }
                }
            }
        }
    } else {
        let trailing = mag.bytes().rev().take_while(|&b| b == b'0').count();
        if trailing >= 3 {
            let coeff = &mag[..mag.len() - trailing];
            let cand = format!("{sign}{coeff}e{trailing}");
            if cand.len() < best.len()
                && cand.parse::<f64>().ok().is_some_and(|v| v.to_bits() == n.to_bits())
            {
                best = cand;
            }
        }
    }
    out.push_str(&best);
}

/// Writes a BigInt literal in compact mode using lowercase hexadecimal (`0x...n`) whenever it is
/// strictly shorter than the decimal spelling.
pub(super) fn write_bigint_compact(out: &mut String, digits: &str) {
    let (neg, body) = match digits.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, digits),
    };
    if body.len() >= 10
        && let Ok(mag) = body.parse::<u128>()
    {
        let hex = if neg { format!("-0x{mag:x}") } else { format!("0x{mag:x}") };
        if hex.len() < digits.len() {
            out.push_str(&hex);
            out.push('n');
            return;
        }
    }
    out.push_str(digits);
    out.push('n');
}

/// Writes a string as a double quoted JavaScript literal.
pub(super) fn write_js_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\u{b}' => out.push_str("\\v"),
            // Line separators terminate a string literal in older parsers.
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str("\\x");
                out.push(hex_digit((c as u32) >> 4));
                out.push(hex_digit(c as u32 & 0xf));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub(super) fn hex_digit(value: u32) -> char {
    char::from_digit(value, 16).unwrap_or('0')
}

impl Printer {
    pub(super) fn new(style: Style) -> Self {
        Printer {
            out: String::new(),
            indent: 0,
            maps: None,
            style,
        }
    }

    pub(super) fn compact(&self) -> bool {
        self.style == Style::Compact
    }

    /// Writes `text`, and the space after it that only readable output wants.
    ///
    /// The space is what separates a keyword from what follows it (`return x`, `case 1`); in
    /// compact output [`Printer::glue`] puts one back only where the two tokens would fuse.
    pub(super) fn spaced(&mut self, text: &str) {
        self.out.push_str(text);
        if !self.compact() {
            self.out.push(' ');
        }
    }

    /// Writes `text`, surrounded by the spaces that only readable output wants.
    pub(super) fn spaced_around(&mut self, text: &str) {
        if self.compact() {
            self.out.push_str(text);
        } else {
            self.out.push(' ');
            self.out.push_str(text);
            self.out.push(' ');
        }
    }

    /// Separates two tokens that met at `start` and must not fuse.
    ///
    /// Called *after* the second one is written, so the characters compared are the ones that
    /// actually ended up next to each other — the second token's first character is not knowable
    /// from its AST node (`-1`, `(a + b)`, `!0` all start differently). A no-op in readable output,
    /// where the space is already there.
    pub(super) fn glue(&mut self, start: usize) {
        if start == 0 || start >= self.out.len() {
            return;
        }
        let Some(before) = self.out[..start].chars().next_back() else {
            return;
        };
        let Some(after) = self.out[start..].chars().next() else {
            return;
        };
        if need_space(before, after) {
            self.out.insert(start, ' ');
        }
    }

    /// A newline, unless the style has none.
    pub(super) fn newline(&mut self) {
        if !self.compact() {
            self.out.push('\n');
        }
    }

    /// The `;` and the newline that end a statement.
    pub(super) fn end_stmt(&mut self) {
        self.out.push(';');
        self.newline();
    }

    /// Drops the `;` a compact block's last statement left behind: `{a=1;}` is `{a=1}`.
    ///
    /// Only ever called immediately before a `}`, where the grammar inserts the semicolon back.
    pub(super) fn drop_final_semi(&mut self) {
        if self.compact() && self.out.ends_with(';') {
            self.out.pop();
        }
    }

    /// The precedence an expression is printed at, which the style can change.
    ///
    /// `true` is a primary expression but `!0` is a unary one, so `x.f` over a boolean has to gain
    /// the parentheses it did not need. Nothing in this backend writes that, and the printer is
    /// still the wrong place to be lucky.
    pub(super) fn prec_of(&self, expr: &Expr) -> u8 {
        if self.compact() {
            if matches!(expr, Expr::Bool(_) | Expr::Undefined) {
                return PREC_UNARY;
            }
            if let Expr::Array(items) = expr
                && super::exprs::compact_array_fill(items).is_some()
            {
                return PREC_CALL;
            }
        }
        expr.prec()
    }

    /// Opens a mapping for the statement about to be printed at the current offset.
    ///
    /// A marker that repeats the location already in effect emits nothing: a run of statements
    /// lowered from one Rust line is one stepping stop, not one per statement.
    pub(super) fn map_stmt(&mut self) {
        let offset = self.out.len();
        let Some(state) = &mut self.maps else { return };
        let Some(loc) = state.pending.take() else { return };
        if state.current.as_ref() == Some(&loc) && !state.named {
            return;
        }
        state.raw.push((offset, loc.clone(), None));
        state.current = Some(loc);
        state.named = false;
    }

    /// Writes a declared name, mapping it to the Rust name it stands for when one is known.
    pub(super) fn declared_name(&mut self, name: &str) {
        let offset = self.out.len();
        self.out.push_str(name);
        let after = self.out.len();
        self.name_mapping(name, offset, after);
    }

    /// Records a mapping naming `name` over the output range `offset..after`.
    ///
    /// A debugger reads the name off whatever mapping covers the identifier, so the range is
    /// closed with a nameless mapping — otherwise the name would go on describing the initializer,
    /// or the parameter list, that follows it.
    pub(super) fn name_mapping(&mut self, name: &str, offset: usize, after: usize) {
        let Some(state) = &mut self.maps else { return };
        let (Some(loc), Some(original)) = (state.current.clone(), state.names.get(name)) else {
            return;
        };
        state.raw.push((offset, loc.clone(), Some(original.clone())));
        state.raw.push((after, loc, None));
        state.named = false;
    }

    pub(super) fn write_indent(&mut self) {
        if self.compact() {
            return;
        }
        for _ in 0..self.indent {
            self.out.push_str("  ");
        }
    }
}
