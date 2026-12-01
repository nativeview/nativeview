//! Function definitions in a [`Tokens`] stream: name, signature, body brackets and whether the
//! function is free (not a member of an `impl`, trait, class or other type body).
//!
//! - Keyword-led: Rust `fn <ident>` (`fn(` is a function-pointer type), Swift `func` / `init`,
//!   Kotlin `fun` (a bodyless interface declaration ends at the next declaration keyword), and
//!   TS / JS `function`.
//! - Objective-C `-` / `+` methods at the top level of an `@implementation`.
//! - C-family form (C / C++ / Objective-C / Java / Dart / C#, TS / JS methods):
//!   `name(…) qualifiers {`, only after a return-type / delimiter token (`*` `&` `>` `}` `;` `{`
//!   `]`, a type identifier, a preprocessor line, an access label), never after `@` (a Java
//!   annotation) or a statement keyword. A `:` after the parameters is a C++ / C# / Dart
//!   initializer list only when every item is `name(…)` / `name{…}` (Dart: `name = …`) up to the
//!   body, so a ternary `? f(x) : g(y)` never reads as one.

use crate::source_lexer::Lang;

use super::tokenize::{Kind, Tokens};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnDef {
    /// Simple name, qualified by the enclosing type (`Foo::bar`) or the C++ qualifier chain.
    pub name: String,
    /// Byte offset of the name token.
    pub offset: u32,
    /// The parameter list's `(` (none for Objective-C selectors).
    pub params: Option<usize>,
    /// First token of the signature (the keyword, the qualified name or the ObjC `-` / `+`).
    pub sig: usize,
    /// Body `{` and `}`.
    pub body: usize,
    pub end: usize,
    pub is_free: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScopeKind {
    /// A function body, block or initializer.
    Code,
    /// An `impl`, trait, class, struct, protocol, extension or other type body.
    Type,
    /// A module, namespace or `extern` block: its functions are free.
    Namespace,
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    kind: ScopeKind,
    name: &'a str,
}

const CODE: Scope<'static> = Scope { kind: ScopeKind::Code, name: "" };

/// Statement keywords a call can follow but a definition never does.
const NOT_A_RETURN_TYPE: &[&str] = &[
    "else", "case", "return", "new", "throw", "goto", "await", "co_return", "co_await", "co_yield", "delete", "typeof", "sizeof",
    "in", "of", "is", "as", "instanceof", "yield", "do", "using", "operator",
];

/// Calls that look like `name(…) {`.
const CONTROL: &[&str] = &[
    "if", "for", "while", "switch", "catch", "return", "sizeof", "alignof", "decltype", "static_assert", "do", "else", "case", "new",
    "delete", "throw", "foreach", "using", "typeof", "when", "synchronized", "assert", "defined", "__attribute__", "operator",
    "requires", "noexcept", "alignas", "elif", "guard", "try", "await", "super", "this", "self", "with", "lock", "fixed", "nameof",
    "checked", "unchecked", "function", "constexpr", "consteval",
];

const ACCESS_LABELS: &[&str] = &["public", "private", "protected", "slots", "signals", "internal"];

const SWIFT_DECLS: &[&str] = &[
    "=", "func", "var", "let", "init", "deinit", "case", "class", "struct", "enum", "extension", "protocol", "subscript",
    "typealias", "associatedtype", "static", "private", "public", "internal", "fileprivate", "open", "override", "@",
];

const KOTLIN_DECLS: &[&str] = &[
    "=", "fun", "val", "var", "class", "interface", "object", "override", "private", "public", "internal", "protected",
    "abstract", "open", "init", "constructor", "companion", "enum", "data", "sealed", "inline", "operator", "lateinit", "const",
    "@",
];

/// The function definitions in `t`, outer before nested.
pub fn extract(lang: Lang, t: &Tokens<'_>) -> Vec<FnDef> {
    let mut x = Extractor { lang, t, scopes: Vec::new(), pending: None, bracket_depth: 0, bodies: vec![false; t.len()], objc_impl: None, out: Vec::new() };
    for i in 0..t.len() {
        x.step(i);
    }
    x.out
}

struct Extractor<'t, 'a> {
    lang: Lang,
    t: &'t Tokens<'a>,
    scopes: Vec<Scope<'a>>,
    /// What the next `{` opens, from a keyword since the last `;` / `{` / `}`.
    pending: Option<Scope<'a>>,
    /// Nesting inside `(` / `[` so `[T; N]` and `for (struct S *p; ...)` never corrupt `pending`.
    bracket_depth: usize,
    /// Token indices that open a function body.
    bodies: Vec<bool>,
    /// The class of the enclosing Objective-C `@implementation`.
    objc_impl: Option<&'a str>,
    out: Vec<FnDef>,
}

impl<'a> Extractor<'_, 'a> {
    fn step(&mut self, i: usize) {
        let t = self.t;
        if t.kind(i) == Some(Kind::Punct) {
            match t.text(i) {
                "(" | "[" => self.bracket_depth += 1,
                ")" | "]" => self.bracket_depth = self.bracket_depth.saturating_sub(1),
                "{" => {
                    let scope = if self.bodies[i] { CODE } else { self.pending.unwrap_or(CODE) };
                    self.scopes.push(scope);
                    self.pending = None;
                }
                "}" => {
                    self.scopes.pop();
                    self.pending = None;
                }
                ";" if self.bracket_depth == 0 => self.pending = None,
                _ => {}
            }
        }
        if t.is_ident(i) {
            if t.prev(i) == "@" {
                match t.text(i) {
                    "implementation" => self.objc_impl = t.is_ident(i + 1).then(|| t.text(i + 1)),
                    "end" => {
                        self.objc_impl = None;
                        self.pending = None;
                    }
                    _ => {}
                }
            }
            if self.bracket_depth == 0
                && let Some(scope) = self.scope_keyword(i)
            {
                self.pending = Some(scope);
            }
        }
        if let Some(def) = self.function_at(i) {
            self.bodies[def.body] = true;
            self.pending = None;
            self.out.push(def);
        }
    }

    fn top(&self) -> ScopeKind {
        self.scopes.last().map_or(ScopeKind::Namespace, |s| s.kind)
    }

    fn qualified(&self, name: String) -> String {
        match self.scopes.last() {
            Some(s) if s.kind == ScopeKind::Type => format!("{}::{name}", s.name),
            _ => name,
        }
    }

    /// What `{` the keyword at `i` announces.
    fn scope_keyword(&self, i: usize) -> Option<Scope<'a>> {
        let t = self.t;
        // `template <class T>`, `Foo.class`, `Foo::class`, `enum class`, Swift `class func`/`var`/`let`, Rust `fn(...)` / `-> impl`.
        if matches!(t.prev(i), "<" | "," | "." | "::" | "?.") {
            return None;
        }
        if matches!(t.text(i), "class" | "struct") && matches!(t.prev(i), "enum" | "record") {
            return None;
        }
        if self.lang == Lang::Swift
            && t.is(i, "class")
            && (t.prev(i) == ":" || matches!(t.text(i + 1), "func" | "var" | "let" | "subscript"))
        {
            return None;
        }
        if self.lang == Lang::Rust
            && ((t.is(i, "fn") && !t.is_ident(i + 1)) || (t.is(i, "impl") && matches!(t.prev(i), "->" | ":")))
        {
            return None;
        }
        let objc = t.prev(i) == "@";
        let kind = match (self.lang, t.text(i)) {
            (Lang::Rust, "impl" | "trait" | "struct" | "enum" | "union")
            | (Lang::Swift, "class" | "struct" | "enum" | "extension" | "protocol" | "actor")
            | (Lang::Kotlin, "class" | "interface" | "object" | "enum")
            | (Lang::Java | Lang::CSharp, "class" | "interface" | "enum" | "record" | "struct" | "new")
            | (Lang::Script, "class" | "interface" | "enum")
            | (Lang::Dart, "class" | "mixin" | "extension" | "enum")
            | (Lang::C | Lang::Cpp, "class" | "struct" | "union" | "enum") => ScopeKind::Type,
            (Lang::C | Lang::Cpp, "implementation" | "interface" | "protocol") if objc => ScopeKind::Type,
            (Lang::Rust, "mod" | "extern") | (Lang::C | Lang::Cpp, "namespace" | "extern") | (Lang::Script | Lang::CSharp, "namespace" | "module") => {
                ScopeKind::Namespace
            }
            (Lang::Rust, "fn") | (Lang::Swift, "func") | (Lang::Kotlin, "fun") | (Lang::Script, "function") => ScopeKind::Code,
            _ => return None,
        };
        let name = if kind != ScopeKind::Type {
            ""
        } else if self.lang == Lang::Rust && t.is(i, "impl") {
            self.impl_self_type(i)
        } else {
            self.type_name(i)
        };
        Some(Scope { kind, name })
    }

    /// `Bar` of `impl<T> Foo for path::Bar<T> where …`, `Foo` of `impl Foo<T>`.
    fn impl_self_type(&self, i: usize) -> &'a str {
        let t = self.t;
        let mut name = "impl";
        let mut depth = 0i32;
        for k in i + 1..(i + 64).min(t.len()) {
            match t.text(k) {
                "<" | "(" | "[" => depth += 1,
                ">" | ")" | "]" => depth -= 1,
                "{" | ";" | "where" if depth == 0 => break,
                "for" if depth == 0 => name = "impl",
                s if depth == 0 && t.is_ident(k) && !matches!(s, "dyn" | "unsafe" | "mut" | "const") && !t.is(k + 1, "::") => name = s,
                _ => {}
            }
        }
        name
    }

    /// The last name before the type head ends (`class API Foo final : Base {` → `Foo`).
    fn type_name(&self, i: usize) -> &'a str {
        let t = self.t;
        let mut name = t.text(i);
        for k in i + 1..(i + 16).min(t.len()) {
            match t.text(k) {
                "{" | ";" | ":" | "<" | "(" | "=" | "extends" | "implements" | "where" | "with" | "on" => break,
                "final" | "class" | "struct" | "sealed" | "abstract" | "open" => {}
                s if t.is_ident(k) => name = s,
                _ => {}
            }
        }
        name
    }

    fn function_at(&self, i: usize) -> Option<FnDef> {
        match self.lang {
            Lang::Rust => self.keyword_fn(i),
            Lang::Swift => self.swift_fn(i),
            Lang::Kotlin => self.kotlin_fn(i),
            Lang::Script => self.keyword_fn(i).or_else(|| self.c_family_fn(i)),
            Lang::C | Lang::Cpp => self.objc_method(i).or_else(|| self.c_family_fn(i)),
            Lang::Java | Lang::Dart | Lang::CSharp => self.c_family_fn(i),
        }
    }

    fn def(&self, name: String, name_at: usize, sig: usize, params: Option<usize>, body: usize, is_free: bool) -> Option<FnDef> {
        let t = self.t;
        Some(FnDef { name, offset: t.toks[name_at].offset, params, sig, body, end: t.partner(body)?, is_free })
    }

    /// The body `{` after a signature tail starting at `from`: `(` / `[` groups are skipped
    /// whole; `;`, `}`, an unmatched `)` / `]` or a `stop` token means there is no body.
    fn body_after(&self, from: usize, stop: &[&str]) -> Option<usize> {
        let t = self.t;
        let mut k = from;
        for _ in 0..96 {
            match t.text(k) {
                "{" => return Some(k),
                "(" | "[" => k = t.partner(k)?,
                ";" | "}" | ")" | "]" | "" => return None,
                s if stop.contains(&s) => return None,
                _ => {}
            }
            k += 1;
        }
        None
    }

    /// Rust `fn name`, TS / JS `function name` (`function*` too).
    fn keyword_fn(&self, i: usize) -> Option<FnDef> {
        let t = self.t;
        let (keyword, stop): (&str, &[&str]) = if self.lang == Lang::Rust { ("fn", &[]) } else { ("function", &["=", "function"]) };
        if !t.is(i, keyword) {
            return None;
        }
        let name_at = if t.is(i + 1, "*") { i + 2 } else { i + 1 };
        if !t.is_ident(name_at) {
            return None; // `fn(u8) -> u8` pointer type, anonymous `function (`.
        }
        let params = t.skip_angles(name_at + 1)?;
        if !t.is(params, "(") {
            return None;
        }
        let body = self.body_after(t.partner(params)? + 1, stop)?;
        let free = self.top() != ScopeKind::Type;
        self.def(self.qualified(t.text(name_at).to_string()), name_at, i, Some(params), body, free)
    }

    fn swift_fn(&self, i: usize) -> Option<FnDef> {
        let t = self.t;
        let (name_at, after) = match t.text(i) {
            "func" if t.is_ident(i + 1) => (i + 1, i + 2),
            "init" if !matches!(t.prev(i), "." | "func") => (i, if matches!(t.text(i + 1), "?" | "!") { i + 2 } else { i + 1 }),
            _ => return None,
        };
        let params = t.skip_angles(after)?;
        if !t.is(params, "(") {
            return None;
        }
        let body = self.body_after(t.partner(params)? + 1, SWIFT_DECLS)?;
        let free = self.top() != ScopeKind::Type;
        self.def(self.qualified(t.text(name_at).to_string()), name_at, i, Some(params), body, free)
    }

    /// `fun <T> Receiver<T>.name(…)`: the name is the last identifier before the parameters.
    fn kotlin_fn(&self, i: usize) -> Option<FnDef> {
        let t = self.t;
        if !t.is(i, "fun") {
            return None;
        }
        let mut k = t.skip_angles(i + 1)?;
        let mut name_at = None;
        let mut depth = 0i32;
        for _ in 0..24 {
            match t.text(k) {
                "(" if depth == 0 => break,
                "<" => depth += 1,
                ">" => depth -= 1,
                "{" | "=" | ";" | "" => return None,
                _ if depth == 0 && t.is_ident(k) => name_at = Some(k),
                _ => {}
            }
            k += 1;
        }
        let name_at = name_at?;
        if !t.is(k, "(") {
            return None;
        }
        let body = self.body_after(t.partner(k)? + 1, KOTLIN_DECLS)?;
        let free = self.top() != ScopeKind::Type;
        self.def(self.qualified(t.text(name_at).to_string()), name_at, i, Some(k), body, free)
    }

    /// `- (T)sel:(A)a with:(B)b {` at the top level of an `@implementation`.
    fn objc_method(&self, i: usize) -> Option<FnDef> {
        let t = self.t;
        let class = self.objc_impl?;
        if !matches!(t.text(i), "-" | "+") || !t.is(i + 1, "(") || self.scopes.iter().any(|s| s.kind != ScopeKind::Namespace) {
            return None;
        }
        if i > 0 && !matches!(t.prev(i), "}" | ";" | ")") && !matches!(t.kind(i - 1), Some(Kind::Ident | Kind::Opaque)) {
            return None;
        }
        let mut m = t.partner(i + 1)? + 1;
        let (mut selector, mut first) = (String::new(), None);
        for _ in 0..64 {
            match t.text(m) {
                "{" => break,
                ";" | "}" | "" => return None,
                "(" => m = t.partner(m)?,
                s if t.is_ident(m) && t.is(m + 1, ":") => {
                    selector.push_str(s);
                    selector.push(':');
                    m += 1;
                }
                s if t.is_ident(m) => {
                    first.get_or_insert(s);
                }
                _ => {}
            }
            m += 1;
        }
        if !t.is(m, "{") {
            return None;
        }
        if selector.is_empty() {
            selector = first?.to_string();
        }
        self.def(format!("{class}::{selector}"), i, i, None, m, false)
    }

    fn c_family_fn(&self, i: usize) -> Option<FnDef> {
        let t = self.t;
        if !t.is_ident(i) || !t.is(i + 1, "(") || CONTROL.contains(&t.text(i)) {
            return None;
        }
        // The qualifier chain `ns::Foo<T>::~Foo`.
        let mut first = if t.prev(i) == "~" { i - 1 } else { i };
        while first >= 2 && t.is(first - 1, "::") {
            let mut q = first - 2;
            if t.is(q, ">") {
                q = t.angle_open_back(q)?.checked_sub(1)?;
            }
            if !t.is_ident(q) {
                break;
            }
            first = q;
        }
        if !self.return_type_before(first) {
            return None;
        }
        let close = t.partner(i + 1)?;
        let body = self.c_family_body(close + 1)?;
        let qualified = first != i && !(first + 1 == i && t.is(first, "~"));
        let name: String = (first..=i).map(|k| t.text(k)).collect();
        let member_lang = matches!(self.lang, Lang::Script | Lang::Java | Lang::CSharp);
        let free = !qualified && !member_lang && self.top() != ScopeKind::Type;
        self.def(self.qualified(name), i, first, Some(i + 1), body, free)
    }

    /// Whether the token before a C-family name at `first` can end a return type or start a
    /// declaration.
    fn return_type_before(&self, first: usize) -> bool {
        let t = self.t;
        let Some(p) = first.checked_sub(1) else { return true };
        match t.kind(p) {
            Some(Kind::Ident) => !NOT_A_RETURN_TYPE.contains(&t.text(p)) && !CONTROL.contains(&t.text(p)) && t.prev(p) != "@",
            Some(Kind::Opaque) => true,
            Some(Kind::Punct) => match t.text(p) {
                "*" | "&" | "&&" | ">" | "}" | ";" | "{" | "]" => true,
                ":" => ACCESS_LABELS.contains(&t.prev(p)),
                _ => false,
            },
            _ => false,
        }
    }

    /// The body `{` after a C-family parameter list: qualifiers, trailing return types,
    /// `throws` lists, attributes and initializer lists.
    fn c_family_body(&self, mut m: usize) -> Option<usize> {
        let t = self.t;
        let mut throws = false;
        for _ in 0..96 {
            match (t.kind(m)?, t.text(m)) {
                (Kind::Punct, "{") => return Some(m),
                (Kind::Punct, ":") if matches!(self.lang, Lang::Cpp | Lang::Dart | Lang::CSharp) => return self.init_list(m + 1),
                (Kind::Punct, ":") if self.lang == Lang::Script => return self.body_after(m + 1, &["=", "=>"]),
                (Kind::Punct, "->" | "<" | ">" | "::" | "*" | "&" | "&&" | "." | "?" | "]") => {}
                (Kind::Punct, ",") if throws => {}
                (Kind::Punct, "(" | "[") => m = t.partner(m)?,
                (Kind::Ident, s) => throws |= s == "throws",
                _ => return None,
            }
            m += 1;
        }
        None
    }

    /// Items `a::b<T>(…)` / `a{…}` (C++) / `a = …` (Dart) separated by `,` up to the body.
    fn init_list(&self, mut m: usize) -> Option<usize> {
        let t = self.t;
        loop {
            let start = m;
            while t.is_ident(m) || matches!(t.text(m), "::" | ".") {
                m = t.skip_angles(m + 1)?;
            }
            if m == start {
                return None;
            }
            match t.text(m) {
                "(" => m = t.partner(m)? + 1,
                "{" if self.lang == Lang::Cpp => m = t.partner(m)? + 1,
                "=" if self.lang == Lang::Dart => {
                    m += 1;
                    while !matches!(t.text(m), "," | "{") {
                        match t.text(m) {
                            "(" | "[" => m = t.partner(m)?,
                            ";" | "}" | "" => return None,
                            _ => {}
                        }
                        m += 1;
                    }
                }
                _ => return None,
            }
            if t.is(m, "...") {
                m += 1;
            }
            match t.text(m) {
                "," => m += 1,
                "{" => return Some(m),
                _ => return None,
            }
        }
    }
}
