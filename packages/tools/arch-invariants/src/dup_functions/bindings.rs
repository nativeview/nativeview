//! The names a function clearly declares (parameters and locals), the only identifiers Type-2
//! alpha-renaming touches. Conservative per language: parameters; Rust `let` / `for` / closure
//! patterns; Swift `let` / `var` / `for` / closure `in` lists; Kotlin `val` / `var` / `for` /
//! `catch` / lambda `->` lists; TS / JS `let` / `const` / `var` / arrow and nested `function`
//! parameters; C-family `T x =` / `T x;` / `auto [a, b]` / range-`for` locals, C++ lambda and
//! ObjC block parameters, ObjC `:(T)name` selector parameters; Java / Dart / C# lambdas. Calls,
//! members, types, keywords and literals are never declared names.

use crate::source_lexer::Lang;

use super::extract::FnDef;
use super::keywords::is_keyword;
use super::tokenize::{Kind, Tokens};

/// Identifiers that end a statement or start one: never a declaration's type.
const NOT_A_TYPE: &[&str] = &[
    "else", "case", "return", "new", "throw", "goto", "await", "co_return", "co_await", "co_yield", "delete", "typeof", "sizeof",
    "in", "of", "is", "as", "instanceof", "yield", "do", "using", "operator", "if", "for", "while", "switch", "catch", "try",
    "break", "continue", "default", "typedef", "public", "private", "protected", "template", "namespace",
];

/// Declaration specifiers and builtin type words before a C-family declaration's type.
const SPECIFIERS: &[&str] = &[
    "const", "static", "final", "unsigned", "signed", "long", "short", "struct", "enum", "union", "volatile", "register",
    "constexpr", "inline", "thread_local", "mutable", "late", "required", "extern", "__block", "__strong", "__weak",
    "__unsafe_unretained", "auto", "int", "char", "double", "float", "bool", "typename", "class",
];

/// Qualifiers between a C-family type and the declared name (`NSString * __strong x`).
const QUALIFIERS: &[&str] = &[
    "const", "volatile", "__strong", "__weak", "__autoreleasing", "__unsafe_unretained", "_Nonnull", "_Nullable", "nonnull",
    "nullable", "__nonnull", "__nullable", "restrict", "__restrict",
];

/// Header parentheses whose declarations scope over a statement.
const HEADERS: &[&str] = &["for", "if", "while", "switch", "catch", "try", "using"];

/// The names `def` declares, in first-declaration order.
pub fn declared<'a>(lang: Lang, t: &Tokens<'a>, def: &FnDef) -> Vec<&'a str> {
    let mut d = Decls { lang, t, names: Vec::new() };
    match def.params.and_then(|p| Some((p, t.partner(p)?))) {
        Some((open, close)) => d.params(open, close),
        None => d.selector_params(def.sig, def.body),
    }
    for k in def.body + 1..def.end {
        d.local(k, def.end);
    }
    d.names
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Boundary {
    /// A statement start: `T x =`, `T x;`.
    Statement,
    /// A `for (` / `if (` / `catch (` header: also `T x :` and `T x in`.
    Header,
}

struct Decls<'t, 'a> {
    lang: Lang,
    t: &'t Tokens<'a>,
    names: Vec<&'a str>,
}

