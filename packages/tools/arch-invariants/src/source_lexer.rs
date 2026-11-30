//! One line- and byte-preserving source lexer for every language the guards scan.
//!
//! [`strip`] blanks comments (and, in [`Strip::CommentsAndStrings`], string / char / regex
//! literals) to spaces, keeping every newline and every byte offset, so a match offset in the
//! output is a line number in the input. Rust is tokenized with `proc_macro2` (char literals,
//! lifetimes, raw / byte / C strings and nested comments exactly as rustc lexes them); every other
//! language uses [`Lang`]-specific rules: nested block comments (Swift, Kotlin, Dart), triple-quoted
//! strings (Swift, Kotlin, Java, Dart, C#), raw strings (C++ `R"d(…)d"`, Swift `#"…"#`, Dart
//! `r"…"`, C# `@"…"`), interpolations lexed as code (`\(…)`, `${…}`, C# `{…}`), JS template
//! literals, JS and Swift regex literals (`/…/`, Swift `#/…/#`), Kotlin / Swift backtick
//! identifiers, Kotlin raw strings closing on the last three of a quote run, and C++ digit
//! separators (`1'000`). `.h` headers lex as C++ (a superset for these rules).
//!
//! Known limits: a non-Rust string that is never closed ends at its line (escaped newlines aside),
//! so one malformed literal cannot desynchronise the rest of a file; a `/` regex literal is told
//! from division by the previous code token, as JS engines do (a regex after `)` reads as
//! division).

use std::str::FromStr;

use proc_macro2::{Delimiter, LineColumn, TokenStream, TokenTree};

/// What [`strip`] blanks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strip {
    Comments,
    CommentsAndStrings,
}

/// Lexical family of a source file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Rust,
    /// C, Objective-C and any C-like text of unknown origin: `'` opens a char literal.
    C,
    /// C++ and Objective-C++: adds raw strings and digit separators.
    Cpp,
    Swift,
    Kotlin,
    Java,
    Dart,
    CSharp,
    /// JavaScript, TypeScript and QML: template and regex literals.
    Script,
}

impl Lang {
    /// The language of a file extension (no leading dot).
    pub fn of_ext(ext: &str) -> Option<Self> {
        Some(match ext {
            "rs" => Self::Rust,
            "c" | "m" => Self::C,
            "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "inl" | "ipp" | "mm" => Self::Cpp,
            "swift" => Self::Swift,
            "kt" | "kts" => Self::Kotlin,
            "java" => Self::Java,
            "dart" => Self::Dart,
            "cs" => Self::CSharp,
            "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "mts" | "cts" | "qml" => Self::Script,
            _ => return None,
        })
    }

    /// The language of a repository path, by extension.
    pub fn of_path(rel: &str) -> Option<Self> {
        Self::of_ext(rel.rsplit_once('.')?.1)
    }

    const fn nested_comments(self) -> bool {
        matches!(self, Self::Swift | Self::Kotlin | Self::Dart)
    }

    const fn triple_quotes(self) -> bool {
        matches!(self, Self::Swift | Self::Kotlin | Self::Java | Self::Dart | Self::CSharp)
    }
}

/// `text` with comments (and literals, per `what`) blanked; same length, same newlines.
///
/// # Panics
/// When a Rust file does not lex (every workspace Rust file must).
pub fn strip(lang: Lang, text: &str, what: Strip) -> String {
    let strings = what == Strip::CommentsAndStrings;
    if lang == Lang::Rust {
        return strip_rust(text, strings).unwrap_or_else(|e| {
            #[expect(clippy::panic, reason = "workspace Rust files must lex")]
            {
                panic!("Rust source does not lex: {e}")
            }
        });
    }
    let mut lx = Lexer { b: text.as_bytes(), i: 0, out: Vec::with_capacity(text.len()), lang, strings };
    lx.code(None);
    String::from_utf8(lx.out).unwrap_or_default()
}

/// [`strip`] by path; `None` for an unknown extension.
pub fn strip_path(rel: &str, text: &str, what: Strip) -> Option<String> {
    Some(strip(Lang::of_path(rel)?, text, what))
}

fn blank_byte(c: u8) -> u8 {
    if c == b'\n' { b'\n' } else { b' ' }
}

// ---------------------------------------------------------------------------------------------
// Rust: proc_macro2 tokens copied back at their spans onto a blank canvas.

fn strip_rust(text: &str, strings: bool) -> Result<String, proc_macro2::LexError> {
    let tokens = TokenStream::from_str(text)?;
    let mut out: Vec<u8> = text.bytes().map(blank_byte).collect();
    let mut line_starts = vec![0];
    line_starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let at = |lc: LineColumn| -> usize {
        let start = line_starts.get(lc.line.saturating_sub(1)).copied().unwrap_or(text.len());
        text[start..].char_indices().nth(lc.column).map_or(text.len(), |(o, _)| start + o)
    };
    copy_rust(text, tokens, strings, &at, &mut out);
    Ok(String::from_utf8(out).unwrap_or_default())
}

