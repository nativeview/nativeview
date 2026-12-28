//! String literal unescaping and interpolation analyzer distinguishing static literals,
//! reactive interpolations, and local eager formatting.

use crate::SyntaxError;
use crate::lexer::{Lex, LexTables};

/// Syntactic shape of one `{...}` interpolation expression inside a `view!` string literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterpSlotKind {
    /// Positional placeholder (`{}` or `{0}`).
    Positional,
    /// Single Rust identifier (`{count}`, `{base_id}`).
    SimpleIdent,
    /// Field access or method call rooted at an identifier (`{count.get()}`, `{user.name}`).
    FieldOrCall,
    /// Any compound Rust expression (`{a + b}`, `{if ok { "yes" } else { "no" }}`).
    ArbitraryExpr,
}

/// One parsed `{expr[:spec]}` interpolation slot inside an [`InterpolatedString`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterpSlot {
    /// Trimmed expression text inside `{...}` (empty for `{}`).
    pub expr: String,
    /// Optional Rust format specifier after a single `:` (e.g. `".2"` or `"?"`).
    pub format_spec: Option<String>,
    /// Leading root identifier of `expr` when it starts with an identifier (e.g. `"count"` for
    /// `"count"` or `"count.get()"`).
    pub ident_root: Option<String>,
    /// Syntactic shape of `expr`.
    pub kind: InterpSlotKind,
}

/// Returns `true` when `expr` syntactically invokes a reactive read accessor (`.get()`,
/// `.try_get()`, `.read()`, `.try_read()`, `.borrow()`, `.len()`, `.is_empty()`, `.generation()`,
/// `.with(`, or `.with_view(`) on token sequences, ignoring string/char literals and comments.
pub fn expr_has_reactive_read_call(expr: &str) -> bool {
    let Ok(tables) = LexTables::tokenize(expr) else {
        return false;
    };
    lex_has_reactive_read_call(&tables.lex(expr))
}

impl InterpSlot {
    /// Returns `true` when `expr` syntactically invokes a reactive read accessor on token
    /// sequences, ignoring string/char literals and comments.
    pub fn has_reactive_read_call(&self) -> bool {
        expr_has_reactive_read_call(&self.expr)
    }
}

fn lex_has_reactive_read_call(lex: &Lex<'_>) -> bool {
    let n = lex.len();
    for i in 0..n {
        if !lex.is_punct(i, b'.') || i + 2 >= n {
            continue;
        }
        let Some(method) = lex.ident(i + 1) else {
            continue;
        };
        if !lex.is_punct(i + 2, b'(') {
            continue;
        }
        match method {
            "get" | "try_get" | "read" | "try_read" | "borrow" | "len" | "is_empty"
            | "generation" => {
                if lex.close(i + 2) == i + 3 {
                    return true;
                }
            }
            "with" | "with_view" => return true,
            _ => {}
        }
    }
    false
}

/// Returns `true` when `ident` is a strict or reserved Rust keyword.
pub fn is_rust_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "as" | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
    )
}

/// Segment of an [`InterpolatedString`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InterpPart {
    /// Static unescaped text fragment.
    Literal(String),
    /// Dynamic `{...}` interpolation slot.
    Expr(InterpSlot),
}

/// High-level lowering classification for a string literal in `view!`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterpClassification {
    /// Pure static literal (zero interpolations): lower to `Cow::Borrowed("...")`.
    Static,
    /// Captures at least one reactive binding or read call: lower to reactive `TextProp` closure.
    Reactive,
    /// Interpolates only non-reactive local bindings / positional formatting: format eagerly at mount.
    LocalFormat,
}

/// Parsed dynamic string template containing at least one `{...}` interpolation slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterpolatedString {
    /// Unescaped string contents before format-brace parsing.
    pub unescaped: String,
    /// Ordered literal and interpolation segments.
    pub parts: Vec<InterpPart>,
}

impl InterpolatedString {
    /// Iterates over every [`InterpSlot`] in source order.
    pub fn slots(&self) -> impl Iterator<Item = &InterpSlot> {
        self.parts.iter().filter_map(|p| match p {
            InterpPart::Expr(slot) => Some(slot),
            InterpPart::Literal(_) => None,
        })
    }

