//! Link-time Identical Code Folding (ICF): deduplicates structurally identical JS function bodies
//! across monomorphized Rust items, rewriting call-site references directly to the canonical
//! representative.
//!
//! Runs multi-round until fixpoint so bottom-up call trees of identical monomorphizations collapse
//! transitively. Never removes items with fixed linkage (`#[no_mangle]`, `#[export_name]`, roots,
//! exports, or `wasm-bindgen` symbols) or items whose name collides with a property identifier.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use nativeview_hash::Xxh64Hasher;

use crate::item::{ItemKind, JsName, LinkItem};
use crate::minify::{IdentKind, apply_renames, for_each_ident_kind};

const MAX_ROUNDS: usize = 8;

/// Folds identical reachable `ItemKind::Fn` definitions in `table` and `reachable`, returning the
/// number of folded duplicate functions.
pub(super) fn fold_identical_functions(
    table: &mut BTreeMap<JsName, LinkItem>,
    reachable: &mut Vec<JsName>,
) -> usize {
    let mut properties: HashSet<String> = HashSet::new();
    for name in reachable.iter() {
        // Skip dynamic split roots so Primary helpers are never folded into a lazy chunk entry.
        if let Some(prefix) = crate::opts::get().split_prefix.as_deref()
            && let Some(item) = table.get(name)
        {
            let raw = item.linkage.fixed_name.as_deref().unwrap_or(item.name.as_str());
            if raw.starts_with(prefix) {
                continue;
            }
        }
        let Some(item) = table.get(name) else { continue };
        for_each_ident_kind(&item.js, |_, ident, kind| {
            if kind == IdentKind::Property {
                properties.insert(ident.to_owned());
            }
        });
    }

    // Collect every reachable function whose printed form is `function <name>(...)...`.
    let mut active_fns: Vec<JsName> = reachable
        .iter()
        .filter(|name| table.get(*name).is_some_and(|item| fn_body_suffix(item).is_some()))
        .cloned()
        .collect();
    active_fns.sort();
    active_fns.dedup();
    if active_fns.len() < 2 {
        return 0;
    }

    let mut redirects: HashMap<String, String> = HashMap::new();

    for _ in 0..MAX_ROUNDS {
        let mut buckets: HashMap<(u64, usize), Vec<JsName>> = HashMap::with_capacity(active_fns.len());
        for name in &active_fns {
            if redirects.contains_key(name.as_str()) {
                continue;
            }
            // Skip dynamic split roots so Primary helpers are never folded into a lazy chunk entry.
        if let Some(prefix) = crate::opts::get().split_prefix.as_deref()
            && let Some(item) = table.get(name)
        {
            let raw = item.linkage.fixed_name.as_deref().unwrap_or(item.name.as_str());
            if raw.starts_with(prefix) {
                continue;
            }
        }
        let Some(item) = table.get(name) else { continue };
            let Some(suffix) = fn_body_suffix(item) else { continue };
            let sig = hash_normalized(suffix, name.as_str(), &redirects);
            buckets.entry(sig).or_default().push(name.clone());
        }

        let mut new_folds = 0usize;
        for group in buckets.into_values() {
            if group.len() < 2 {
                continue;
            }
            let mut exact: BTreeMap<String, Vec<JsName>> = BTreeMap::new();
            for name in group {
                let Some(item) = table.get(&name) else { continue };
                let Some(suffix) = fn_body_suffix(item) else { continue };
                let key = materialize_normalized(suffix, name.as_str(), &redirects);
                exact.entry(key).or_default().push(name);
            }
            for mut members in exact.into_values() {
                if members.len() < 2 {
                    continue;
                }
                members.sort();
                let canon_idx = members
                    .iter()
                    .position(|n| !is_foldable(table, n, &properties))
                    .unwrap_or(0);
                let canon = members[canon_idx].as_str().to_owned();
                for (i, member) in members.iter().enumerate() {
                    if i == canon_idx || !is_foldable(table, member, &properties) {
                        continue;
                    }
                    redirects.insert(member.as_str().to_owned(), canon.clone());
                    new_folds += 1;
                }
            }
        }

        if new_folds == 0 {
            break;
        }
        flatten_redirects(&mut redirects);
    }

    if redirects.is_empty() {
        return 0;
    }

    let folded_count = redirects.len();
    let renames: BTreeMap<String, String> =
        redirects.iter().map(|(k, v)| (k.clone(), v.clone())).collect();

    reachable.retain(|name| !redirects.contains_key(name.as_str()));
    for dup in redirects.keys() {
        table.remove(&JsName::new(dup.clone()));
    }

    // Rewrite references in surviving reachable items (skip items whose `refs` mention no folded fn).
    for name in reachable.iter() {
        let Some(item) = table.get_mut(name) else { continue };
        let touches_folded = item.refs.iter().any(|r| redirects.contains_key(r.as_str()));
        if !touches_folded {
            continue;
        }
        item.js = apply_renames(&item.js, &renames);
        let mut updated_refs = BTreeSet::new();
        for r in std::mem::take(&mut item.refs) {
            if let Some(canon) = redirects.get(r.as_str()) {
                if canon != item.name.as_str() {
                    updated_refs.insert(JsName::new(canon.clone()));
                }
            } else {
                updated_refs.insert(r);
            }
        }
        item.refs = updated_refs;
    }

    folded_count
}