impl<'a> Decls<'_, 'a> {
    fn add(&mut self, k: usize) {
        let s = self.t.text(k);
        if self.t.is_ident(k) && !is_keyword(self.lang, s) && !self.names.contains(&s) {
            self.names.push(s);
        }
    }

    const fn c_like(&self) -> bool {
        matches!(self.lang, Lang::C | Lang::Cpp | Lang::Java | Lang::Dart | Lang::CSharp)
    }

    /// The matching bracket of `k` when it lies before `end`.
    fn partner_before(&self, k: usize, end: usize) -> Option<usize> {
        self.t.partner(k).filter(|&p| p > k && p < end)
    }

    /// First index in `a..b` outside brackets whose text is in `stops`, else `b`.
    fn find_top(&self, a: usize, b: usize, stops: &[&str]) -> usize {
        let mut k = a;
        while k < b {
            let s = self.t.text(k);
            if stops.contains(&s) {
                return k;
            }
            if matches!(s, "(" | "[" | "{") {
                k = self.partner_before(k, b).unwrap_or(b);
            }
            k += 1;
        }
        b
    }

    /// The `,`-separated items strictly inside `open..close`, brackets and `<…>` kept whole.
    fn segments(&self, open: usize, close: usize) -> Vec<(usize, usize)> {
        let mut segs = Vec::new();
        let (mut start, mut angle, mut k) = (open + 1, 0i32, open + 1);
        while k < close {
            match self.t.text(k) {
                "(" | "[" | "{" => k = self.partner_before(k, close).unwrap_or(close),
                "<" => angle += 1,
                ">" => angle = (angle - 1).max(0),
                "," if angle == 0 => {
                    segs.push((start, k));
                    start = k + 1;
                }
                _ => {}
            }
            k += 1;
        }
        if start < close {
            segs.push((start, close));
        }
        segs
    }

    /// The last identifier of each item before its type annotation (`label name: T`, `int a`).
    fn last_ident_per_item(&mut self, open: usize, close: usize, annotation: &str) {
        for (a, b) in self.segments(open, close) {
            let end = self.find_top(a, b, &[annotation]);
            if let Some(k) = (a..end).rev().find(|&k| self.t.is_ident(k)) {
                self.add(k);
            }
        }
    }

    fn params(&mut self, open: usize, close: usize) {
        match self.lang {
            Lang::Rust => self.rust_items(open, close),
            Lang::Swift | Lang::Kotlin => self.last_ident_per_item(open, close, ":"),
            Lang::Script => self.script_items(open, close),
            _ => self.c_params(open, close),
        }
    }

    /// Objective-C `:(T)name` parameters in a method signature.
    fn selector_params(&mut self, sig: usize, body: usize) {
        for m in sig..body {
            if self.t.is(m, ")") && self.t.partner(m).is_some_and(|o| self.t.prev(o) == ":") {
                self.add(m + 1);
            }
        }
    }

    // ----- Rust

    /// Lowercase pattern bindings in `a..b`: not a path, call, macro, struct field or lifetime.
    fn rust_pattern(&mut self, a: usize, b: usize) {
        let t = self.t;
        for k in a..b {
            let next = if k + 1 < b { t.text(k + 1) } else { "" };
            let lower = t.text(k).starts_with(|c: char| c.is_lowercase() || c == '_');
            if t.is_ident(k) && lower && !matches!(next, "(" | "{" | "::" | "!" | ":") && !matches!(t.prev(k), "::" | "." | "'") {
                self.add(k);
            }
        }
    }

    fn rust_items(&mut self, open: usize, close: usize) {
        for (a, b) in self.segments(open, close) {
            let end = self.find_top(a, b, &[":"]);
            self.rust_pattern(a, end);
        }
    }

    fn rust_local(&mut self, k: usize, end: usize) {
        let t = self.t;
        match t.text(k) {
            "let" => {
                let e = self.find_top(k + 1, end, &["=", ":", ";", "else"]);
                self.rust_pattern(k + 1, e);
            }
            "for" => {
                let e = self.find_top(k + 1, end, &["in", "{", ";"]);
                if t.is(e, "in") {
                    self.rust_pattern(k + 1, e);
                }
            }
            "|" if matches!(t.prev(k), "(" | "," | "=" | "{" | ";" | "=>" | "move" | "return" | "[" | ":" | "async") => {
                let close = self.find_top(k + 1, end.min(k + 64), &["|"]);
                if t.is(close, "|") {
                    self.rust_items(k, close);
                }
            }
            _ => {}
        }
    }

    // ----- Swift / Kotlin

    /// `x` or the names of a `(a, b)` tuple / destructuring pattern at `k`.
    fn simple_or_tuple(&mut self, k: usize) {
        let t = self.t;
        if t.is(k, "(") {
            let close = t.partner(k).unwrap_or(k);
            for (a, b) in self.segments(k, close) {
                let end = self.find_top(a, b, &[":"]);
                if t.is(a, "(") {
                    self.simple_or_tuple(a);
                } else if let Some(m) = (a..end).rev().find(|&m| t.is_ident(m) && t.prev(m) != ".") {
                    self.add(m);
                }
            }
        } else if t.prev(k) != "." {
            self.add(k);
        }
    }

    /// Swift `{ [weak self] a, b in` / `{ (a: A) -> R in`.
    fn swift_closure(&mut self, open: usize) {
        let t = self.t;
        let mut j = open + 1;
        if t.is(j, "[") {
            j = t.partner(j).map_or(j, |p| p + 1);
        }
        let mut found = Vec::new();
        if t.is(j, "(") {
            let close = t.partner(j).unwrap_or(j);
            for (a, b) in self.segments(j, close) {
                let end = self.find_top(a, b, &[":"]);
                found.extend((a..end).rev().find(|&k| t.is_ident(k)));
            }
            j = close + 1;
        } else {
            while t.is_ident(j) && matches!(t.text(j + 1), "," | "in") {
                found.push(j);
                j += if t.is(j + 1, ",") { 2 } else { 1 };
            }
        }
        while matches!(t.text(j), "async" | "throws" | "->" | "?" | "." | "<" | ">") || (t.is_ident(j) && !t.is(j, "in")) {
            j += 1;
        }
        if t.is(j, "in") {
            found.into_iter().for_each(|k| self.add(k));
        }
    }

    /// Kotlin `{ a, (b, c): T -> …` (never a `when` branch list).
    fn kotlin_lambda(&mut self, open: usize) {
        let t = self.t;
        let when = t.prev(open) == "when" || (t.prev(open) == ")" && t.partner(open - 1).is_some_and(|o| t.prev(o) == "when"));
        if when {
            return;
        }
        let mut j = open + 1;
        let mut found = Vec::new();
        loop {
            if t.is(j, "(") {
                found.push(j);
                j = t.partner(j).map_or(j + 1, |p| p + 1);
            } else if t.is_ident(j) && !is_keyword(self.lang, t.text(j)) {
                found.push(j);
                j += 1;
            } else {
                break;
            }
            if t.is(j, ":") {
                j += 1;
                let mut angle = 0i32;
                let limit = (j + 24).min(t.len());
                while j < limit {
                    match t.text(j) {
                        "(" | "[" | "{" => j = self.partner_before(j, limit).unwrap_or(limit),
                        "<" => angle += 1,
                        ">" => angle = (angle - 1).max(0),
                        "," | "->" if angle == 0 => break,
                        _ => {}
                    }
                    j += 1;
                }
            }
            if !t.is(j, ",") {
                break;
            }
            j += 1;
        }
        if t.is(j, "->") {
            found.into_iter().for_each(|k| self.simple_or_tuple(k));
        }
    }

    // ----- TS / JS

    /// Bindings inside a `{ ... }` / `[ ... ]` destructuring pattern, skipping `=` default values.
    fn script_pattern(&mut self, open: usize, close: usize) {
        let t = self.t;
        let mut m = open + 1;
        while m < close {
            match t.text(m) {
                "=" => m = self.find_top(m + 1, close, &[","]),
                "{" | "[" => {
                    let end = self.partner_before(m, close).unwrap_or(close);
                    if !(t.is(m, "[") && t.is(end + 1, ":")) {
                        self.script_pattern(m, end);
                    }
                    m = end;
                }
                _ if t.is_ident(m) && matches!(t.text(m + 1), "," | "}" | "]" | "=") && t.prev(m) != "." => {
                    self.add(m);
                }
                _ => {}
            }
            m += 1;
        }
    }

    /// One parameter / declarator: `x`, `...rest`, `{ a, b: c = 1 }`, `[x, y]`.
    fn script_item(&mut self, a: usize, b: usize) {
        let t = self.t;
        let mut k = a;
        while k < b && matches!(t.text(k), "public" | "private" | "protected" | "readonly" | "override" | "...") {
            k += 1;
        }
        if matches!(t.text(k), "{" | "[") {
            let close = self.partner_before(k, b.max(k + 1) + 1).unwrap_or(k);
            self.script_pattern(k, close);
        } else if t.text(k) != "this" {
            self.add(k);
        }
    }

    fn script_items(&mut self, open: usize, close: usize) {
        for (a, b) in self.segments(open, close) {
            self.script_item(a, b);
        }
    }

    /// `x =>` / `(a, b) =>` (TS / JS, Dart, C#) and `x ->` / `(a, b) ->` (Java).
    fn arrow_params(&mut self, k: usize) {
        let t = self.t;
        let Some(p) = k.checked_sub(1) else { return };
        if t.is_ident(p) && !matches!(t.prev(p), "." | ":" | "case") {
            self.add(p);
        } else if t.is(p, ")")
            && let Some(open) = t.partner(p)
        {
            if self.lang == Lang::Script { self.script_items(open, p) } else { self.last_ident_per_item(open, p, "=") }
        }
    }

    // ----- C family, Java, Dart, C#

    /// Named parameters: an identifier after a type token, before `,` `)` `=` `[` `}` `]`.
    fn c_params(&mut self, open: usize, close: usize) {
        let t = self.t;
        for k in open + 1..close {
            let typed = match t.kind(k - 1) {
                Some(Kind::Ident) => !matches!(t.text(k - 1), "struct" | "enum" | "union" | "class" | "typename" | "return"),
                Some(Kind::Punct) => matches!(t.text(k - 1), "*" | "&" | "&&" | ">" | "]" | "..." | "?"),
                _ => false,
            };
            if typed && matches!(t.text(k + 1), "," | ")" | "=" | "[" | "}" | "]") {
                self.add(k);
            }
        }
    }

    /// The boundary before the type of a declaration of `x`, if `x` is declared by a type.
    fn type_before(&self, x: usize) -> Option<Boundary> {
        let t = self.t;
        let mut p = x.checked_sub(1)?;
        while matches!(t.text(p), "*" | "&" | "&&" | "^") || QUALIFIERS.contains(&t.text(p)) {
            p = p.checked_sub(1)?;
        }
        match t.text(p) {
            ">" => p = t.angle_open_back(p)?.checked_sub(1)?,
            "]" => p = t.partner(p)?.checked_sub(1)?,
            "?" => p = p.checked_sub(1)?,
            _ => {}
        }
        if !t.is_ident(p) || NOT_A_TYPE.contains(&t.text(p)) {
            return None;
        }
        while p >= 2 && matches!(t.text(p - 1), "::" | ".") && t.is_ident(p - 2) {
            p -= 2;
        }
        while p >= 1 && t.is_ident(p - 1) && SPECIFIERS.contains(&t.text(p - 1)) {
            p -= 1;
        }
        let Some(b) = p.checked_sub(1) else { return Some(Boundary::Statement) };
        match (t.kind(b), t.text(b)) {
            (Some(Kind::Opaque), _) | (_, ";" | "{" | "}") => Some(Boundary::Statement),
            (_, "(") if HEADERS.contains(&t.prev(b)) => Some(Boundary::Header),
            _ => None,
        }
    }

    fn c_declares(&self, x: usize) -> bool {
        let next = self.t.text(x + 1);
        let statement = matches!(next, "=" | ";" | "," | "[") || (next == "{" && self.lang == Lang::Cpp);
        let header = matches!(next, ":" | "in");
        (statement || header)
            && self.type_before(x).is_some_and(|b| b == Boundary::Header || statement)
    }

    fn c_local(&mut self, k: usize) {
        let t = self.t;
        match t.text(k) {
            "catch" if t.is(k + 1, "(") => {
                let close = t.partner(k + 1).unwrap_or(k + 1);
                if self.lang == Lang::Dart { (k + 2..close).for_each(|m| self.add(m)) } else { self.c_params(k + 1, close) }
            }
            "->" if self.lang == Lang::Java => self.arrow_params(k),
            "=>" if matches!(self.lang, Lang::Dart | Lang::CSharp) => self.arrow_params(k),
            // C++ lambda `[&](int a) {`, ObjC block `^(int a) {` / `^R(int a) {`.
            "(" if (self.lang == Lang::Cpp && t.prev(k) == "]")
                || (matches!(self.lang, Lang::C | Lang::Cpp) && (t.prev(k) == "^" || (t.is_ident(k - 1) && t.prev(k - 1) == "^"))) =>
            {
                self.c_params(k, t.partner(k).unwrap_or(k));
            }
            // Dart closure `(a, b) {` as an argument or initializer.
            ")" if self.lang == Lang::Dart && t.is(k + 1, "{") => {
                if let Some(open) = t.partner(k)
                    && matches!(t.prev(open), "(" | "," | "=" | ":")
                {
                    self.last_ident_per_item(open, k, "=");
                }
            }
            // C++ structured binding `auto& [a, b] =`.
            "[" if self.lang == Lang::Cpp => {
                let mut p = k - 1;
                while matches!(t.text(p), "&" | "&&") && p > 0 {
                    p -= 1;
                }
                if let Some(close) = t.partner(k)
                    && t.is(p, "auto")
                    && matches!(t.text(close + 1), "=" | ":")
                {
                    (k + 1..close).for_each(|m| self.add(m));
                }
            }
            _ if t.is_ident(k) && self.c_declares(k) => self.add(k),
            _ => {}
        }
    }

    fn local(&mut self, k: usize, end: usize) {
        let t = self.t;
        match (self.lang, t.text(k)) {
            (Lang::Rust, _) => self.rust_local(k, end),
            (Lang::Swift, "let" | "var" | "for") | (Lang::Kotlin, "val" | "var") => self.simple_or_tuple(k + 1),
            (Lang::Swift, "{") => self.swift_closure(k),
            (Lang::Kotlin, "for" | "catch") if t.is(k + 1, "(") => self.simple_or_tuple(k + 2),
            (Lang::Kotlin, "{") => self.kotlin_lambda(k),
            (Lang::Script, "let" | "const" | "var") => self.script_item(k + 1, end),
            (Lang::Script, "=>") => self.arrow_params(k),
            (Lang::Script, "catch") if t.is(k + 1, "(") => self.add(k + 2),
            (Lang::Script, "function") => {
                let mut j = k + 1;
                j += usize::from(t.is(j, "*"));
                j += usize::from(t.is_ident(j));
                if t.is(j, "(") {
                    self.script_items(j, t.partner(j).unwrap_or(j));
                }
            }
            _ if self.c_like() => self.c_local(k),
            _ => {}
        }
    }
}
