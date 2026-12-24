//! Whole-program Rust struct/enum property mangling (`js-minify=on`).
//!
//! Under `js-minify`, [`crate::naming::Namer::field_ident`] tags every Rust struct/enum field
//! identifier with [`crate::naming::FIELD_MANGLE_PREFIX`] (`$f$`). Because that prefix never
//! appears on runtime slot keys (`buf`, `off`, `len`, `ptr`, `meta`, `w`, `sc`, `$`), DOM/JS
//! built-in properties, or `wasm-bindgen` bindings, this link-time pass can safely shorten every
//! `$f$<field>` property identifier — and every exact `"$f$<field>"` slot key string literal —
//! to the shortest available 1–2 char name ordered by whole-program frequency.

use std::collections::{BTreeMap, BTreeSet};

use crate::jsast;
use crate::naming::FIELD_MANGLE_PREFIX;

use super::Names;

/// Property names that must never be assigned to a mangled Rust struct/enum field, because the
/// runtime shim or JS object protocol inspects them via duck-typing or prototype lookup.
const RESERVED_PROPS: &[&str] = &[
    "$",
    "TAG",
    "buf",
    "off",
    "len",
    "ptr",
    "meta",
    "w",
    "sc",
    "data",
    "length",
    "buffer",
    "BYTES_PER_ELEMENT",
    "then",
    "toJSON",
    "toString",
    "valueOf",
    "constructor",
    "prototype",
    "__proto__",
    "slice",
    "_linAddr",
    "_enumLinAddr",
    "_enumWrite",
    "_ls",
    "prim1",
    "prim2",
    "prim3",
    "prim4",
    "strong",
    "weak",
    "value",
];

/// Computes the whole-program `$f$<field> -> <short>` rename table across `corpus`, assigning the
/// shortest safe 1–2 char property names to the most frequent Rust struct/enum fields.
pub(crate) fn prop_renames(corpus: &str) -> BTreeMap<String, String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for_each_mangled_field(corpus, |_, ident| {
        *counts.entry(ident).or_default() += 1;
    });
    if counts.is_empty() {
        return BTreeMap::new();
    }

    let mut order: Vec<(&str, usize)> = counts.into_iter().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));

    let excluded: BTreeSet<String> = RESERVED_PROPS.iter().map(|s| (*s).to_owned()).collect();
    let mut names = Names::locals(&excluded);
    order.into_iter().map(|(name, _)| (name.to_owned(), names.take())).collect()
}

/// Rewrites every `$f$<field>` property identifier and `"$f$<field>"` slot-key string literal in
/// `text` according to `renames`.
pub(crate) fn apply_prop_renames(text: &str, renames: &BTreeMap<String, String>) -> String {
    if renames.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for_each_mangled_field(text, |at, ident| {
        if let Some(short) = renames.get(ident) {
            out.push_str(&text[cursor..at]);
            out.push_str(short);
            cursor = at + ident.len();
        }
    });
    out.push_str(&text[cursor..]);
    out
}

/// Visits every `$f$<field>` property read/key and every exact `"$f$<field>"` string literal in
/// `text`, yielding `(byte_offset, "$f$<field>")`.
fn for_each_mangled_field<'a>(text: &'a str, mut f: impl FnMut(usize, &'a str)) {
    let bytes = text.as_bytes();
    let prefix = FIELD_MANGLE_PREFIX.as_bytes();
    let start = |c: u8| c.is_ascii_alphabetic() || c == b'_' || c == b'$';
    let part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    let mut previous = 0u8;
    let mut i = 0usize;

    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let inner_start = i + 1;
                i += 1;
                let mut escaped = false;
                while i < bytes.len() {
                    match bytes[i] {
                        b'\\' => {
                            escaped = true;
                            i += 2;
                        }
                        b'"' => {
                            let inner_end = i;
                            i += 1;
                            if !escaped {
                                let inner = &text[inner_start..inner_end];
                                if inner.starts_with(FIELD_MANGLE_PREFIX)
                                    && inner.len() > FIELD_MANGLE_PREFIX.len()
                                    && jsast::is_plain_ident(inner)
                                {
                                    f(inner_start, inner);
                                }
                            }
                            break;
                        }
                        _ => i += 1,
                    }
                }
                previous = b'"';
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            c if start(c) => {
                let mut end = i;
                while end < bytes.len() && part(bytes[end]) {
                    end += 1;
                }
                if bytes[i..end].len() > prefix.len() && bytes[i..end].starts_with(prefix) {
                    let mut after = end;
                    while after < bytes.len() && (bytes[after] == b' ' || bytes[after] == b'\n') {
                        after += 1;
                    }
                    let is_read = i > 0 && bytes[i - 1] == b'.';
                    let is_key = bytes.get(after) == Some(&b':')
                        && bytes.get(after + 1) != Some(&b':')
                        && matches!(previous, b'{' | b',');
                    if is_read || is_key {
                        f(i, &text[i..end]);
                    }
                }
                previous = bytes[end - 1];
                i = end;
            }
            c if c.is_ascii_digit() => {
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.') {
                    i += 1;
                }
                previous = bytes[i - 1];
            }
            b' ' | b'\n' | b'\t' | b'\r' => i += 1,
            other => {
                previous = other;
                i += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mangles_struct_props_and_slot_keys_without_touching_runtime_or_plain_strings() {
        let input = concat!(
            "function $a(a){let b={$f$generation:1,$f$runtime_id:a.$f$generation};",
            "let c={buf:b,off:\"$f$runtime_id\"};",
            "let d=\"hello $f$generation world\";",
            "return c.buf[c.off]+b.$f$generation+a.length+a.$}\n",
        );
        let renames = prop_renames(input);
        assert_eq!(renames.get("$f$generation").map(String::as_str), Some("a"));
        assert_eq!(renames.get("$f$runtime_id").map(String::as_str), Some("b"));
        let out = apply_prop_renames(input, &renames);
        assert_eq!(
            out,
            concat!(
                "function $a(a){let b={a:1,b:a.a};",
                "let c={buf:b,off:\"b\"};",
                "let d=\"hello $f$generation world\";",
                "return c.buf[c.off]+b.a+a.length+a.$}\n",
            )
        );
    }

    #[test]
    fn never_assigns_reserved_runtime_or_js_property_names() {
        let mut corpus = String::new();
        for i in 0..80 {
            corpus.push_str(&format!("a.$f$field_{i};"));
        }
        let renames = prop_renames(&corpus);
        for short in renames.values() {
            assert!(!RESERVED_PROPS.contains(&short.as_str()), "assigned reserved prop `{short}`");
            assert!(!jsast::is_reserved(short), "assigned JS keyword `{short}`");
            assert!(!short.starts_with('$'), "property collided with `$` namespace: `{short}`");
        }
    }
}
