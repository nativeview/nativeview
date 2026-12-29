//! Minification: shorter names, in two passes that run in two different places.
//!
//! `-Cllvm-args=js-minify=on` turns on three things at once. Two of them live here:
//!
//! * [`shorten_locals`] renames a function's **locals** — parameters, `let`s, the `$`-temporaries,
//!   the structurizer's labels — to `a`, `b`, `c`, ... It runs at codegen time, on the JavaScript
//!   AST, once per item.
//! * [`item_renames`] renames the program's **items** — every top level function, static and
//!   vtable whose name is not fixed — to `$a`, `$b`, `$c`, ... It runs at link time, on the
//!   finished program text, once.
//!
//! The third is the compact printer, which is `jsast::Style::Compact` and belongs to the printer.
//!
//! # Why the two passes cannot be one
//!
//! Renaming an item requires seeing every reference to it, which only the link step can: an item is
//! codegenned by whichever crate instantiated it and may be called from any other. But by the time
//! the link step runs, an item is *text* — `link/` splices printed declarations, it does not hold
//! ASTs, and there is no JavaScript parser in this backend to give it any. So the item pass is
//! textual, and the local pass, which needs scopes and therefore the AST, has to happen earlier,
//! where the whole program is not visible.
//!
//! That split is fine because the two namespaces are made disjoint by construction: **a generated
//! item name always starts with `$` and a generated local name never does.** A local can therefore
//! never shadow an item, whatever order the two passes run in and whichever crate each name came
//! from. It is also why the item pass may be textual without being a guess — see below.
//!
//! # Why a textual item rename is sound
//!
//! The pass never asks what an identifier *is*. It substitutes an identifier only when the exact
//! string is a name in the link step's own item table, which is the same table `link/` intersects
//! `refs` against. Three rules keep that from firing anywhere it should not:
//!
//! * string literals are skipped, so an enum variant's name, a def path or a zombie message that
//!   happens to spell an item name is left alone. A variant tag is the case that matters: it is
//!   compared with `===` against the same string the constructor built, and both sides have to keep
//!   whatever the Rust source called the variant;
//! * `//` comments are skipped, for the same reason;
//! * an identifier directly after a `.` is a property, and properties are a different namespace —
//!   the same structural argument `jsast::visit_idents` already relies on.
//!
//! The scanner needs no more than that because the text is this backend's own printer output, which
//! has no regular expression literals, no template literals, no single quoted strings and no block
//! comments.
//!
//! # The allocator
//!
//! js_of_ocaml's `js_assign.ml` documents the strategy and the measurements behind it: assign
//! `a`, `b`, ... to parameters positionally first (so that call sites and signatures across the
//! program share a spelling, which is what a compressor rewards), then take the remaining names in
//! order of *occurrence count*, giving each the shortest name still free. Greedy, no interference
//! graph, and measured there within 0.06% of the ILP optimum. The alphabet is jsoo's too: 54
//! characters may start an identifier and 64 may continue one, encoded little-endian so that the
//! common short names stay short — minus `$` in the leading position, which is what reserves that
//! namespace for the item pass.
//!
//! # What is deliberately not renamed
//!
//! * **Item names, at codegen time.** They carry the `$h` hash infix and are the link step's
//!   business; the local pass sees them as free identifiers and merely refuses to reuse them.
//! * **Fixed names** (`#[no_mangle]`, `#[export_name]`, an imported binding), at either pass.
//!   `counter_clicked` is called from `demo/index.html` and `rust_entry` from `scripts/entry.js`;
//!   renaming those would be renaming the program's public interface.
//! * **`__rt`, the imported bindings and the JavaScript globals.** They are free identifiers in
//!   every function that uses one, so the local pass already refuses to reuse their spellings;
//!   [`GLOBALS`] and [`IMPORT_PREFIX`] additionally refuse them in functions that do *not*, which
//!   is belt and braces at the price of a lookup.
//! * **`refs`.** A `JsItem`'s reference set is left exactly as codegen computed it. It is an
//!   over-approximation intersected with the item table, and local renaming cannot change which
//!   *item* names an item mentions; recomputing it would only swap one set of junk entries
//!   (`acc`, `_3`) for another (`a`, `b`), and the junk is what the intersection exists to discard.

use std::collections::{BTreeMap, BTreeSet};

use crate::item::{JsItem, LinkItem};
use crate::jsast::{self, ArrowBody, Expr, Stmt};

mod items;
mod locals;
mod props;
mod rt_aliases;
mod strings;
#[cfg(test)]
mod tests;

pub(crate) use items::*;
pub(crate) use locals::*;
pub(crate) use props::*;
pub(crate) use rt_aliases::*;
pub(crate) use strings::pool_strings;

