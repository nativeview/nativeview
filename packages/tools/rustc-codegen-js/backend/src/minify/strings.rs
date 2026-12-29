//! Share repeated string values within a minified output unit after item and field renaming.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use super::{IdentKind, Names, items::visit_tokens, rt_aliases::prelude_insert_offset};

const DECL: &str = "const ";

/// One separator, the name, '=' and the original literal, excluding the shared statement.
fn net_bytes(literal: &str, count: usize, width: usize) -> usize {
    let saved = count * literal.len().saturating_sub(width);
    saved.saturating_sub(2 + width + literal.len())
}

/// The only sites considered are entire arguments, initializers, elements and field values.
/// In particular a directive, module specifier, quoted key, or a token adjacent to a keyword
/// (e.g. `return"x"`) can never be replaced. No string is decoded or re-escaped.
pub(crate) fn pool_strings(text: String) -> String {
    let start = prelude_insert_offset(&text);
    let mut excluded = BTreeSet::new();
    let mut counts = BTreeMap::<&str, usize>::new();
    let mut sites = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let bytes = line.as_bytes();
        let declaration = line.starts_with(DECL);
        visit_tokens(
            line,
            |_, name, kind| {
                if kind == IdentKind::Code && (name.starts_with('$') || name == "eval") {
                    excluded.insert(name.to_owned());
                }
            },
            |at, literal| {
                // Short payloads cost a context load and a TDZ check for minimal savings.
                if at == 0 || offset < start || literal.len() <= 6 {
                    return;
                }
                let next = bytes.get(at + literal.len());
                // Leave a direct const binding alone. Its initializer may run after other
                // uses, so pool those independently. An equality test is an inline use.
                if declaration
                    && bytes[at - 1] == b'='
                    && bytes.get(at.wrapping_sub(2)) != Some(&b'=')
                    && matches!(next, Some(b',' | b';'))
                {
                    return;
                }
                if matches!(bytes[at - 1], b'(' | b',' | b'[' | b'=' | b':')
                    && matches!(next, Some(b')' | b',' | b']' | b';' | b'}'))
                {
                    *counts.entry(literal).or_default() += 1;
                    sites.push((offset + at, literal));
                }
            },
        );
        offset += line.len();
    }
    if counts.is_empty() || excluded.contains("eval") {
        return text;
    }
    let mut names = Names::items(&excluded);
    let width = names.peek().len();
    let mut ranked: Vec<_> = counts.into_iter().filter(|(_, n)| *n > 1).collect();
    ranked.sort_unstable_by_key(|&(s, n)| (Reverse(net_bytes(s, n, width)), s));
    let mut pool = BTreeMap::new();
    let mut declarations = String::new();
    let mut savings = 0;
    for (literal, n) in ranked {
        // Recheck at the actual width when we cross an alphabet boundary.
        let width = names.peek().len();
        let net = net_bytes(literal, n, width);
        if net == 0 || literal.len() < width + 3 {
            continue;
        }
        let name = names.take();
        savings += net;
        declarations.push_str(&name);
        declarations.push('=');
        declarations.push_str(literal);
        declarations.push(',');
        pool.insert(literal, name);
    }
    let merge = text[start..].starts_with(DECL);
    let overhead = if merge { 0 } else { DECL.len() + 1 };
    if savings <= overhead {
        return text;
    }
    let mut result = String::with_capacity(text.len() - savings + overhead);
    result.push_str(&text[..start]);
    result.push_str(DECL);
    let mut cursor = start;
    if merge {
        cursor += DECL.len();
    } else {
        declarations.pop();
        declarations.push_str(";\n");
    }
    result.push_str(&declarations);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_pool_ranks_net_savings_and_merges_only_profitable_values() {
        // Two uses save one byte net, but only if a const statement is already present.
        let pair = r#"["1234567","1234567"]"#;
        assert_eq!(pool_strings(format!("f({pair});")), format!("f({pair});"));
        assert_eq!(
            pool_strings(format!("const list={pair};")),
            r#"const $a="1234567",list=[$a,$a];"#
        );
        let source = r#"const x=["earlier","earlier"],y=["much longer payload","much longer payload"],z=["earlier"];"#;
        let pooled = pool_strings(source.into());
        assert!(pooled.starts_with(r#"const $a="much longer payload",$b="earlier","#), "{pooled}");
        let joined =
            r#"const x=1,$q="some long literal",y=["some long literal","some long literal"];"#;
        assert_eq!(
            pool_strings(joined.into()),
            r#"const $a="some long literal",x=1,$q="some long literal",y=[$a,$a];"#
        );
    }

    #[test]
    fn equality_in_a_const_initializer_is_an_inline_use() {
        let input = r#"const x=s==="some long literal",y=t==="some long literal";"#;
        assert_eq!(pool_strings(input.into()), r#"const $a="some long literal",x=s===$a,y=t===$a;"#);
    }

    #[test]
    fn string_pool_rejections_do_not_spend_names_or_hoist_short_values() {
        let repeated = r#""a","ab","u8","abc","abcd","#.repeat(60);
        let input = format!("const inputs=[{repeated}{}];", r#""longer literal","longer literal""#);
        let out = pool_strings(input);
        assert!(out.starts_with(r#"const $a="longer literal",inputs=["#), "{out}");
        assert!(out.contains(&repeated));
    }

    #[test]
    fn a_rejected_alias_remains_the_next_name_even_after_exclusions() {
        let excluded = BTreeSet::from(["$a".to_owned(), "$b".to_owned()]);
        let mut names = Names::items(&excluded);
        assert_eq!(names.peek(), "$c");
        assert_eq!(names.peek(), "$c");
        assert_eq!(names.take(), "$c");
        assert_eq!(names.take(), "$d");
    }
}