    /// Classifies this interpolated string given a predicate identifying reactive handle identifiers
    /// (such as `Signal`, `ReadSignal`, `Memo`, `FieldSignal`, `CopyProp`, `SharedSignal`).
    ///
    /// A string is [`InterpClassification::Reactive`] if any slot invokes a reactive read method
    /// (`.get()`, `.read()`, `.try_read()`, `.with(...)`, `.with_view(...)`, `.borrow()`) OR
    /// references any non-keyword identifier (not preceded by `.` or `::`) where
    /// `is_reactive_ident(ident)` returns `true`; otherwise [`InterpClassification::LocalFormat`].
    pub fn classify_with_reactive(
        &self,
        is_reactive_ident: impl Fn(&str) -> bool,
    ) -> InterpClassification {
        let mut saw_slot = false;
        for slot in self.slots() {
            saw_slot = true;
            if let Ok(tables) = LexTables::tokenize(&slot.expr) {
                let lex = tables.lex(&slot.expr);
                if lex_has_reactive_read_call(&lex) {
                    return InterpClassification::Reactive;
                }
                for i in 0..lex.len() {
                    let Some(ident) = lex.ident(i) else {
                        continue;
                    };
                    if is_rust_keyword(ident) {
                        continue;
                    }
                    if i > 0 && lex.is_punct(i - 1, b'.') {
                        continue;
                    }
                    if i >= 2 && lex.is_punct(i - 1, b':') && lex.is_punct(i - 2, b':') {
                        continue;
                    }
                    if is_reactive_ident(ident) {
                        return InterpClassification::Reactive;
                    }
                }
            } else if let Some(root) = slot.ident_root.as_deref()
                && is_reactive_ident(root)
            {
                return InterpClassification::Reactive;
            }
        }
        if saw_slot {
            InterpClassification::LocalFormat
        } else {
            InterpClassification::Static
        }
    }

    /// Builds a Rust `format!` template string and ordered argument expressions (for non-positional
    /// slots), escaping literal `{` / `}` back to `{{` / `}}`.
    pub fn format_args_template(&self) -> (String, Vec<&str>) {
        let mut fmt_str = String::with_capacity(self.unescaped.len());
        let mut args = Vec::new();
        for part in &self.parts {
            match part {
                InterpPart::Literal(lit) => {
                    for ch in lit.chars() {
                        match ch {
                            '{' => fmt_str.push_str("{{"),
                            '}' => fmt_str.push_str("}}"),
                            other => fmt_str.push(other),
                        }
                    }
                }
                InterpPart::Expr(slot) => {
                    fmt_str.push('{');
                    if slot.kind == InterpSlotKind::Positional {
                        fmt_str.push_str(&slot.expr);
                    } else {
                        args.push(slot.expr.as_str());
                    }
                    if let Some(ref spec) = slot.format_spec {
                        fmt_str.push(':');
                        fmt_str.push_str(spec);
                    }
                    fmt_str.push('}');
                }
            }
        }
        (fmt_str, args)
    }
}

/// Complete analysis of a Rust string literal appearing in `view!` (bare text child or `Text(...)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StringAnalysis {
    /// Static interpolation-free literal (`{{`/`}}` unescaped to `{`/`}`).
    Static(String),
    /// Dynamic string containing one or more `{...}` interpolation slots.
    Dynamic(InterpolatedString),
}

impl StringAnalysis {
    /// Returns `true` when this literal contains no `{...}` interpolation slots.
    #[inline]
    pub fn is_static(&self) -> bool {
        matches!(self, Self::Static(_))
    }

    /// Borrows the unescaped static string if this literal has no interpolations.
    #[inline]
    pub fn as_static(&self) -> Option<&str> {
        match self {
            Self::Static(s) => Some(s.as_str()),
            Self::Dynamic(_) => None,
        }
    }

    /// Borrows the parsed [`InterpolatedString`] if this literal contains interpolations.
    #[inline]
    pub fn as_dynamic(&self) -> Option<&InterpolatedString> {
        match self {
            Self::Static(_) => None,
            Self::Dynamic(d) => Some(d),
        }
    }

    /// Classifies this literal into [`InterpClassification::Static`],
    /// [`InterpClassification::Reactive`], or [`InterpClassification::LocalFormat`].
    pub fn classify_with_reactive(
        &self,
        is_reactive_ident: impl Fn(&str) -> bool,
    ) -> InterpClassification {
        match self {
            Self::Static(_) => InterpClassification::Static,
            Self::Dynamic(d) => d.classify_with_reactive(is_reactive_ident),
        }
    }
}