fn copy_rust(text: &str, tokens: TokenStream, strings: bool, at: &dyn Fn(LineColumn) -> usize, out: &mut [u8]) {
    let copy = |out: &mut [u8], start: usize, end: usize| out[start..end].copy_from_slice(&text.as_bytes()[start..end]);
    for tt in tokens {
        let span = tt.span();
        let (start, end) = (at(span.start()), at(span.end()));
        // Doc comments lex as `#[doc = "…"]` spanning the comment itself.
        if text[start..].starts_with("//") || text[start..].starts_with("/*") {
            continue;
        }
        match tt {
            TokenTree::Group(g) => {
                if g.delimiter() != Delimiter::None {
                    let (o, c) = (g.span_open(), g.span_close());
                    copy(out, at(o.start()), at(o.end()));
                    copy(out, at(c.start()), at(c.end()));
                }
                copy_rust(text, g.stream(), strings, at, out);
            }
            TokenTree::Literal(_) if strings && text[start..end].contains(['"', '\'']) => {}
            _ => copy(out, start, end),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Every other language: one recursive lexer (code ⇄ string ⇄ interpolated code).

#[derive(Clone, Copy, PartialEq, Eq)]
enum Interp {
    None,
    /// `${ … }` (Kotlin, Dart, JS templates).
    Dollar,
    /// Swift `\( … )`, with the raw string's `#` count after the backslash.
    SwiftParen,
    /// C# `$"…{x}…"`.
    Brace,
}

#[derive(Clone)]
struct Str {
    /// Opening bytes at the cursor when the literal starts (prefixes already consumed).
    open: usize,
    /// Closing quote byte and how many of it close the literal.
    quote: u8,
    quotes: usize,
    /// Swift extended delimiter `#` count (both the closer and the escape need them).
    hashes: usize,
    escapes: bool,
    interp: Interp,
    /// C++ raw string: the literal closes at `)delim"`.
    raw_close: Option<Vec<u8>>,
    /// May span lines (triple quotes, raw strings, templates).
    multiline: bool,
    /// JS regex literal: `/` inside `[…]` does not close it.
    regex: bool,
    /// C# verbatim string: `""` is an escaped quote.
    verbatim: bool,
}

impl Str {
    fn plain(quote: u8, escapes: bool, interp: Interp) -> Self {
        Self {
            open: 1,
            quote,
            quotes: 1,
            hashes: 0,
            escapes,
            interp,
            raw_close: None,
            multiline: false,
            regex: false,
            verbatim: false,
        }
    }
}

struct Lexer<'a> {
    b: &'a [u8],
    i: usize,
    out: Vec<u8>,
    lang: Lang,
    strings: bool,
}

const fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$'
}

const REGEX_KEYWORDS: &[&[u8]] =
    &[b"return", b"typeof", b"case", b"do", b"else", b"in", b"of", b"new", b"delete", b"void", b"throw", b"yield", b"await"];

impl Lexer<'_> {
    fn at(&self, k: usize) -> Option<u8> {
        self.b.get(self.i + k).copied()
    }

    fn starts(&self, s: &[u8]) -> bool {
        self.b[self.i..].starts_with(s)
    }

    fn keep(&mut self, n: usize) {
        let end = (self.i + n).min(self.b.len());
        self.out.extend_from_slice(&self.b[self.i..end]);
        self.i = end;
    }

    fn blank(&mut self, n: usize) {
        let end = (self.i + n).min(self.b.len());
        self.out.extend(self.b[self.i..end].iter().map(|&c| blank_byte(c)));
        self.i = end;
    }

    fn literal(&mut self, n: usize) {
        if self.strings { self.blank(n) } else { self.keep(n) }
    }

    /// Lexes code; with `close`, returns after the unmatched `close` bracket (kept).
    fn code(&mut self, close: Option<u8>) {
        let open = close.map(|c| match c {
            b')' => b'(',
            b']' => b'[',
            _ => b'{',
        });
        let mut depth = 0usize;
        while let Some(c) = self.at(0) {
            if Some(c) == close && depth == 0 {
                self.keep(1);
                return;
            }
            if c == b'/' && self.at(1) == Some(b'/') {
                let n = self.b[self.i..].iter().position(|&c| c == b'\n').unwrap_or(self.b.len() - self.i);
                self.blank(n);
            } else if c == b'/' && self.at(1) == Some(b'*') {
                self.block_comment();
            } else if c == b'`' && matches!(self.lang, Lang::Kotlin | Lang::Swift) {
                // A backtick identifier (`` `it's` ``) is code, whatever it contains.
                let n = self.b[self.i + 1..].iter().position(|&c| c == b'`' || c == b'\n').map_or(1, |p| p + 2);
                self.keep(n);
            } else if let Some(s) = self.string_start() {
                self.string(s);
            } else {
                if Some(c) == open {
                    depth += 1;
                } else if Some(c) == close {
                    depth -= 1;
                }
                self.keep(1);
            }
        }
    }

    fn block_comment(&mut self) {
        let mut depth = 0usize;
        while self.i < self.b.len() {
            if self.starts(b"/*") {
                depth += 1;
                self.blank(2);
            } else if self.starts(b"*/") {
                self.blank(2);
                depth -= 1;
                if depth == 0 || !self.lang.nested_comments() {
                    return;
                }
            } else {
                self.blank(1);
            }
        }
    }

    fn prev_code(&self) -> Option<u8> {
        self.out.iter().rev().copied().find(|c| !c.is_ascii_whitespace())
    }

    fn prev_is_ident(&self) -> bool {
        self.out.last().is_some_and(|&c| is_ident(c))
    }

    /// The literal opening at the cursor, with the cursor moved past nothing yet.
    fn string_start(&mut self) -> Option<Str> {
        let c = self.at(0)?;
        let lang = self.lang;
        match c {
            b'"' => Some(self.quoted(b'"', true, self.default_interp())),
            b'\'' => self.single_quote(),
            b'`' if lang == Lang::Script => {
                Some(Str { multiline: true, ..Str::plain(b'`', true, Interp::Dollar) })
            }
            b'/' if lang == Lang::Script && self.regex_allowed() => {
                Some(Str { regex: true, ..Str::plain(b'/', true, Interp::None) })
            }
            // Swift bare regex literals cannot start with a space (that is division).
            b'/' if lang == Lang::Swift && self.regex_allowed() && self.at(1).is_some_and(|c| !c.is_ascii_whitespace()) => {
                Some(Str { regex: true, ..Str::plain(b'/', true, Interp::None) })
            }
            b'#' if lang == Lang::Swift => self.swift_raw(),
            b'R' | b'u' | b'U' | b'L' if lang == Lang::Cpp && !self.prev_is_ident() => self.cpp_raw(),
            b'r' if lang == Lang::Dart && !self.prev_is_ident() && matches!(self.at(1), Some(b'"' | b'\'')) => {
                self.literal(1);
                let q = self.at(0)?;
                Some(self.quoted(q, false, Interp::None))
            }
            b'@' | b'$' if lang == Lang::CSharp => self.csharp_prefixed(),
            _ => None,
        }
    }

    fn default_interp(&self) -> Interp {
        match self.lang {
            Lang::Swift => Interp::SwiftParen,
            Lang::Kotlin | Lang::Dart => Interp::Dollar,
            _ => Interp::None,
        }
    }

    /// `"`/`'` at the cursor, as a triple-quoted block when the language has them.
    fn quoted(&self, q: u8, escapes: bool, interp: Interp) -> Str {
        let triple = self.lang.triple_quotes() && (q == b'"' || self.lang == Lang::Dart) && self.starts(&[q, q, q]);
        if triple {
            let run = self.b[self.i..].iter().take_while(|&&c| c == q).count();
            let quotes = if self.lang == Lang::CSharp { run } else { 3 };
            let escapes = escapes && !matches!(self.lang, Lang::Kotlin | Lang::CSharp);
            return Str { open: quotes, quotes, multiline: true, ..Str::plain(q, escapes, interp) };
        }
        Str::plain(q, escapes, interp)
    }

    fn single_quote(&mut self) -> Option<Str> {
        match self.lang {
            Lang::Swift => None,
            Lang::Dart => Some(self.quoted(b'\'', true, Interp::Dollar)),
            Lang::Script => Some(Str::plain(b'\'', true, Interp::None)),
            Lang::Cpp if self.digit_separator() => None,
            _ => Some(Str::plain(b'\'', true, Interp::None)),
        }
    }

    /// C++14 `1'000'000`: a `'` inside a token that starts with a digit.
    fn digit_separator(&self) -> bool {
        let start = self.b[..self.i].iter().rposition(|&c| !(is_ident(c) || c == b'\'' || c == b'.')).map_or(0, |p| p + 1);
        start < self.i && self.b[start].is_ascii_digit() && self.at(1).is_some_and(|c| c.is_ascii_alphanumeric())
    }

    fn regex_allowed(&self) -> bool {
        match self.prev_code() {
            None => true,
            Some(c) if is_ident(c) => {
                let end = self.out.iter().rposition(|c| !c.is_ascii_whitespace()).map_or(0, |p| p + 1);
                let start = self.out[..end].iter().rposition(|&c| !is_ident(c)).map_or(0, |p| p + 1);
                REGEX_KEYWORDS.contains(&&self.out[start..end])
            }
            Some(c) => b"(,=:[!&|?{};+-*%<>~^".contains(&c),
        }
    }

    fn swift_raw(&mut self) -> Option<Str> {
        let hashes = self.b[self.i..].iter().take_while(|&&c| c == b'#').count();
        match self.b.get(self.i + hashes) {
            Some(b'"') => {
                self.literal(hashes);
                Some(Str { hashes, ..self.quoted(b'"', true, Interp::SwiftParen) })
            }
            // Extended regex literal `#/ … /#`: may span lines, closes on `/` plus the hashes.
            Some(b'/') => {
                self.literal(hashes);
                Some(Str { hashes, regex: true, multiline: true, ..Str::plain(b'/', true, Interp::None) })
            }
            _ => None,
        }
    }

    fn cpp_raw(&mut self) -> Option<Str> {
        let rest = &self.b[self.i..];
        let prefix = [&b"u8R\""[..], b"uR\"", b"UR\"", b"LR\"", b"R\""].into_iter().find(|p| rest.starts_with(p))?;
        let delim_start = self.i + prefix.len();
        let paren = self.b[delim_start..].iter().take(17).position(|&c| c == b'(')?;
        let mut close = vec![b')'];
        close.extend_from_slice(&self.b[delim_start..delim_start + paren]);
        close.push(b'"');
        self.literal(prefix.len() - 1);
        Some(Str { open: paren + 2, raw_close: Some(close), multiline: true, ..Str::plain(b'"', false, Interp::None) })
    }

    fn csharp_prefixed(&mut self) -> Option<Str> {
        let n = self.b[self.i..].iter().take_while(|&&c| c == b'@' || c == b'$').count();
        let prefix = &self.b[self.i..self.i + n];
        if self.b.get(self.i + n) != Some(&b'"') || n > 3 {
            return None;
        }
        let verbatim = prefix.contains(&b'@');
        let interp = if prefix.contains(&b'$') { Interp::Brace } else { Interp::None };
        self.literal(n);
        let s = self.quoted(b'"', !verbatim, interp);
        let verbatim = verbatim && s.quotes == 1;
        Some(Str { multiline: s.multiline || verbatim, verbatim, ..s })
    }

    fn closes(&self, s: &Str) -> bool {
        let n = s.quotes;
        self.b[self.i..].iter().take(n).filter(|&&c| c == s.quote).count() == n
            && self.b.len() >= self.i + n + s.hashes
            && self.b[self.i + n..self.i + n + s.hashes].iter().all(|&c| c == b'#')
    }

    fn string(&mut self, s: Str) {
        self.literal(s.open);
        let mut in_class = false;
        while let Some(c) = self.at(0) {
            if c == b'\n' && !s.multiline {
                return;
            }
            if s.regex {
                if c == b'\\' {
                    self.literal(2);
                    continue;
                }
                if c == b'[' {
                    in_class = true;
                } else if c == b']' {
                    in_class = false;
                } else if c == b'/' && !in_class && self.closes(&s) {
                    self.literal(1 + s.hashes);
                    return;
                }
                self.literal(1);
                continue;
            }
            if s.verbatim && self.starts(b"\"\"") {
                self.literal(2);
                continue;
            }
            if s.raw_close.is_none() && self.closes(&s) {
                // Kotlin raw strings close on the last three quotes of a run (`""""` ends `"` + `"""`).
                let run = if self.lang == Lang::Kotlin && s.quotes == 3 {
                    self.b[self.i..].iter().take_while(|&&c| c == b'"').count()
                } else {
                    s.quotes
                };
                self.literal(run + s.hashes);
                return;
            }
            if let Some(close) = &s.raw_close
                && self.starts(close)
            {
                let n = close.len();
                self.literal(n);
                return;
            }
            if s.interp == Interp::Brace && c == b'{' {
                if self.at(1) == Some(b'{') {
                    self.literal(2);
                } else {
                    self.literal(1);
                    self.code(Some(b'}'));
                }
                continue;
            }
            if s.interp == Interp::Dollar && c == b'$' && self.at(1) == Some(b'{') {
                self.literal(2);
                self.code(Some(b'}'));
                continue;
            }
            if c == b'\\' && (s.escapes || s.hashes > 0) {
                let hashes_ok = self.b[self.i + 1..].iter().take(s.hashes).filter(|&&h| h == b'#').count() == s.hashes;
                if hashes_ok {
                    let after = self.i + 1 + s.hashes;
                    if s.interp == Interp::SwiftParen && self.b.get(after) == Some(&b'(') {
                        self.literal(2 + s.hashes);
                        self.code(Some(b')'));
                        continue;
                    }
                    self.literal(2 + s.hashes);
                    continue;
                }
            }
            self.literal(1);
        }
    }
}
