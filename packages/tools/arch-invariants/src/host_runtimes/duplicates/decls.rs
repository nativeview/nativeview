//! Type declarations of one Swift, Java, Kotlin, Dart, C-family or TypeScript file, at the top
//! level and nested in types, extensions and namespaces. Function bodies, initializers and
//! parameter lists are skipped whole: a type local to a function is no API.

use crate::dup_functions::tokenize::{Kind, Tokens};
use crate::source::lines::LineIndex;
use crate::source_lexer::Lang;

/// One type declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeDecl {
    /// Simple name, without Swift / Kotlin backticks.
    pub name: String,
    /// The enclosing type or extension (`Outer`, `Outer.Middle`); empty at the top level.
    pub owner: String,
    pub line: usize,
    /// Names in the header after the declared one: supertypes and their type arguments.
    pub header: Vec<String>,
    /// Not reachable from other files, by itself or through its owner.
    pub is_private: bool,
}

/// The type declarations of `text`, in source order.
pub fn type_decls(lang: Lang, text: &str) -> Vec<TypeDecl> {
    let Some(t) = Tokens::new(lang, text) else {
        return Vec::new();
    };
    let mut scan = Scan { lang, t: &t, lines: LineIndex::new(text), out: Vec::new() };
    scan.scope(0, t.len(), &Scope::default());
    scan.out
}

/// Declaration modifiers that say nothing about visibility.
const MODIFIERS: &[&str] = &[
    "final", "abstract", "sealed", "data", "value", "indirect", "annotation", "base", "nonisolated", "static", "strictfp",
    "inner", "expect", "actual", "inline", "external", "const", "fun", "distributed", "export", "declare", "default",
    "typedef", "companion",
];

/// Words that start the next Kotlin declaration, so a class before them has no body.
const KOTLIN_STARTS: &[&str] = &[
    "fun", "val", "var", "class", "interface", "object", "typealias", "import", "enum", "data", "sealed", "open", "abstract",
    "final", "override", "annotation", "companion", "init", "suspend", "inline", "operator", "infix", "tailrec", "external",
    "expect", "actual", "value", "inner", "lateinit", "const", "public", "private", "internal", "protected", "constructor", "@",
];

/// Names that follow a type keyword without being declared by it (`class func`, `class extends`).
const NOT_A_NAME: &[&str] = &["func", "var", "let", "subscript", "override", "init", "extends", "implements", "class", "interface", "in", "is"];

#[derive(Clone, Default)]
struct Scope {
    owner: String,
    is_private: bool,
    /// A C++ class or struct: `private:` labels apply.
    has_access_labels: bool,
    /// Members before the first access label are private.
    starts_private: bool,
}

/// A declared type: its name token, its body's `{` and where scanning goes on.
struct Found {
    name: usize,
    body: Option<usize>,
    next: usize,
}

struct Scan<'t, 'a> {
    lang: Lang,
    t: &'t Tokens<'a>,
    lines: LineIndex,
    out: Vec<TypeDecl>,
}

impl Scan<'_, '_> {
    const fn is_c_family(&self) -> bool {
        matches!(self.lang, Lang::C | Lang::Cpp)
    }

    /// Past the bracket group opening at `k`.
    fn past_group(&self, k: usize) -> usize {
        self.t.partner(k).map_or(k, |close| close.max(k)) + 1
    }

    fn scope(&mut self, start: usize, end: usize, scope: &Scope) {
        let t = self.t;
        let mut section_private = scope.starts_private;
        let mut marked_private = false;
        let mut k = start;
        while k < end {
            let text = t.text(k);
            match t.kind(k) {
                Some(Kind::Punct) => match text {
                    "(" | "[" => k = self.past_group(k),
                    "{" => {
                        k = self.past_group(k);
                        marked_private = false;
                    }
                    "@" => k = self.annotation(k, scope),
                    _ => {
                        marked_private &= text != ";" && text != "}";
                        k += 1;
                    }
                },
                Some(Kind::Ident) => {
                    let label = scope.has_access_labels && t.is(k + 1, ":");
                    match text {
                        "private" | "fileprivate" | "protected" if label => section_private = true,
                        "public" if label => section_private = false,
                        "private" | "fileprivate" => marked_private = true,
                        "public" | "open" | "internal" | "package" | "protected" => marked_private = false,
                        _ if MODIFIERS.contains(&text) => {}
                        _ => {
                            let is_private = scope.is_private || section_private || marked_private;
                            marked_private = false;
                            k = self.word(k, end, scope, is_private);
                            continue;
                        }
                    }
                    k += 1;
                }
                _ => k += 1,
            }
        }
    }

