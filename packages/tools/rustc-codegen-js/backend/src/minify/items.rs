//! The whole program pass: renaming items once every reference to them is known.

use super::*;

/// The short name every item whose name is not fixed is renamed to: `$a`, `$b`, ...
///
/// `items` is the printed set, which is where both the names to rename and the names that must
/// survive come from, and `corpus` is the text those items were printed as. The two are separate
/// arguments because a split program is several files printed out of one item set, and one map over
/// the concatenation is what gives a name that crosses a file boundary the same spelling on both
/// sides. [`apply_renames`] does the rewriting.
pub(crate) fn item_renames(corpus: &str, items: &[&LinkItem]) -> BTreeMap<String, String> {
    let mut renamable: BTreeSet<String> = BTreeSet::new();
    let mut kept: BTreeSet<String> = BTreeSet::new();
    for item in items {
        let name = item.name.as_str().to_owned();
        // A fixed name is one something outside the program spells out: `rust_entry`,
        // `counter_clicked`, an imported binding. It is fixed whichever crate the item came from,
        // because a dependency's `#[no_mangle]` item is called by that name from outside too.
        if item.linkage.fixed_name.is_some() {
            kept.insert(name);
        } else {
            renamable.insert(name);
        }
    }
    if renamable.is_empty() {
        return BTreeMap::new();
    }

    // An item whose name is also a **property** name anywhere in the program keeps its own name.
    //
    // The two live in different JavaScript namespaces, but this pass rewrites text, and the
    // scanner below can tell a property read (`d.exp`) from a name in code position while an
    // object literal's *key* (`{ exp: e }`) reads exactly like one. Renaming the item would
    // rewrite the key with it and leave the reads looking for a field that is no longer there.
    //
    // It is a real collision rather than a hypothetical one: `compiler_builtins` exports `exp`,
    // and `core`'s float formatter passes a `flt2dec::Decoded` whose field is also `exp`, so any
    // program that formats an `f64` has both. Keeping one long name costs a few bytes; the
    // alternative is a silently wrong program.
    let mut properties: BTreeSet<&str> = BTreeSet::new();
    for_each_ident_kind(corpus, |_, ident, kind| {
        if kind == IdentKind::Property {
            properties.insert(ident);
        }
    });
    renamable.retain(|name| !properties.contains(name.as_str()));
    if renamable.is_empty() {
        return BTreeMap::new();
    }

    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for_each_ident(corpus, |_, ident| {
        if renamable.contains(ident) {
            *counts.entry(ident).or_default() += 1;
        } else if ident.starts_with('$') {
            kept.insert(ident.to_owned());
        }
    });

    let mut order: Vec<(&str, usize)> = counts.into_iter().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));

    let mut names = Names::items(&kept);
    order.into_iter().map(|(name, _)| (name.to_owned(), names.take())).collect()
}

/// Rewrites every identifier [`item_renames`] gave a short name.
///
/// An empty map leaves the text alone, byte for byte, which is what a program with nothing to
/// rename gets.
pub(crate) fn apply_renames(program: &str, renames: &BTreeMap<String, String>) -> String {
    apply_renames_with(program, renames, |text, sink| {
        for_each_ident(text, |at, ident| sink.visit(at, ident));
    })
}

/// Calls `f` with the byte offset and text of every identifier in *code* position.
///
/// Not a JavaScript lexer: a scanner for the subset this backend's printer emits, which has no
/// regular expression literals, no template literals, no single quoted strings and no block
/// comments. It skips double quoted strings and `//` comments, consumes numeric literals whole (so
/// that the `x` of `0x1f` and the `n` of `1n` are not read as names), and passes over an identifier
/// that directly follows a `.`, which is a property and so a different namespace.
pub(super) fn for_each_ident<'a>(text: &'a str, mut f: impl FnMut(usize, &'a str)) {
    for_each_ident_kind(text, |at, ident, kind| {
        if kind == IdentKind::Code {
            f(at, ident);
        }
    });
}

/// Where an identifier the scanner found sits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IdentKind {
    /// A name that denotes a binding: an item, a local, a parameter.
    Code,
    /// A member name, which is its object's namespace and not the program's: the `x` of `p.x`, and
    /// the key of an object literal entry.
    Property,
}

/// Calls `f` with the byte offset, the text and the [kind](IdentKind) of every identifier.
///
/// An object literal's key is reported as a property, which is what it is. It is recognised by the
/// shape the printer emits — a name directly after `{` or `,` and directly before `:` — and a
/// *label* (`outer: for (;;)`) can wear that shape too when it opens a block. Confusing the two
/// only ever costs a name its rename, never its meaning, so the ambiguity is resolved towards
/// calling it a property.
pub(crate) fn for_each_ident_kind<'a>(text: &'a str, f: impl FnMut(usize, &'a str, IdentKind)) {
    visit_tokens(text, f, |_, _| {});
}

/// The printer emits double-quoted strings. Visit them verbatim, delimiters included.
pub(super) fn visit_tokens<'a>(
    text: &'a str,
    mut f: impl FnMut(usize, &'a str, IdentKind),
    mut string: impl FnMut(usize, &'a str),
) {
    let bytes = text.as_bytes();
    let start = |c: u8| c.is_ascii_alphabetic() || c == b'_' || c == b'$';
    let part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    // The last character that was not whitespace, which is what says whether a name before a `:`
    // opens an object entry.
    let mut previous = 0u8;

    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let at = i;
                previous = b'"';
                i += 1;
                while i < bytes.len() {
                    match bytes[i] {
                        b'\\' => i += 2,
                        b'"' => {
                            i += 1;
                            string(at, &text[at..i]);
                            break;
                        }
                        _ => i += 1,
                    }
                }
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
                // The next character that is not a space, which tells a key from a plain name.
                let mut after = end;
                while after < bytes.len() && (bytes[after] == b' ' || bytes[after] == b'\n') {
                    after += 1;
                }
                let is_read = i > 0 && bytes[i - 1] == b'.';
                let is_key = bytes.get(after) == Some(&b':')
                    && bytes.get(after + 1) != Some(&b':')
                    && matches!(previous, b'{' | b',');
                let kind =
                    if is_read || is_key { IdentKind::Property } else { IdentKind::Code };
                f(i, &text[i..end], kind);
                previous = bytes[end - 1];
                i = end;
            }
            // A numeric literal, taken whole: its tail can hold letters (`0x1f`, `1n`, `1e3`).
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