/// Unescapes a Rust normal (`"..."`) or raw (`r#"..."#`) string literal and analyzes any `{...}`
/// format interpolations.
pub fn analyze_string_literal(raw: &str, is_raw: bool) -> Result<StringAnalysis, SyntaxError> {
    let unescaped = unescape_rust_string(raw, is_raw)?;
    analyze_unescaped_template(&unescaped)
}

/// Analyzes an already-unescaped string for `{...}` interpolations vs escaped `{{`/`}}` braces.
pub fn analyze_unescaped_template(s: &str) -> Result<StringAnalysis, SyntaxError> {
    let bytes = s.as_bytes();
    let mut parts = Vec::new();
    let mut lit_buf = String::new();
    let mut has_interp = false;
    let mut i = 0usize;

    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                if bytes.get(i + 1) == Some(&b'{') {
                    lit_buf.push('{');
                    i += 2;
                    continue;
                }
                if !lit_buf.is_empty() {
                    parts.push(InterpPart::Literal(core::mem::take(&mut lit_buf)));
                }
                let start = i + 1;
                let close = find_matching_interp_close(s, start)
                    .ok_or_else(|| SyntaxError::new(i, "unclosed `{` in string interpolation"))?;
                let inner = &s[start..close];
                let slot = parse_interp_slot(inner, i)?;
                parts.push(InterpPart::Expr(slot));
                has_interp = true;
                i = close + 1;
            }
            b'}' => {
                if bytes.get(i + 1) == Some(&b'}') {
                    lit_buf.push('}');
                    i += 2;
                    continue;
                }
                return Err(SyntaxError::new(
                    i,
                    "unmatched `}` in string interpolation (use `}}` for a literal brace)",
                ));
            }
            _ => {
                let ch = s[i..]
                    .chars()
                    .next()
                    .ok_or_else(|| SyntaxError::new(i, "invalid UTF-8 boundary"))?;
                lit_buf.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    if !has_interp {
        return Ok(StringAnalysis::Static(lit_buf));
    }
    if !lit_buf.is_empty() {
        parts.push(InterpPart::Literal(lit_buf));
    }
    Ok(StringAnalysis::Dynamic(InterpolatedString {
        unescaped: s.to_owned(),
        parts,
    }))
}

/// Unescapes a Rust normal (`"..."`) or raw (`r#"..."#`) string literal into its runtime value,
/// normalizing bare `\r\n` line endings to `\n` per the Rust Reference.
pub fn unescape_rust_string(raw: &str, is_raw: bool) -> Result<String, SyntaxError> {
    if is_raw {
        let open = raw
            .find('"')
            .ok_or_else(|| SyntaxError::new(0, "unterminated raw string literal"))?;
        let close = raw
            .rfind('"')
            .ok_or_else(|| SyntaxError::new(0, "unterminated raw string literal"))?;
        if close <= open {
            return Err(SyntaxError::new(0, "unterminated raw string literal"));
        }
        let body = &raw[open + 1..close];
        return Ok(if body.contains("\r\n") {
            body.replace("\r\n", "\n")
        } else {
            body.to_owned()
        });
    }
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| SyntaxError::new(0, "unterminated string literal"))?;
    if !inner.contains('\\') {
        return Ok(if inner.contains("\r\n") {
            inner.replace("\r\n", "\n")
        } else {
            inner.to_owned()
        });
    }

    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' && chars.peek() == Some(&'\n') {
            chars.next();
            out.push('\n');
            continue;
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars
            .next()
            .ok_or_else(|| SyntaxError::new(0, "trailing backslash escape in string literal"))?
        {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '\'' => out.push('\''),
            '\n' | '\r' => {
                while chars
                    .next_if(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
                    .is_some()
                {}
            }
            'x' => {
                let hi = chars.next().and_then(|c| c.to_digit(16));
                let lo = chars.next().and_then(|c| c.to_digit(16));
                let (Some(hi), Some(lo)) = (hi, lo) else {
                    return Err(SyntaxError::new(0, "invalid \\x escape in string literal"));
                };
                let byte = hi * 16 + lo;
                if byte > 0x7F {
                    return Err(SyntaxError::new(
                        0,
                        "non-ASCII \\x escape in UTF-8 string literal",
                    ));
                }
                out.push(char::from(byte as u8));
            }
            'u' => {
                if chars.next() != Some('{') {
                    return Err(SyntaxError::new(0, "expected `{` after \\u escape"));
                }
                let (mut code, mut digits) = (0u32, 0u32);
                loop {
                    match chars.next() {
                        Some('}') if digits > 0 => break,
                        Some('_') if digits > 0 => {}
                        Some(c) if digits < 6 => {
                            let d = c.to_digit(16).ok_or_else(|| {
                                SyntaxError::new(0, "invalid hex digit in \\u{...} escape")
                            })?;
                            code = code * 16 + d;
                            digits += 1;
                        }
                        _ => {
                            return Err(SyntaxError::new(0, "invalid \\u{...} unicode escape"));
                        }
                    }
                }
                let scalar = char::from_u32(code)
                    .ok_or_else(|| SyntaxError::new(0, "invalid unicode scalar in \\u{...}"))?;
                out.push(scalar);
            }
            _ => {
                return Err(SyntaxError::new(
                    0,
                    "unknown escape sequence in string literal",
                ));
            }
        }
    }
    Ok(out)
}

