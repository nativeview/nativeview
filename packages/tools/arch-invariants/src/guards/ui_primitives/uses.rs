//! What the production code of one Rust file declares, imports and really uses, from its token
//! stream (macro input such as `view! { … }` included; comments, literals and `#[cfg(test)]` items
//! excluded). An import alone is no use.

use std::collections::BTreeSet;

use crate::dup_functions::tokenize::{Kind, Tokens};
use crate::source_lexer::Lang;

/// One name a `use` item binds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import<'a> {
    pub path: Vec<&'a str>,
    pub binding: &'a str,
    pub is_pub: bool,
}

/// One file's exported components, imports and used paths.
#[derive(Debug, Default)]
pub struct RustUses<'a> {
    /// `pub fn UpperCamel`.
    pub components: BTreeSet<&'a str>,
    pub imports: Vec<Import<'a>>,
    /// Every path outside `use` items, its first segment expanded through the imports.
    pub paths: BTreeSet<Vec<&'a str>>,
}

impl<'a> RustUses<'a> {
    /// # Panics
    /// When the file does not lex (every workspace Rust file must).
    pub fn parse(rel: &str, text: &'a str) -> Self {
        let Some(t) = Tokens::new(Lang::Rust, text) else {
            #[expect(clippy::panic, reason = "workspace Rust files must lex")]
            {
                panic!("{rel}: Rust source does not lex")
            }
        };
        let mut uses = Self::default();
        let mut raw: Vec<Vec<&'a str>> = Vec::new();
        let mut k = 0;
        while k < t.len() {
            if !t.is_ident(k) {
                k += 1;
            } else if t.is(k, "use") && (t.is_ident(k + 1) || matches!(t.text(k + 1), "::" | "{")) {
                let is_pub = matches!(t.prev(k), "pub" | ")");
                k = uses.import(&t, k + 1, &[], is_pub);
            } else if matches!(t.prev(k), "." | "::") {
                k += 1;
            } else {
                if t.is(k, "pub") && t.is(k + 1, "fn") && t.text(k + 2).starts_with(|c: char| c.is_ascii_uppercase()) {
                    uses.components.insert(t.text(k + 2));
                    k += 3;
                    continue;
                }
                let mut path = vec![t.text(k)];
                while t.is(k + 1, "::") && t.is_ident(k + 2) {
                    path.push(t.text(k + 2));
                    k += 2;
                }
                raw.push(path);
                k += 1;
            }
        }
        for path in raw {
            let expanded: Vec<_> =
                uses.imports.iter().filter(|i| i.binding == path[0]).map(|i| [&i.path[..], &path[1..]].concat()).collect();
            if expanded.is_empty() {
                uses.paths.insert(path);
            } else {
                uses.paths.extend(expanded);
            }
        }
        uses
    }

    /// Records the use tree at `k` below `prefix`; the token after it.
    fn import(&mut self, t: &Tokens<'a>, mut k: usize, prefix: &[&'a str], is_pub: bool) -> usize {
        let mut path = prefix.to_vec();
        loop {
            match t.text(k) {
                "::" => k += 1,
                "{" => {
                    let close = t.partner(k).unwrap_or(t.len());
                    k += 1;
                    while k < close {
                        k = if t.is(k, ",") { k + 1 } else { self.import(t, k, &path, is_pub).max(k + 1) };
                    }
                    return close + 1;
                }
                "as" => {
                    let binding = t.text(k + 1);
                    self.bind(path, binding, is_pub);
                    return k + 2;
                }
                segment if t.kind(k) == Some(Kind::Ident) => {
                    path.push(segment);
                    k += 1;
                }
                // `*` binds names this scan cannot know.
                "*" => return k + 1,
                _ => {
                    let binding = path.iter().rev().find(|s| **s != "self").copied().unwrap_or_default();
                    self.bind(path, binding, is_pub);
                    return k;
                }
            }
        }
    }

    fn bind(&mut self, mut path: Vec<&'a str>, binding: &'a str, is_pub: bool) {
        if path.len() > 1 && path.last() == Some(&"self") {
            path.pop();
        }
        self.imports.push(Import { path, binding, is_pub });
    }
}
