//! Flat token streams for [`super`]: one [`Token`] per identifier, literal, operator or opaque
//! region, each a slice of the source, plus the partner index of every bracket.
//!
//! Rust is lexed by `proc_macro2` (exact literals, lifetimes and nesting): doc comments and
//! `#[cfg(test)]` items are dropped, and a `macro_rules!` body is one opaque token, so the
//! `fn $name(..)` templates inside never read as definitions. Every other language is lexed
//! from the comment / literal spans of [`crate::source_lexer::lex_spans`] (the lexer `strip`
//! uses): comments vanish, each literal stays one verbatim token, and a C-family / C#
//! preprocessor line is one opaque token, so `#if` structure is part of a body's hash.

use std::str::FromStr;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};

use crate::is_cfg_test_attr_tokens;
use crate::source_lexer::{lex_spans, Lang, RustPositions, SpanKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ident,
    /// String, char, regex and number literals.
    Literal,
    Punct,
    /// A preprocessor line or a `macro_rules!` body.
    Opaque,
}

#[derive(Clone, Copy, Debug)]
pub struct Token<'a> {
    pub text: &'a str,
    pub kind: Kind,
    /// Byte offset in the source.
    pub offset: u32,
}

/// Multi-character operators lexed as one token, longest first. `<<` / `>>` stay two tokens:
/// they close generics as often as they shift.
const OPERATORS: &[&str] = &[
    "...", "..=", "..<", "===", "!==", "::", "->", "=>", "==", "!=", "<=", ">=", "&&", "||", "?.", "??", "?:", "..",
    "+=", "-=", "*=", "/=", "%=", "^=", "&=", "|=", "++", "--",
];

fn op_len(rest: &[u8]) -> usize {
    OPERATORS.iter().find(|op| rest.starts_with(op.as_bytes())).map_or(1, |op| op.len())
}

const NO_PARTNER: u32 = u32::MAX;

/// The tokens of one file.
pub struct Tokens<'a> {
    pub toks: Vec<Token<'a>>,
    /// Index of the matching bracket of every `(` `[` `{` `)` `]` `}`, else [`NO_PARTNER`].
    partner: Vec<u32>,
}

impl<'a> Tokens<'a> {
    /// `None` when a Rust file does not lex.
    pub fn new(lang: Lang, text: &'a str) -> Option<Self> {
        let toks = if lang == Lang::Rust { rust_tokens(text)? } else { lexed_tokens(lang, text) };
        let partner = pair(&toks);
        Some(Self { toks, partner })
    }

    pub fn len(&self) -> usize {
        self.toks.len()
    }

    /// The text of token `i`; empty past either end.
    pub fn text(&self, i: usize) -> &'a str {
        self.toks.get(i).map_or("", |t| t.text)
    }

    /// The text of the token before `i`; empty at the start.
    pub fn prev(&self, i: usize) -> &'a str {
        i.checked_sub(1).map_or("", |p| self.text(p))
    }

    pub fn is(&self, i: usize, text: &str) -> bool {
        self.text(i) == text
    }

    pub fn kind(&self, i: usize) -> Option<Kind> {
        self.toks.get(i).map(|t| t.kind)
    }

    pub fn is_ident(&self, i: usize) -> bool {
        self.kind(i) == Some(Kind::Ident)
    }

    pub fn partner(&self, i: usize) -> Option<usize> {
        self.partner.get(i).filter(|&&p| p != NO_PARTNER).map(|&p| p as usize)
    }

    /// Past the `<…>` opening at `i` (brackets inside skipped whole); `i` itself when no `<`
    /// opens there, `None` when it never closes before a `;`, `{` or `}`.
    pub fn skip_angles(&self, i: usize) -> Option<usize> {
        if !self.is(i, "<") {
            return Some(i);
        }
        let mut depth = 0usize;
        let mut k = i;
        while k < self.len() {
            match self.text(k) {
                "<" => depth += 1,
                ">" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k + 1);
                    }
                }
                "(" | "[" => k = self.partner(k)?,
                ";" | "{" | "}" => return None,
                _ => {}
            }
            k += 1;
        }
        None
    }

    /// The `<` matching the `>` at `i`, walking back.
    pub fn angle_open_back(&self, i: usize) -> Option<usize> {
        let mut depth = 0usize;
        let mut k = i;
        loop {
            match self.text(k) {
                ">" => depth += 1,
                "<" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                ")" | "]" => k = self.partner(k)?,
                ";" | "{" | "}" => return None,
                _ => {}
            }
            k = k.checked_sub(1)?;
        }
    }
}

