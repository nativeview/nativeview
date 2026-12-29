//! Link-time lazy initialization for heavy pure module-level `const` and `static` bindings.
//!
//! Under `--jitless`, eager top-level execution of large byte buffers (`__rt.utf8(...)`,
//! `__rt.b64a(...)`, `Array(N).fill(...)`) and large constant lookup tables delays first paint even
//! when the active page never touches those statics. Converting eligible internal bindings into
//! self-memoizing getter functions (`function $x(){return $x._??=$expr}`) moves initialization to
//! first use, keeps exact object identity across reads/mutations (including `static mut` array/
//! object contents), works seamlessly across ESM split chunks without extra module imports, and
//! eliminates module-load TDZ ordering constraints via JS function hoisting.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::item::{ItemKind, JsName, LinkItem};
use crate::minify::{IdentKind, for_each_ident_kind};

use super::inline::{find_matching_delim, next_non_ws, prev_non_ws};

#[cfg(test)]
mod tests;

/// Minimum RHS compact length to defer a pure array/object literal constant/static.
const MIN_LITERAL_DEFER_BYTES: usize = 256;
/// Maximum reference sites before inline call `()` overhead outweighs deferring a large literal table.
const MAX_LITERAL_DEFER_REFS: usize = 32;
/// Medium lookup table threshold (e.g. `flt2dec::POW5TO256`, Unicode offset tables) deferred when
/// referenced at most `MAX_MEDIUM_TABLE_REFS` times.
const MIN_MEDIUM_TABLE_BYTES: usize = 128;
const MAX_MEDIUM_TABLE_REFS: usize = 8;

/// Converts eligible heavy internal `const`/`static` bindings in `table` into lazy memoized
/// getters and rewrites every reference site `name` -> `name()`.
pub(super) fn defer_heavy_bindings(
    table: &mut BTreeMap<JsName, LinkItem>,
    reachable: &[JsName],
) -> usize {
    let mut properties: HashSet<String> = HashSet::new();
    let mut assigned: HashSet<String> = HashSet::new();
    let mut ref_counts: HashMap<String, usize> = HashMap::new();

    for name in reachable {
        let Some(item) = table.get(name) else { continue };
        let bytes = item.js.as_bytes();
        for_each_ident_kind(&item.js, |at, ident, kind| {
            if kind == IdentKind::Property {
                properties.insert(ident.to_owned());
                return;
            }
            if ident == name.as_str() {
                return;
            }
            *ref_counts.entry(ident.to_owned()).or_default() += 1;
            if is_assignment_lhs(bytes, at + ident.len()) {
                assigned.insert(ident.to_owned());
            }
        });
    }

    // Collect candidate bindings: internal `Const`/`Static` items with heavy, pure, non-nullish
    // initializers that are never directly reassigned or shadowed by property names.
    let mut candidates: BTreeMap<JsName, String> = BTreeMap::new();
    for name in reachable {
        let Some(item) = table.get(name) else { continue };
        if !matches!(item.kind, ItemKind::Const | ItemKind::Static) {
            continue;
        }
        if item.linkage.fixed_name.is_some()
            || item.linkage.root
            || item.linkage.exported
            || properties.contains(name.as_str())
            || assigned.contains(name.as_str())
        {
            continue;
        }
        let uses = ref_counts.get(name.as_str()).copied().unwrap_or(0);
        if uses == 0 {
            continue;
        }
        let Some(rhs) = extract_binding_rhs(item) else { continue };
        if !is_heavy_pure_initializer(rhs, uses) {
            continue;
        }
        candidates.insert(name.clone(), rhs.to_owned());
    }

    if candidates.is_empty() {
        return 0;
    }

    // Transitively promote pure internal `Const`/`Static` wrappers (e.g. a `static` slice
    // `{ buf: bytes$h0, off: 0, len: ... }` referencing a heavy decoded byte buffer) so the outer
    // wrapper becomes lazy too instead of forcing its heavy dependency to run eagerly at load.
    loop {
        let mut promoted = Vec::new();
        for name in reachable {
            if candidates.contains_key(name) {
                continue;
            }
            let Some(item) = table.get(name) else { continue };
            if !matches!(item.kind, ItemKind::Const | ItemKind::Static)
                || item.linkage.fixed_name.is_some()
                || item.linkage.root
                || item.linkage.exported
                || properties.contains(name.as_str())
                || assigned.contains(name.as_str())
            {
                continue;
            }
            if !item.refs.iter().any(|r| candidates.contains_key(r)) {
                continue;
            }
            let Some(rhs) = extract_binding_rhs(item) else { continue };
            if is_pure_non_nullish_wrapper(rhs) {
                promoted.push((name.clone(), rhs.to_owned()));
            }
        }
        if promoted.is_empty() {
            break;
        }
        for (name, rhs) in promoted {
            candidates.insert(name, rhs);
        }
    }

    // Reject any candidates participating in a reference cycle so mutually recursive statics
    // never turn into mutually recursive getters that overflow the call stack on first access.
    prune_cyclic_candidates(table, &mut candidates);

    // Never defer a binding referenced directly by an eager (non-deferred) module-level binding
    // (`Const`, `Static`, or `Vtable`), because eager evaluation would run the getter immediately
    // at module load anyway. Iterate to fixpoint in case dropping one exposes another.
    loop {
        let mut to_remove = Vec::new();
        for name in reachable {
            let Some(item) = table.get(name) else { continue };
            let is_eager_binding =
                (item.kind.is_binding() || item.kind == ItemKind::Vtable) && !candidates.contains_key(name);
            if !is_eager_binding {
                continue;
            }
            for r in &item.refs {
                if candidates.contains_key(r) {
                    to_remove.push(r.clone());
                }
            }
        }
        if to_remove.is_empty() {
            break;
        }
        for k in to_remove {
            candidates.remove(&k);
        }
    }

    if candidates.is_empty() {
        return 0;
    }

    let deferred_set: HashSet<String> = candidates.keys().map(|k| k.as_str().to_owned()).collect();
    let deferred_count = deferred_set.len();

    // Rewrite each deferred binding into a hoisted self-memoizing function declaration.
    for (name, rhs) in &candidates {
        if let Some(item) = table.get_mut(name) {
            let rewritten_rhs = rewrite_binding_reads(rhs, name.as_str(), &deferred_set);
            item.kind = ItemKind::Fn;
            item.js = format!(
                "function {n}(){{return {n}._??={rewritten_rhs}}}\n",
                n = name.as_str()
            );
        }
    }

    // Rewrite references in all other surviving reachable items.
    for name in reachable {
        if deferred_set.contains(name.as_str()) {
            continue;
        }
        let Some(item) = table.get_mut(name) else { continue };
        if !item.refs.iter().any(|r| deferred_set.contains(r.as_str())) {
            continue;
        }
        item.js = rewrite_binding_reads(&item.js, name.as_str(), &deferred_set);
    }

    deferred_count
}