/// Globals the emitted JavaScript reads. A generated name is never one of these.
///
/// The same list as `names.rs::RESERVED`, for the same reason and one step further along: a local
/// named `Math` would shadow the real one. In practice the allocator cannot reach a name this long
/// (three characters need more than 3445 distinct locals in one function), so this is insurance,
/// not a working rule.
///
/// `__rt` is the runtime shim under either module mode: a global the host defines in a script, the
/// imported namespace in an ES module. Shadowing it would break the same calls either way.
const GLOBALS: &[&str] = &[
    "__rt",
    "Array",
    "ArrayBuffer",
    "BigInt",
    "Boolean",
    "DataView",
    "Error",
    "Infinity",
    "Math",
    "NaN",
    "Number",
    "Object",
    "String",
    "Symbol",
    "Uint8Array",
    "arguments",
    "console",
    "eval",
    "globalThis",
    "undefined",
];

// -------------------------------------------------------------------------------------------
// The alphabet
// -------------------------------------------------------------------------------------------

/// The prefix a binding imported from the DOM runtime carries: `_$insert`, `_$template`.
///
/// No generated name ever starts with it, so however many locals a function has, none of them can
/// shadow an imported binding. A prefix rather than a list of names, because which bindings exist
/// is the DOM runtime's ABI and not this backend's business.
const IMPORT_PREFIX: &str = "_$";

/// Characters that may start a generated *local* name. js_of_ocaml's 54, minus `$`.
const LOCAL_FIRST: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_";
/// Characters that may continue any generated name. js_of_ocaml's 64.
const REST: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_$";

/// The `n`th name over an alphabet, little-endian: the last character varies fastest, so a low `n`
/// is a short name. Handing the low numbers to the frequent names is the whole of the strategy.
///
/// A direct port of js_of_ocaml's `Var_printer.Alphabet.to_string`.
fn nth_name(first: &str, rest: &str, n: usize) -> String {
    let (first, rest) = (first.as_bytes(), rest.as_bytes());
    // Fill backwards in one pass. Each continuation consumes at least one bit.
    let mut digits = [0; usize::BITS as usize + 1];
    let mut start = digits.len() - 1;
    let mut x = n;
    while x >= first.len() {
        x -= first.len();
        digits[start] = rest[x % rest.len()];
        start -= 1;
        x /= rest.len();
    }
    digits[start] = first[x];
    digits[start..].iter().copied().map(char::from).collect()
}

/// Hands out the shortest name not yet used and not in an exclusion set.
struct Names<'a> {
    first: &'static str,
    rest: &'static str,
    /// Prepended to every name, which is how the item pass claims the `$` namespace.
    prefix: &'static str,
    next: usize,
    excluded: &'a BTreeSet<String>,
}

impl<'a> Names<'a> {
    /// Names for locals and labels: `a`, `b`, ..., never starting with `$`.
    fn locals(excluded: &'a BTreeSet<String>) -> Names<'a> {
        Names { first: LOCAL_FIRST, rest: REST, prefix: "", next: 0, excluded }
    }

    /// Names for items: `$a`, `$b`, ..., which no local can ever be.
    fn items(excluded: &'a BTreeSet<String>) -> Names<'a> {
        Names { first: REST, rest: REST, prefix: "$", next: 0, excluded }
    }

    fn take(&mut self) -> String {
        let name = self.peek();
        self.next += 1;
        name
    }

    /// Skip unavailable spellings, leaving the first usable one for an accepted candidate.
    fn peek(&mut self) -> String {
        loop {
            let name = format!("{}{}", self.prefix, nth_name(self.first, self.rest, self.next));
            if jsast::is_reserved(&name)
                || name.starts_with(IMPORT_PREFIX)
                || self.excluded.contains(&name)
            {
                self.next += 1;
                continue;
            }
            return name;
        }
    }
}

/// Cursor-based string rewriter shared by item and property rename passes.
pub(super) struct RewriteSink<'a, 'b> {
    source: &'a str,
    renames: &'b BTreeMap<String, String>,
    out: String,
    cursor: usize,
}

impl<'a> RewriteSink<'a, '_> {
    #[inline]
    pub(super) fn visit(&mut self, at: usize, ident: &'a str) {
        if let Some(short) = self.renames.get(ident) {
            self.out.push_str(&self.source[self.cursor..at]);
            self.out.push_str(short);
            self.cursor = at + ident.len();
        }
    }
}

/// Rewrites every span yielded by `scan` whose text appears in `renames`.
pub(super) fn apply_renames_with<'a>(
    text: &'a str,
    renames: &BTreeMap<String, String>,
    scan: impl FnOnce(&'a str, &mut RewriteSink<'a, '_>),
) -> String {
    if renames.is_empty() {
        return text.to_owned();
    }
    let mut sink = RewriteSink {
        source: text,
        renames,
        out: String::with_capacity(text.len()),
        cursor: 0,
    };
    scan(text, &mut sink);
    sink.out.push_str(&text[sink.cursor..]);
    sink.out
}

// -------------------------------------------------------------------------------------------
// Pass 1: locals, at codegen time
// -------------------------------------------------------------------------------------------