fn pair(toks: &[Token<'_>]) -> Vec<u32> {
    let mut partner = vec![NO_PARTNER; toks.len()];
    let mut stack: Vec<(usize, &str)> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if t.kind != Kind::Punct {
            continue;
        }
        let open = match t.text {
            "(" | "[" | "{" => {
                stack.push((i, t.text));
                continue;
            }
            ")" => "(",
            "]" => "[",
            "}" => "{",
            _ => continue,
        };
        // An unbalanced close (an `#if` branch) pairs with the nearest matching opener.
        if let Some(pos) = stack.iter().rposition(|&(_, o)| o == open) {
            let o = stack[pos].0;
            stack.truncate(pos);
            partner[o] = i as u32;
            partner[i] = o as u32;
        }
    }
    partner
}

// ---------------------------------------------------------------------------------------------
// Rust

fn rust_tokens(text: &str) -> Option<Vec<Token<'_>>> {
    let stream = TokenStream::from_str(text).ok()?;
    let mut flat = RustFlat { text, at: RustPositions::new(text), toks: Vec::with_capacity(text.len() / 5) };
    flat.flatten(stream);
    Some(flat.toks)
}

struct RustFlat<'a> {
    text: &'a str,
    at: RustPositions<'a>,
    toks: Vec<Token<'a>>,
}

impl<'a> RustFlat<'a> {
    fn push_range(&mut self, (start, end): (usize, usize), kind: Kind) {
        if let Some(text) = self.text.get(start..end) {
            self.toks.push(Token { text, kind, offset: start as u32 });
        }
    }

    fn flatten(&mut self, stream: TokenStream) {
        let tts: Vec<TokenTree> = stream.into_iter().collect();
        let mut i = 0;
        while i < tts.len() {
            match &tts[i] {
                TokenTree::Punct(p) if p.as_char() == '#' => {
                    let bang = matches!(tts.get(i + 1), Some(TokenTree::Punct(q)) if q.as_char() == '!');
                    let at = i + 1 + usize::from(bang);
                    if let Some(TokenTree::Group(g)) = tts.get(at)
                        && g.delimiter() == Delimiter::Bracket
                    {
                        let head = g.stream().into_iter().next();
                        if matches!(&head, Some(TokenTree::Ident(id)) if id == "doc") {
                            i = at + 1;
                            continue;
                        }
                        if matches!(&head, Some(TokenTree::Ident(id)) if id == "cfg") && is_cfg_test_attr_tokens(g.stream()) {
                            if bang {
                                return; // `#![cfg(test)]`: the rest of this module is test code.
                            }
                            i = skip_item(&tts, at + 1);
                            continue;
                        }
                    }
                    i = self.punct_run(&tts, i);
                }
                TokenTree::Punct(_) => i = self.punct_run(&tts, i),
                TokenTree::Ident(id) => {
                    self.push_range(self.at.range(&tts[i]), Kind::Ident);
                    i += 1;
                    if id == "macro_rules"
                        && let (Some(TokenTree::Punct(bang)), Some(TokenTree::Ident(_)), Some(TokenTree::Group(_))) =
                            (tts.get(i), tts.get(i + 1), tts.get(i + 2))
                        && bang.as_char() == '!'
                    {
                        self.push_range(self.at.range(&tts[i]), Kind::Punct);
                        self.push_range(self.at.range(&tts[i + 1]), Kind::Ident);
                        self.push_range(self.at.range(&tts[i + 2]), Kind::Opaque);
                        i += 3;
                    }
                }
                TokenTree::Literal(_) => {
                    self.push_range(self.at.range(&tts[i]), Kind::Literal);
                    i += 1;
                }
                TokenTree::Group(g) if g.delimiter() == Delimiter::None => {
                    self.flatten(g.stream());
                    i += 1;
                }
                TokenTree::Group(g) => {
                    self.push_range(self.at.delimiter(g.span_open()), Kind::Punct);
                    self.flatten(g.stream());
                    self.push_range(self.at.delimiter(g.span_close()), Kind::Punct);
                    i += 1;
                }
            }
        }
    }