fn prune_cyclic_candidates(
    table: &BTreeMap<JsName, LinkItem>,
    candidates: &mut BTreeMap<JsName, String>,
) {
    // 0 = unvisited, 1 = visiting (on stack), 2 = acyclic.
    let mut state: HashMap<JsName, u8> = HashMap::with_capacity(candidates.len());
    let mut cyclic: HashSet<JsName> = HashSet::new();
    let keys: Vec<JsName> = candidates.keys().cloned().collect();

    fn dfs(
        node: &JsName,
        table: &BTreeMap<JsName, LinkItem>,
        candidates: &BTreeMap<JsName, String>,
        state: &mut HashMap<JsName, u8>,
        cyclic: &mut HashSet<JsName>,
    ) -> bool {
        match state.get(node).copied().unwrap_or(0) {
            1 => {
                cyclic.insert(node.clone());
                return true;
            }
            2 => return cyclic.contains(node),
            _ => {}
        }
        state.insert(node.clone(), 1);
        let mut reaches_cycle = false;
        if let Some(item) = table.get(node) {
            for r in &item.refs {
                if candidates.contains_key(r) && dfs(r, table, candidates, state, cyclic) {
                    reaches_cycle = true;
                }
            }
        }
        state.insert(node.clone(), 2);
        if reaches_cycle {
            cyclic.insert(node.clone());
        }
        reaches_cycle
    }

    for k in &keys {
        if state.get(k).copied().unwrap_or(0) == 0 {
            dfs(k, table, candidates, &mut state, &mut cyclic);
        }
    }
    for c in cyclic {
        candidates.remove(&c);
    }
}

fn extract_binding_rhs(item: &LinkItem) -> Option<&str> {
    let code = item.code().trim();
    let rest = code
        .strip_prefix("const ")
        .or_else(|| code.strip_prefix("let "))?;
    let rest = rest.strip_prefix(item.name.as_str())?.trim_start();
    let rest = rest.strip_prefix('=')?.trim();
    let rhs = rest.trim_end_matches(';').trim();
    (!rhs.is_empty()).then_some(rhs)
}

fn is_guaranteed_non_nullish(rhs: &str) -> bool {
    let last = match rhs.len().checked_sub(1) {
        Some(l) => l,
        None => return false,
    };
    if rhs.starts_with('[') {
        return find_matching_delim(rhs, 0, b'[', b']') == Some(last);
    }
    if rhs.starts_with('{') {
        return find_matching_delim(rhs, 0, b'{', b'}') == Some(last);
    }
    for prefix in ["Array(", "new Array("] {
        if rhs.starts_with(prefix) {
            let open = prefix.len() - 1;
            let Some(close) = find_matching_delim(rhs, open, b'(', b')') else {
                return false;
            };
            if close == last {
                return true;
            }
            let rest = &rhs[close + 1..];
            return rest.starts_with(".fill(")
                && find_matching_delim(rest, 5, b'(', b')') == Some(rest.len() - 1);
        }
    }
    for prefix in [
        "new Uint8Array(",
        "__rt.utf8(",
        "__rt.b64a(",
        "__rt.b64(",
        "__rt.slice(",
        "__rt.lin_static(",
    ] {
        if rhs.starts_with(prefix) {
            return find_matching_delim(rhs, prefix.len() - 1, b'(', b')') == Some(last);
        }
    }
    false
}