fn find_matching_interp_close(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = start;
    let mut depth = 1u32;
    while i < bytes.len() {
        match Lex::try_skip_literal(bytes, i) {
            Ok(Some(end)) => {
                i = end;
                continue;
            }
            Err(_) => return None,
            Ok(None) => {}
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_interp_slot(inner: &str, offset: usize) -> Result<InterpSlot, SyntaxError> {
    let (raw_expr, spec) = split_format_spec(inner);
    let expr = raw_expr.trim();
    if expr.is_empty() || expr.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(InterpSlot {
            expr: expr.to_owned(),
            format_spec: spec.map(str::to_owned),
            ident_root: None,
            kind: InterpSlotKind::Positional,
        });
    }
    if is_single_ident(expr) {
        return Ok(InterpSlot {
            expr: expr.to_owned(),
            format_spec: spec.map(str::to_owned),
            ident_root: Some(expr.to_owned()),
            kind: InterpSlotKind::SimpleIdent,
        });
    }
    let root = leading_ident(expr).map(str::to_owned);
    let kind = if let Some(ref r) = root {
        let rest = expr[r.len()..].trim_start();
        if rest.starts_with('.') || rest.starts_with('(') {
            InterpSlotKind::FieldOrCall
        } else {
            InterpSlotKind::ArbitraryExpr
        }
    } else if !expr.is_empty() {
        InterpSlotKind::ArbitraryExpr
    } else {
        return Err(SyntaxError::new(offset, "empty interpolation expression"));
    };
    Ok(InterpSlot {
        expr: expr.to_owned(),
        format_spec: spec.map(str::to_owned),
        ident_root: root,
        kind,
    })
}

/// Splits `expr:spec` on the first depth-0 single `:` (ignoring `::` path separators, normal/raw
/// strings, and character literals).
fn split_format_spec(inner: &str) -> (&str, Option<&str>) {
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    let mut paren = 0u32;
    let mut bracket = 0u32;
    let mut brace = 0u32;
    while i < bytes.len() {
        match Lex::try_skip_literal(bytes, i) {
            Ok(Some(end)) => {
                i = end;
                continue;
            }
            Err(_) => return (inner, None),
            Ok(None) => {}
        }
        match bytes[i] {
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b'{' => brace += 1,
            b'}' => brace = brace.saturating_sub(1),
            b':' if paren == 0 && bracket == 0 && brace == 0 => {
                if bytes.get(i + 1) == Some(&b':') {
                    i += 2;
                    continue;
                }
                return (&inner[..i], Some(&inner[i + 1..]));
            }
            _ => {}
        }
        i += 1;
    }
    (inner, None)
}

fn leading_ident(s: &str) -> Option<&str> {
    let mut chars = s.char_indices();
    let (_, first) = chars.next()?;
    if !(first.is_alphabetic() || first == '_') {
        return None;
    }
    let mut end = first.len_utf8();
    for (idx, ch) in chars {
        if ch.is_alphanumeric() || ch == '_' {
            end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    Some(&s[..end])
}

fn is_single_ident(s: &str) -> bool {
    leading_ident(s) == Some(s)
}