    /// Pushes the joint punctuation run starting at `tts[i]` split into [`OPERATORS`]; returns
    /// the index after it. A lifetime's `'` is always its own token.
    fn punct_run(&mut self, tts: &[TokenTree], mut i: usize) -> usize {
        // Joint punctuation is contiguous: the run ends one byte per punct later.
        let (start, mut end) = self.at.range(&tts[i]);
        let mut joint = matches!(&tts[i], TokenTree::Punct(p) if p.spacing() == Spacing::Joint && p.as_char() != '\'');
        i += 1;
        while joint
            && let Some(TokenTree::Punct(p)) = tts.get(i)
            && p.as_char() != '\''
        {
            end += 1;
            joint = p.spacing() == Spacing::Joint;
            i += 1;
        }
        let mut k = start;
        while k < end {
            let n = op_len(&self.text.as_bytes()[k..end]);
            self.push_range((k, k + n), Kind::Punct);
            k += n;
        }
        i
    }
}

/// Past the item after a `#[cfg(test)]`: its first top-level `;` or brace group.
fn skip_item(tts: &[TokenTree], mut j: usize) -> usize {
    while let Some(tt) = tts.get(j) {
        j += 1;
        match tt {
            TokenTree::Punct(p) if p.as_char() == ';' => break,
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => break,
            _ => {}
        }
    }
    j
}

// ---------------------------------------------------------------------------------------------
// Every other language

const fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80
}

fn lexed_tokens(lang: Lang, text: &str) -> Vec<Token<'_>> {
    let spans = lex_spans(lang, text);
    let b = text.as_bytes();
    let directives = matches!(lang, Lang::C | Lang::Cpp | Lang::CSharp);
    let backticks = matches!(lang, Lang::Kotlin | Lang::Swift);
    let mut toks = Vec::with_capacity(b.len() / 5);
    let mut push = |start: usize, end: usize, kind: Kind| {
        if let Some(text) = text.get(start..end) {
            toks.push(Token { text, kind, offset: start as u32 });
        }
    };
    let (mut i, mut si, mut line_start) = (0, 0, true);
    while i < b.len() {
        let limit = spans.get(si).map_or(b.len(), |s| s.start);
        if i >= limit {
            let s = spans[si];
            si += 1;
            if s.kind == SpanKind::Literal && s.end > i {
                push(i.max(s.start), s.end, Kind::Literal);
                line_start = false;
            }
            i = i.max(s.end);
            continue;
        }
        let c = b[i];
        if c.is_ascii_whitespace() {
            line_start |= c == b'\n';
            i += 1;
            continue;
        }
        let start = i;
        let kind = if directives && c == b'#' && line_start {
            let end = logical_line_end(b, i);
            // A trailing comment is not part of the directive (`#endif // FOO`).
            while let Some(s) = spans.get(si)
                && s.start < end
                && s.kind == SpanKind::Literal
            {
                si += 1;
            }
            i = spans.get(si).map_or(end, |s| s.start.min(end));
            Kind::Opaque
        } else if is_ident_byte(c) && !c.is_ascii_digit() {
            i += b[i..limit].iter().take_while(|&&c| is_ident_byte(c)).count();
            Kind::Ident
        } else if backticks && c == b'`' {
            i = b[i + 1..limit].iter().position(|&c| c == b'`' || c == b'\n').map_or(limit, |p| i + 2 + p).min(limit);
            Kind::Ident
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            i = number_end(b, i, limit);
            Kind::Literal
        } else {
            i += op_len(&b[i..limit]);
            Kind::Punct
        };
        line_start = false;
        let end = start + text[start..i].trim_end().len();
        push(start, end, kind);
    }
    toks
}

/// End of the preprocessor line at `i`, following `\` continuations.
fn logical_line_end(b: &[u8], i: usize) -> usize {
    let mut from = i;
    while let Some(p) = b[from..].iter().position(|&c| c == b'\n') {
        let nl = from + p;
        let content = b[i..nl].strip_suffix(b"\r").unwrap_or(&b[i..nl]);
        if !content.ends_with(b"\\") {
            return nl;
        }
        from = nl + 1;
    }
    b.len()
}

fn number_end(b: &[u8], i: usize, limit: usize) -> usize {
    let hex = b[i] == b'0' && matches!(b.get(i + 1), Some(b'x' | b'X'));
    let mut j = i + 1;
    while j < limit {
        let c = b[j];
        let exponent_sign = matches!(c, b'+' | b'-') && matches!((hex, b[j - 1]), (false, b'e' | b'E') | (true, b'p' | b'P'));
        if c.is_ascii_alphanumeric() || c == b'_' || c == b'\'' || exponent_sign || (c == b'.' && b.get(j + 1).is_some_and(u8::is_ascii_digit)) {
            j += 1;
        } else {
            break;
        }
    }
    j
}
