//! Share repeated string values within a minified output unit after item and field renaming.

use std::collections::{BTreeMap, BTreeSet};

use super::{IdentKind, Names, items::visit_tokens, rt_aliases::prelude_insert_offset};

/// The only sites considered are entire arguments, initializers, elements and field values.
/// In particular a directive, module specifier, quoted key, or a token adjacent to a keyword
/// (e.g. `return"x"`) can never be replaced. No string is decoded or re-escaped.
pub(crate) fn pool_strings(text: String) -> String {
    let start = prelude_insert_offset(&text);
    let bytes = text.as_bytes();
    let mut excluded = BTreeSet::new();
    let mut counts = BTreeMap::<&str, usize>::new();
    let mut sites = Vec::new();
    visit_tokens(
        &text,
        |_, name, kind| {
            if kind == IdentKind::Code && (name.starts_with('$') || name == "eval") {
                excluded.insert(name.to_owned());
            }
        },
        |at, literal| {
            if at > start
                && literal.len() > 2
                && matches!(bytes[at - 1], b'(' | b',' | b'[' | b'=' | b':')
                && matches!(bytes.get(at + literal.len()), Some(b')' | b',' | b']' | b';' | b'}'))
            {
                *counts.entry(literal).or_default() += 1;
                sites.push((at, literal));
            }
        },
    );
    if excluded.contains("eval") {
        return text;
    }
    let mut ranked: Vec<_> = counts.into_iter().filter(|(_, n)| *n > 1).collect();
    ranked.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let mut names = Names::items(&excluded);
    let mut pool = BTreeMap::new();
    let mut declarations = String::new();
    let mut savings = 0;
    for (literal, n) in ranked {
        let name = names.take();
        // One separator, the name, '=' and the original literal. Account for the shared
        // 'const ' and final newline once the full set of profitable bindings is known.
        let saved = n * literal.len().saturating_sub(name.len());
        let cost = 2 + name.len() + literal.len();
        if saved <= cost {
            continue;
        }
        savings += saved - cost;
        declarations.push_str(&name);
        declarations.push('=');
        declarations.push_str(literal);
        declarations.push(',');
        pool.insert(literal, name);
    }
    if savings <= "const \n".len() {
        return text;
    }
    declarations.pop();
    let mut result = String::with_capacity(text.len() - savings + "const \n".len());
    result.push_str(&text[..start]);
    result.push_str("const ");
    result.push_str(&declarations);
    let mut cursor = start;
    if text[start..].starts_with("const ") {
        result.push(',');
        cursor += "const ".len();
    } else {
        result.push_str(";\n");
    }
    for (at, literal) in sites {
        if let Some(name) = pool.get(literal) {
            result.push_str(&text[cursor..at]);
            result.push_str(name);
            cursor = at + literal.len();
        }
    }
    result.push_str(&text[cursor..]);
    result
}
