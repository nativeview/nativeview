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

/// Minimum RHS compact length to defer a pure array/object literal constant/static.
const MIN_LITERAL_DEFER_BYTES: usize = 256;
/// Maximum reference sites before inline call `()` overhead outweighs deferring a literal table.
const MAX_LITERAL_DEFER_REFS: usize = 32;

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
    rhs.starts_with('[')
        || rhs.starts_with('{')
        || rhs.starts_with("Array(")
        || rhs.starts_with("new Uint8Array(")
        || rhs.starts_with("__rt.utf8(")
        || rhs.starts_with("__rt.b64a(")
        || rhs.starts_with("__rt.b64(")
        || rhs.starts_with("__rt.slice(")
        || rhs.starts_with("__rt.lin_static(")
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
    let is_large_literal =
        (rhs.starts_with('[') || rhs.starts_with('{'))
            && rhs.len() >= MIN_LITERAL_DEFER_BYTES
            && uses <= MAX_LITERAL_DEFER_REFS;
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
            _ => i += 1,
        }
    }

    let mut impure = false;
    for_each_ident_kind(rhs, |at, ident, kind| {
        if impure || kind != IdentKind::Code {
            return;
        }
        let next = next_non_ws(bytes, at + ident.len());
        if next == Some(b'(') && !matches!(ident, "Array" | "Uint8Array" | "BigInt") {
            impure = true;
            return;
        }
        if ident == "__rt" && bytes.get(at + 4) == Some(&b'.') {
            let prop_start = at + 5;
            let mut prop_end = prop_start;
            while prop_end < bytes.len()
                && (bytes[prop_end].is_ascii_alphanumeric()
                    || bytes[prop_end] == b'_'
                    || bytes[prop_end] == b'$')
            {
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

use super::inline::next_non_ws;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{ItemMap, Linkage};

    fn make_item(name: &str, kind: ItemKind, js: &str, refs: &[&str], linkage: Linkage) -> LinkItem {
        LinkItem {
            name: JsName::new(name.to_owned()),
            kind,
            js: js.to_owned(),
            refs: refs.iter().map(|r| JsName::new((*r).to_owned())).collect(),
            zombies: Vec::new(),
            seeds: Vec::new(),
            ir: None,
            linkage,
            debug_path: name.to_owned(),
            map: ItemMap::default(),
            dts: None,
        }
    }

    #[test]
    fn defers_heavy_decode_and_large_table_while_keeping_small_and_eager_deps() {
        let big_arr = format!("[{}]", (0..120).map(|i| i.to_string()).collect::<Vec<_>>().join(","));
        let mut table = BTreeMap::new();
        for item in [
            make_item(
                "HELP$h0",
                ItemKind::Static,
                "let HELP$h0=[{buf:__rt.utf8(\"hello\"),off:0,len:5}];\n",
                &["__rt"],
                Linkage::internal(),
            ),
            make_item(
                "PAD$h1",
                ItemKind::Static,
                "let PAD$h1=Array(4096).fill(255);\n",
                &[],
                Linkage::internal(),
            ),
            make_item(
                "BIG$h2",
                ItemKind::Const,
                &format!("const BIG$h2={big_arr};\n"),
                &[],
                Linkage::internal(),
            ),
            make_item(
                "SMALL$h3",
                ItemKind::Static,
                "let SMALL$h3=[0];\n",
                &[],
                Linkage::internal(),
            ),
            make_item(
                "EAGER_DEP$h4",
                ItemKind::Const,
                "const EAGER_DEP$h4=__rt.b64a(\"AAAA\");\n",
                &["__rt"],
                Linkage::internal(),
            ),
            make_item(
                "EAGER_HOLDER$h5",
                ItemKind::Static,
                "let EAGER_HOLDER$h5=[EAGER_DEP$h4];\n",
                &["EAGER_DEP$h4"],
                Linkage::internal(),
            ),
            make_item(
                "entry",
                ItemKind::Fn,
                "function entry(){return HELP$h0[0].len+PAD$h1[0]+BIG$h2[1]+SMALL$h3[0]+EAGER_HOLDER$h5[0][0]}\n",
                &["HELP$h0", "PAD$h1", "BIG$h2", "SMALL$h3", "EAGER_HOLDER$h5"],
                Linkage::exported("entry".into()),
            ),
        ] {
            table.insert(item.name.clone(), item);
        }

        let reachable: Vec<JsName> = table.keys().cloned().collect();
        let deferred = defer_heavy_bindings(&mut table, &reachable);
        // `EAGER_HOLDER$h5` is itself a pure internal wrapper around `EAGER_DEP$h4`, so both
        // are transitively promoted to lazy getters instead of eagerly decoding `EAGER_DEP$h4`.
        assert_eq!(deferred, 5);
        assert_eq!(table[&JsName::new("HELP$h0".into())].kind, ItemKind::Fn);
        assert!(table[&JsName::new("HELP$h0".into())].js.starts_with("function HELP$h0(){return HELP$h0._??="));
        assert!(table[&JsName::new("PAD$h1".into())].js.starts_with("function PAD$h1(){return PAD$h1._??="));
        assert!(table[&JsName::new("BIG$h2".into())].js.starts_with("function BIG$h2(){return BIG$h2._??="));
        assert_eq!(table[&JsName::new("SMALL$h3".into())].kind, ItemKind::Static);
        assert_eq!(table[&JsName::new("EAGER_DEP$h4".into())].kind, ItemKind::Fn);
        assert_eq!(table[&JsName::new("EAGER_HOLDER$h5".into())].kind, ItemKind::Fn);
        assert_eq!(
            table[&JsName::new("entry".into())].js,
            "function entry(){return HELP$h0()[0].len+PAD$h1()[0]+BIG$h2()[1]+SMALL$h3[0]+EAGER_HOLDER$h5()[0][0]}\n"
        );
    }

    #[test]
    fn keeps_heavy_binding_eager_when_referenced_by_exported_static_or_vtable() {
        let mut table = BTreeMap::new();
        for item in [
            make_item(
                "BUF$h0",
                ItemKind::Const,
                "const BUF$h0=new Uint8Array(4096);\n",
                &[],
                Linkage::internal(),
            ),
            make_item(
                "PUB_WRAP",
                ItemKind::Static,
                "let PUB_WRAP=[BUF$h0];\n",
                &["BUF$h0"],
                Linkage::exported("PUB_WRAP".into()),
            ),
            make_item(
                "LAZY_U8$h1",
                ItemKind::Static,
                "let LAZY_U8$h1=new Uint8Array(65536);\n",
                &[],
                Linkage::internal(),
            ),
            make_item(
                "entry",
                ItemKind::Fn,
                "function entry(){return PUB_WRAP[0][0]+LAZY_U8$h1[0]}\n",
                &["PUB_WRAP", "LAZY_U8$h1"],
                Linkage::exported("entry".into()),
            ),
        ] {
            table.insert(item.name.clone(), item);
        }
        let reachable: Vec<JsName> = table.keys().cloned().collect();
        assert_eq!(defer_heavy_bindings(&mut table, &reachable), 1);
        assert_eq!(table[&JsName::new("BUF$h0".into())].kind, ItemKind::Const);
        assert_eq!(table[&JsName::new("LAZY_U8$h1".into())].kind, ItemKind::Fn);
    }

    #[test]
    fn skips_exported_or_directly_assigned_statics() {
        let mut table = BTreeMap::new();
        for item in [
            make_item(
                "PUB_BUF",
                ItemKind::Static,
                "let PUB_BUF=Array(1024).fill(0);\n",
                &[],
                Linkage::exported("PUB_BUF".into()),
            ),
            make_item(
                "REASSIGNED$h0",
                ItemKind::Static,
                "let REASSIGNED$h0=Array(1024).fill(0);\n",
                &[],
                Linkage::internal(),
            ),
            make_item(
                "entry",
                ItemKind::Fn,
                "function entry(){REASSIGNED$h0=PUB_BUF;return REASSIGNED$h0[0]}\n",
                &["PUB_BUF", "REASSIGNED$h0"],
                Linkage::exported("entry".into()),
            ),
        ] {
            table.insert(item.name.clone(), item);
        }
        let reachable: Vec<JsName> = table.keys().cloned().collect();
        assert_eq!(defer_heavy_bindings(&mut table, &reachable), 0);
    }

    #[test]
    fn skips_single_quoted_or_template_literal_initializers() {
        let mut table = BTreeMap::new();
        for item in [
            make_item(
                "SINGLE$h0",
                ItemKind::Const,
                "const SINGLE$h0=__rt.utf8('a=1');\n",
                &["__rt"],
                Linkage::internal(),
            ),
            make_item(
                "TEMPLATE$h1",
                ItemKind::Const,
                "const TEMPLATE$h1=__rt.utf8(`${side()}`);\n",
                &["__rt"],
                Linkage::internal(),
            ),
            make_item(
                "entry",
                ItemKind::Fn,
                "function entry(){return SINGLE$h0.len+TEMPLATE$h1.len}\n",
                &["SINGLE$h0", "TEMPLATE$h1"],
                Linkage::exported("entry".into()),
            ),
        ] {
            table.insert(item.name.clone(), item);
        }
        let reachable: Vec<JsName> = table.keys().cloned().collect();
        assert_eq!(defer_heavy_bindings(&mut table, &reachable), 0);
    }

    #[test]
    fn skips_mutually_cyclic_heavy_bindings() {
        let mut table = BTreeMap::new();
        for item in [
            make_item(
                "CYC_A$h0",
                ItemKind::Static,
                "let CYC_A$h0=[CYC_B$h1,new Uint8Array(512)];\n",
                &["CYC_B$h1"],
                Linkage::internal(),
            ),
            make_item(
                "CYC_B$h1",
                ItemKind::Static,
                "let CYC_B$h1=[CYC_A$h0];\n",
                &["CYC_A$h0"],
                Linkage::internal(),
            ),
            make_item(
                "entry",
                ItemKind::Fn,
                "function entry(){return CYC_A$h0[1][0]+CYC_B$h1[0][1][0]}\n",
                &["CYC_A$h0", "CYC_B$h1"],
                Linkage::exported("entry".into()),
            ),
        ] {
            table.insert(item.name.clone(), item);
        }
        let reachable: Vec<JsName> = table.keys().cloned().collect();
        assert_eq!(defer_heavy_bindings(&mut table, &reachable), 0);
        assert_eq!(table[&JsName::new("CYC_A$h0".into())].kind, ItemKind::Static);
        assert_eq!(table[&JsName::new("CYC_B$h1".into())].kind, ItemKind::Static);
    }
}