fn is_foldable(
    table: &BTreeMap<JsName, LinkItem>,
    name: &JsName,
    properties: &HashSet<String>,
) -> bool {
    let Some(item) = table.get(name) else { return false };
    (item.kind == ItemKind::Fn
        || (item.kind == ItemKind::Const && item.name.as_str().starts_with("leaves$")))
        && item.linkage.fixed_name.is_none()
        && !item.linkage.root
        && !item.linkage.exported
        && !properties.contains(name.as_str())
}

fn fn_body_suffix(item: &LinkItem) -> Option<&str> {
    if item.kind == ItemKind::Fn {
        let code = item.code();
        let after_fn = code.strip_prefix("function ")?;
        let after_name = after_fn.strip_prefix(item.name.as_str())?;
        return after_name.starts_with('(').then_some(after_name);
    }
    if item.kind == ItemKind::Const && item.name.as_str().starts_with("leaves$") {
        let code = item.code();
        let after_const = code.strip_prefix("const ")?;
        let after_name = after_const.strip_prefix(item.name.as_str())?;
        return (after_name.starts_with(" = ") || after_name.starts_with('='))
            .then_some(after_name);
    }
    None
}

fn hash_normalized(
    suffix: &str,
    own_name: &str,
    redirects: &HashMap<String, String>,
) -> (u64, usize) {
    let mut hasher = Xxh64Hasher::new(0);
    let mut len = 0usize;
    let mut cursor = 0usize;
    for_each_ident_kind(suffix, |at, ident, kind| {
        if kind != IdentKind::Code {
            return;
        }
        let replacement: Option<&[u8]> = if ident == own_name {
            Some(b"\0SELF")
        } else {
            redirects.get(ident).map(String::as_bytes)
        };
        if let Some(rep) = replacement {
            let chunk = &suffix.as_bytes()[cursor..at];
            hasher.update(chunk);
            hasher.update(rep);
            len += chunk.len() + rep.len();
            cursor = at + ident.len();
        }
    });
    let tail = &suffix.as_bytes()[cursor..];
    hasher.update(tail);
    len += tail.len();
    (hasher.digest(), len)
}

fn materialize_normalized(
    suffix: &str,
    own_name: &str,
    redirects: &HashMap<String, String>,
) -> String {
    let mut out = String::with_capacity(suffix.len());
    let mut cursor = 0usize;
    for_each_ident_kind(suffix, |at, ident, kind| {
        if kind != IdentKind::Code {
            return;
        }
        let replacement: Option<&str> = if ident == own_name {
            Some("\0SELF")
        } else {
            redirects.get(ident).map(String::as_str)
        };
        if let Some(rep) = replacement {
            out.push_str(&suffix[cursor..at]);
            out.push_str(rep);
            cursor = at + ident.len();
        }
    });
    out.push_str(&suffix[cursor..]);
    out
}