    /// Past the annotation, attribute or Objective-C directive at the `@` at `k`.
    fn annotation(&mut self, k: usize, scope: &Scope) -> usize {
        let t = self.t;
        if self.is_c_family() {
            // `@interface Foo : Base`, `@protocol Foo <Base>`; no category, extension or forward
            // declaration (`@interface Foo (Bar)`, `@protocol Foo;`).
            if matches!(t.text(k + 1), "interface" | "protocol") && t.is_ident(k + 2) && !matches!(t.text(k + 3), "(" | ";" | ",") {
                self.push(k + 2, k + 3, scope, scope.is_private);
            }
            return k + 2;
        }
        // Java `@interface Foo {` declares a type.
        if self.lang == Lang::Java && t.is(k + 1, "interface") {
            return k + 1;
        }
        let mut at = k + 1;
        if self.lang == Lang::Kotlin && t.is(at + 1, ":") && t.is_ident(at + 2) {
            at += 2; // `@file:JvmName`
        }
        while t.is_ident(at) && t.is(at + 1, ".") && t.is_ident(at + 2) {
            at += 2;
        }
        at += 1;
        if t.is(at, "<") {
            at = t.skip_angles(at).unwrap_or(at + 1);
        }
        if t.is(at, "(") { self.past_group(at) } else { at }
    }

    /// The identifier at `k`: a type, extension or namespace is recorded and entered.
    fn word(&mut self, k: usize, end: usize, scope: &Scope, is_private: bool) -> usize {
        let t = self.t;
        let text = t.text(k);
        if matches!(t.prev(k), "." | "::" | "?.") {
            return k + 1;
        }
        if self.is_c_family() {
            return self.c_family_word(k, end, scope, is_private);
        }
        if text == "extension" && self.lang == Lang::Swift {
            return self.extension(k, scope, is_private);
        }
        let Some(found) = self.managed_type(k) else { return self.companion(k, scope, is_private) };
        self.enter(&found, scope, is_private, false);
        found.next
    }

    /// Kotlin `companion object {`: its members belong to the enclosing class.
    fn companion(&mut self, k: usize, scope: &Scope, is_private: bool) -> usize {
        if self.lang == Lang::Kotlin && self.t.is(k, "object") && self.t.prev(k) == "companion" && self.t.is(k + 1, "{") {
            let next = self.past_group(k + 1);
            self.scope(k + 2, next - 1, &Scope { is_private, ..scope.clone() });
            return next;
        }
        k + 1
    }

    /// Swift `extension Foo.Bar: P {`.
    fn extension(&mut self, k: usize, scope: &Scope, is_private: bool) -> usize {
        let Some(body) = self.body_after(k + 1) else { return k + 1 };
        let mut owner = clean(self.t.text(k + 1)).to_string();
        let mut at = k + 2;
        while self.t.is(at, ".") {
            owner = format!("{owner}.{}", clean(self.t.text(at + 1)));
            at += 2;
        }
        let next = self.past_group(body);
        self.scope(body + 1, next - 1, &Scope { owner: join(&scope.owner, &owner), is_private, ..Scope::default() });
        next
    }

    /// The type a Swift, Java, Kotlin, Dart or TypeScript keyword at `k` declares.
    fn managed_type(&self, k: usize) -> Option<Found> {
        let t = self.t;
        let word = t.text(k);
        let mut name = k + 1;
        let is_type = match self.lang {
            Lang::Swift => matches!(word, "class" | "struct" | "enum" | "actor" | "protocol"),
            Lang::Java => matches!(word, "class" | "interface" | "enum" | "record"),
            // `enum class Foo` is found at `class`, like Dart `mixin class` / `interface class`.
            Lang::Kotlin => matches!(word, "class" | "interface" | "object"),
            Lang::Dart if word == "extension" && t.is(name, "type") => {
                name += if t.is(name + 1, "const") { 2 } else { 1 };
                true
            }
            Lang::Dart => matches!(word, "class" | "enum" | "mixin"),
            Lang::Script => matches!(word, "class" | "interface" | "enum") || (word == "type" && self.is_object_alias(k)),
            _ => false,
        };
        if !is_type || !t.is_ident(name) || NOT_A_NAME.contains(&t.text(name)) {
            return None;
        }
        let body = self.body_after(name + 1);
        Some(Found { name, body, next: body.map_or(name + 1, |b| self.past_group(b)) })
    }

    /// TypeScript `type Foo<T> = {`: an object type; any other alias only names another type.
    fn is_object_alias(&self, k: usize) -> bool {
        self.t.skip_angles(k + 2).is_some_and(|eq| self.t.is(eq, "=") && self.t.is(eq + 1, "{"))
    }