fn is_pure_non_nullish_wrapper(rhs: &str) -> bool {
    is_guaranteed_non_nullish(rhs) && !has_impure_call_or_assign(rhs)
}

fn has_large_typed_array_alloc(rhs: &str) -> bool {
    let mut rest = rhs;
    while let Some(pos) = rest.find("new Uint8Array(") {
        let after = &rest[pos + "new Uint8Array(".len()..];
        let digits_len = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len > 0
            && after[..digits_len].parse::<usize>().is_ok_and(|n| n >= MIN_LITERAL_DEFER_BYTES)
        {
            return true;
        }
        if after.starts_with('[') && rhs.len() >= MIN_MEDIUM_TABLE_BYTES {
            return true;
        }
        rest = after;
    }
    false
}

fn is_heavy_pure_initializer(rhs: &str, uses: usize) -> bool {
    if !is_guaranteed_non_nullish(rhs) {
        return false;
    }

    let has_heavy_decode = rhs.contains("__rt.utf8(")
        || rhs.contains("__rt.b64a(")
        || rhs.contains("__rt.b64(")
        || rhs.contains(".fill(")
        || has_large_typed_array_alloc(rhs);
    let is_large_literal = (rhs.starts_with('[') || rhs.starts_with('{'))
        && ((rhs.len() >= MIN_LITERAL_DEFER_BYTES && uses <= MAX_LITERAL_DEFER_REFS)
            || (rhs.len() >= MIN_MEDIUM_TABLE_BYTES && uses <= MAX_MEDIUM_TABLE_REFS));
    if !has_heavy_decode && !is_large_literal {
        return false;
    }

    // Reject anything with assignments, arrows, or arbitrary calls outside known pure constructors.
    if has_impure_call_or_assign(rhs) {
        return false;
    }
    true
}

fn has_impure_call_or_assign(rhs: &str) -> bool {
    let bytes = rhs.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'\'' | b'`' | b'=' => return true,
            b'(' if matches!(prev_non_ws(bytes, i), Some(b')' | b']')) => return true,
            _ => i += 1,
        }
    }

    let is_part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    let mut impure = false;
    for_each_ident_kind(rhs, |at, ident, kind| {
        if impure {
            return;
        }
        let next = next_non_ws(bytes, at + ident.len());
        if kind == IdentKind::Property {
            if next == Some(b'(') {
                let is_rt_allowed = matches!(
                    ident,
                    "utf8" | "b64" | "b64a" | "slice" | "bytes_str" | "lin_static" | "box"
                ) && at >= 5
                    && &rhs[at - 5..at] == "__rt."
                    && (at == 5 || !is_part(bytes[at - 6]));
                if ident != "fill" && !is_rt_allowed {
                    impure = true;
                }
            }
            return;
        }
        if next == Some(b'(') && !matches!(ident, "Array" | "Uint8Array" | "BigInt") {
            impure = true;
            return;
        }
        if ident == "__rt" && bytes.get(at + 4) == Some(&b'.') {
            let prop_start = at + 5;
            let mut prop_end = prop_start;
            while prop_end < bytes.len() && is_part(bytes[prop_end]) {
                prop_end += 1;
            }
            let prop = &rhs[prop_start..prop_end];
            if !matches!(
                prop,
                "utf8" | "b64" | "b64a" | "slice" | "bytes_str" | "lin_static" | "box"
            ) {
                impure = true;
            }
        }
    });
    impure
}

fn rewrite_binding_reads(
    text: &str,
    own_name: &str,
    deferred: &HashSet<String>,
) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let mut cursor = 0usize;
    for_each_ident_kind(text, |at, ident, kind| {
        if kind != IdentKind::Code || ident == own_name || !deferred.contains(ident) {
            return;
        }
        out.push_str(&text[cursor..at]);
        out.push_str(ident);
        out.push_str("()");
        cursor = at + ident.len();
    });
    out.push_str(&text[cursor..]);
    out
}

fn is_assignment_lhs(bytes: &[u8], pos: usize) -> bool {
    let mut i = pos;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    match bytes.get(i).copied() {
        Some(b'=') => bytes.get(i + 1) != Some(&b'='),
        Some(b'+' | b'-') => bytes.get(i + 1) == Some(&bytes[i]) || bytes.get(i + 1) == Some(&b'='),
        Some(b'*' | b'/' | b'%' | b'&' | b'|' | b'^') => bytes.get(i + 1) == Some(&b'='),
        _ => false,
    }
}