fn flatten_redirects(redirects: &mut HashMap<String, String>) {
    let keys: Vec<String> = redirects.keys().cloned().collect();
    for k in keys {
        let mut cur = redirects[&k].clone();
        let mut steps = 0;
        while let Some(next) = redirects.get(&cur) {
            if next == &cur || steps >= 16 {
                break;
            }
            cur = next.clone();
            steps += 1;
        }
        redirects.insert(k, cur);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Linkage;

    fn make_fn(name: &str, body: &str, refs: &[&str], linkage: Linkage) -> LinkItem {
        LinkItem::for_test(name, ItemKind::Fn, &format!("function {name}{body}\n"), refs, linkage)
    }

    #[test]
    fn folds_identical_self_recursive_and_transitive_callers() {
        let mut table = BTreeMap::new();
        for item in [
            make_fn("leaf_a$h0", "(a){return a?leaf_a$h0(a-1):0}", &[], Linkage::internal()),
            make_fn("leaf_b$h1", "(a){return a?leaf_b$h1(a-1):0}", &[], Linkage::internal()),
            make_fn("wrap_a$h2", "(a){return leaf_a$h0(a)+1}", &["leaf_a$h0"], Linkage::internal()),
            make_fn("wrap_b$h3", "(a){return leaf_b$h1(a)+1}", &["leaf_b$h1"], Linkage::internal()),
            make_fn(
                "entry",
                "(){return wrap_a$h2(3)+wrap_b$h3(4)}",
                &["wrap_a$h2", "wrap_b$h3"],
                Linkage::exported("entry".into()),
            ),
        ] {
            table.insert(item.name.clone(), item);
        }
        let mut reachable: Vec<JsName> = table.keys().cloned().collect();
        let folded = fold_identical_functions(&mut table, &mut reachable);
        assert_eq!(folded, 2);
        assert!(table.contains_key(&JsName::new("leaf_a$h0".into())));
        assert!(!table.contains_key(&JsName::new("leaf_b$h1".into())));
        assert!(table.contains_key(&JsName::new("wrap_a$h2".into())));
        assert!(!table.contains_key(&JsName::new("wrap_b$h3".into())));
        let entry_js = &table[&JsName::new("entry".into())].js;
        assert_eq!(entry_js, "function entry(){return wrap_a$h2(3)+wrap_a$h2(4)}\n");
    }

    #[test]
    fn preserves_fixed_name_exports_and_folds_internals_into_them() {
        let mut table = BTreeMap::new();
        for item in [
            make_fn("export_a", "(a){return a+1}", &[], Linkage::exported("export_a".into())),
            make_fn("export_b", "(a){return a+1}", &[], Linkage::exported("export_b".into())),
            make_fn("internal$h0", "(a){return a+1}", &[], Linkage::internal()),
            make_fn("caller", "(){return internal$h0(1)}", &["internal$h0"], Linkage::exported("caller".into())),
        ] {
            table.insert(item.name.clone(), item);
        }
        let mut reachable: Vec<JsName> = table.keys().cloned().collect();
        let folded = fold_identical_functions(&mut table, &mut reachable);
        assert_eq!(folded, 1);
        assert!(table.contains_key(&JsName::new("export_a".into())));
        assert!(table.contains_key(&JsName::new("export_b".into())));
        assert!(!table.contains_key(&JsName::new("internal$h0".into())));
        assert_eq!(
            table[&JsName::new("caller".into())].js,
            "function caller(){return export_a(1)}\n"
        );
    }

    #[test]
    fn preserves_distinct_type_vtables() {
        let mut table = BTreeMap::new();
        for (name, js) in [
            ("vtable$a$h0", "const vtable$a$h0=[null,0,1,fn$h1];\n"),
            ("vtable$b$h2", "const vtable$b$h2=[null,0,1,fn$h1];\n"),
        ] {
            table.insert(
                JsName::new(name.into()),
                LinkItem::for_test(
                    name,
                    ItemKind::Vtable,
                    js,
                    &["fn$h1"],
                    Linkage::internal(),
                ),
            );
        }
        let caller = make_fn(
            "entry",
            "(){return vtable$a$h0!==vtable$b$h2}",
            &["vtable$a$h0", "vtable$b$h2"],
            Linkage::exported("entry".into()),
        );
        table.insert(caller.name.clone(), caller);
        let mut reachable: Vec<JsName> = table.keys().cloned().collect();
        let folded = fold_identical_functions(&mut table, &mut reachable);
        assert_eq!(folded, 0);
        assert!(table.contains_key(&JsName::new("vtable$a$h0".into())));
        assert!(table.contains_key(&JsName::new("vtable$b$h2".into())));
        assert_eq!(
            table[&JsName::new("entry".into())].js,
            "function entry(){return vtable$a$h0!==vtable$b$h2}\n"
        );
    }

    #[test]
    fn folds_identical_leaves_constants() {
        let mut table = BTreeMap::new();
        for (name, js) in [
            ("leaves$1", "const leaves$1 = [[0, [\"x\"], \"u32\"]];\n"),
            ("leaves$hdeadbeef", "const leaves$hdeadbeef = [[0, [\"x\"], \"u32\"]];\n"),
        ] {
            table.insert(
                JsName::new(name.into()),
                LinkItem::for_test(name, ItemKind::Const, js, &[], Linkage::internal()),
            );
        }
        let caller = make_fn(
            "entry",
            "(){return [leaves$1,leaves$hdeadbeef]}",
            &["leaves$1", "leaves$hdeadbeef"],
            Linkage::exported("entry".into()),
        );
        table.insert(caller.name.clone(), caller);
        let mut reachable: Vec<JsName> = table.keys().cloned().collect();
        let folded = fold_identical_functions(&mut table, &mut reachable);
        assert_eq!(folded, 1);
        assert!(table.contains_key(&JsName::new("leaves$1".into())));
        assert!(!table.contains_key(&JsName::new("leaves$hdeadbeef".into())));
        assert_eq!(
            table[&JsName::new("entry".into())].js,
            "function entry(){return [leaves$1,leaves$1]}\n"
        );
    }
}