    /// The `{` of the declaration whose header goes on at `k`; `None` when it has no body.
    fn body_after(&self, mut k: usize) -> Option<usize> {
        let t = self.t;
        while k < t.len() {
            match t.text(k) {
                "{" => return Some(k),
                "(" | "[" => k = self.past_group(k),
                "<" => k = t.skip_angles(k).unwrap_or(k + 1),
                ";" | "}" => return None,
                "=" if self.lang != Lang::Script => return None,
                word if self.lang == Lang::Kotlin && KOTLIN_STARTS.contains(&word) => {
                    // `class Foo @Inject private constructor(…) {`.
                    let header_end = (k..t.len()).find(|&i| !t.is_ident(i) && !matches!(t.text(i), "@" | "."))?;
                    let declares = |i| matches!(t.text(i), "class" | "interface" | "object" | "fun");
                    if t.prev(header_end) != "constructor" || (k..header_end).any(declares) {
                        return None;
                    }
                    k = header_end;
                }
                _ => k += 1,
            }
        }
        None
    }

    fn c_family_word(&mut self, k: usize, end: usize, scope: &Scope, is_private: bool) -> usize {
        let t = self.t;
        match t.text(k) {
            "template" => t.skip_angles(k + 1).unwrap_or(k + 1),
            "extern" if t.kind(k + 1) == Some(Kind::Literal) && t.is(k + 2, "{") => {
                let next = self.past_group(k + 2);
                self.scope(k + 3, next - 1, scope);
                next
            }
            "namespace" => {
                let Some(open) = (k + 1..end).find(|&i| !t.is_ident(i) && !t.is(i, "::")).filter(|&i| t.is(i, "{")) else {
                    return k + 1;
                };
                let next = self.past_group(open);
                self.scope(open + 1, next - 1, &Scope { is_private: is_private || open == k + 1, ..scope.clone() });
                next
            }
            keyword @ ("class" | "struct" | "union" | "enum") => {
                let Some(found) = self.c_family_type(k) else { return k + 1 };
                self.enter(&found, scope, is_private, keyword == "class");
                found.next
            }
            _ => k + 1,
        }
    }

    /// The definition a `class` / `struct` / `union` / `enum` at `k` opens: `struct Foo {`,
    /// `class NV_API Foo final : Base {`, `enum class Foo : int {`, `typedef struct { … } Foo;`.
    fn c_family_type(&self, k: usize) -> Option<Found> {
        let t = self.t;
        let mut name = None;
        let mut i = k + 1;
        loop {
            match t.text(i) {
                "{" | ":" => break,
                "class" | "struct" | "final" | "::" => i += 1,
                "[" => i = self.past_group(i),
                "alignas" | "__attribute__" | "__declspec" => i = self.past_group(i + 1),
                "<" => i = t.skip_angles(i)?,
                _ if t.is_ident(i) => {
                    name = Some(i);
                    i += 1;
                }
                _ => return None,
            }
        }
        let body = (i..t.len()).find(|&b| matches!(t.text(b), "{" | ";" | "=" | ")")).filter(|&b| t.is(b, "{"))?;
        let next = self.past_group(body);
        if name.is_none() && t.prev(k) == "typedef" && t.is_ident(next) {
            name = Some(next);
        }
        Some(Found { name: name?, body: Some(body), next })
    }

    /// Records `found` and scans its body as a type scope.
    fn enter(&mut self, found: &Found, scope: &Scope, is_private: bool, starts_private: bool) {
        self.push(found.name, found.body.unwrap_or(found.next), scope, is_private);
        if let Some(body) = found.body {
            let owner = join(&scope.owner, clean(self.t.text(found.name)));
            let end = self.past_group(body) - 1;
            // Script object types and class bodies hold members, never nested types.
            if self.lang != Lang::Script {
                self.scope(body + 1, end, &Scope { owner, is_private, has_access_labels: self.is_c_family(), starts_private });
            }
        }
    }

    /// Records the type named at `name` whose header ends at `header_end`.
    fn push(&mut self, name: usize, header_end: usize, scope: &Scope, is_private: bool) {
        let tok = self.t.toks[name];
        let header = (name + 1..header_end).filter(|&i| self.t.is_ident(i)).map(|i| clean(self.t.text(i)).to_string()).collect();
        let name = clean(tok.text);
        self.out.push(TypeDecl {
            name: name.to_string(),
            owner: scope.owner.clone(),
            line: self.lines.line_of(tok.offset as usize),
            header,
            is_private: is_private || (self.lang == Lang::Dart && name.starts_with('_')),
        });
    }
}

/// `` `Foo` `` declares `Foo`.
fn clean(name: &str) -> &str {
    name.trim_matches('`')
}

fn join(owner: &str, name: &str) -> String {
    if owner.is_empty() { name.to_string() } else { format!("{owner}.{name}") }
}
