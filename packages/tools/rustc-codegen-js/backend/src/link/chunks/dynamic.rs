//! Dynamic lazy-chunk splitting (`-Cllvm-args=js-split-prefix=<prefix>`).
//!
//! Partitions a linked ES module program into:
//! - Primary (`<stem>.js` / `path`): everything reachable from non-split roots, with each
//!   `<prefix><id>` function replaced by a thin forwarding stub into `__rt.__nv_split_table`.
//! - Optional `shared.js`: items reachable by `>= 2` lazy chunks and not by Primary.
//! - One `chunk_<id>.js` per discovered `<prefix><id>` split root: imports needed bindings from
//!   `./shim.js`, `./<stem>.js`, and optional `./shared.js`, calls `__rt.bindWbgChunk(...)` for its
//!   chunk-exclusive `wasm-bindgen` descriptors, and registers its implementation on
//!   `__rt.__nv_split_table`.
//! - `<stem>.split-manifest.json` beside `path` listing `primary`, `shim`, optional `shared`, and
//!   `chunks: { id -> filename }`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use rustc_session::Session;

use super::super::*;
use super::cross_chunk_import_spec;
use crate::wbg::{WbgChunkSnippet, WbgEmitState, emit_wbg_chunk, emit_wbg_primary};

/// Attempts dynamic lazy-chunk splitting when `-Cllvm-args=js-split-prefix=<prefix>` is active and
/// at least one reachable split root exists.
///
/// Returns `Some(primary_js)` when splitting ran (having already written `shared.js`,
/// `chunk_<id>.js`, and `<stem>.split-manifest.json` beside `path`), or `None` when no split roots
/// were present and the caller should emit a single unsplit program.
#[allow(clippy::too_many_arguments)]
pub(in crate::link) fn write_dynamic_splits(
    sess: &Session,
    table: &BTreeMap<JsName, LinkItem>,
    reachable: &[JsName],
    wbg_sections: &[Vec<u8>],
    table_keys: &HashSet<String>,
    label: &str,
    path: Option<&Path>,
) -> Option<String> {
    let opts = crate::opts::get();
    let prefix = opts.split_prefix.as_deref()?;

    let chunk_roots = discover_split_chunks(table, reachable, prefix);
    if chunk_roots.is_empty() {
        return None;
    }

    let Some(path) = path else {
        sess.dcx().err(
            "`-Cllvm-args=js-split-prefix` needs an output path to write lazy chunk files beside",
        );
        return None;
    };

    let chunk_ids: Vec<String> = chunk_roots.keys().cloned().collect();
    let k = chunk_ids.len();
    let shared_idx = k + 1;
    let num_units = k + 2;

    let mut all_split_roots: HashSet<JsName> = HashSet::new();
    let mut root_to_chunk: HashMap<JsName, (usize, String)> = HashMap::new();
    for (i, id) in chunk_ids.iter().enumerate() {
        for r in &chunk_roots[id] {
            all_split_roots.insert(r.clone());
            root_to_chunk.insert(r.clone(), (1 + i, id.clone()));
        }
    }

    // 1. Primary reachability stopping at every split root.
    let primary_entry_roots: Vec<JsName> = reach_roots(sess, table)
        .into_iter()
        .filter(|r| !all_split_roots.contains(r))
        .collect();
    let (mut primary_reach, mut primary_parents) =
        reach_from_stopping_at(table, &primary_entry_roots, &all_split_roots);
    let mut primary_wbg_shims: HashSet<String> = HashSet::new();
    if !wbg_sections.is_empty() {
        expand_wbg_stopping_at(
            table,
            table_keys,
            wbg_sections,
            &BTreeSet::new(),
            &all_split_roots,
            &mut primary_reach,
            &mut primary_parents,
            &mut primary_wbg_shims,
        );
    }

    // 2. Per-chunk reachability stopping at every *other* chunk's split roots.
    let mut chunk_reaches: Vec<Vec<JsName>> = Vec::with_capacity(k);
    let mut chunk_wbg_shims: Vec<HashSet<String>> = Vec::with_capacity(k);
    for id in &chunk_ids {
        let roots = &chunk_roots[id];
        let mut other_splits = all_split_roots.clone();
        for r in roots {
            other_splits.remove(r);
        }
        let (mut r, mut p) = reach_from_stopping_at(table, roots, &other_splits);
        let mut shims = HashSet::new();
        if !wbg_sections.is_empty() {
            expand_wbg_stopping_at(
                table,
                table_keys,
                wbg_sections,
                &BTreeSet::new(),
                &other_splits,
                &mut r,
                &mut p,
                &mut shims,
            );
        }
        chunk_reaches.push(r);
        chunk_wbg_shims.push(shims);
    }

    // 3. Partition ownership: Primary (0) > exclusive Chunk (1..=k) > Shared (k+1).
    let mut owner: BTreeMap<&JsName, usize> = BTreeMap::new();
    for name in &primary_reach {
        if all_split_roots.contains(name) {
            continue;
        }
        let Some((key, item)) = table.get_key_value(name) else { continue };
        if item.kind == ItemKind::Import {
            continue;
        }
        owner.insert(key, 0);
    }
    for (i, reach_list) in chunk_reaches.iter().enumerate() {
        let unit_idx = 1 + i;
        for name in reach_list {
            if all_split_roots.contains(name) {
                continue;
            }
            let Some((key, item)) = table.get_key_value(name) else { continue };
            if item.kind == ItemKind::Import {
                continue;
            }
            owner
                .entry(key)
                .and_modify(|at| {
                    if *at != 0 && *at != unit_idx {
                        *at = shared_idx;
                    }
                })
                .or_insert(unit_idx);
        }
    }
    for (root, (unit_idx, _)) in &root_to_chunk {
        if let Some((key, _)) = table.get_key_value(root) {
            owner.insert(key, *unit_idx);
        }
    }

    let mut owned_names: Vec<Vec<JsName>> = vec![Vec::new(); num_units];
    for (name, &at) in &owner {
        owned_names[at].push((*name).clone());
    }
    let has_shared = !owned_names[shared_idx].is_empty();

    // Synthesize Primary forwarding stubs for every split root (keeps exact name & linkage).
    let mut primary_stubs: Vec<LinkItem> = Vec::with_capacity(all_split_roots.len());
    let mut chunk_root_overrides: HashMap<JsName, LinkItem> = HashMap::new();
    for id in &chunk_ids {
        for root in &chunk_roots[id] {
            let Some(orig) = table.get(root) else { continue };
            primary_stubs.push(synthesize_split_stub(orig, id, opts.minify));
            if orig.linkage.fixed_name.is_none() {
                let mut fixed = orig.clone();
                fixed.linkage.fixed_name = Some(orig.name.as_str().to_owned());
                chunk_root_overrides.insert(root.clone(), fixed);
            }
        }
    }

    // 4. Emit per-unit `wbg` descriptors before cross-unit import analysis so any referenced
    //    `__wbindgen_describe_*` / `__wbg_rt` / `free` symbol owned by Primary or Shared is
    //    imported cleanly into the lazy chunk.
    let mut base_wbg_state = WbgEmitState::default();
    let mut wbg_snippets: Vec<WbgChunkSnippet> = Vec::with_capacity(num_units);
    for _ in 0..num_units {
        wbg_snippets.push(WbgChunkSnippet::default());
    }
    if !wbg_sections.is_empty() {
        let primary_set: HashSet<String> =
            primary_reach.iter().map(|n| n.as_str().to_owned()).collect();
        wbg_snippets[0] =
            emit_wbg_primary(wbg_sections, &primary_set, &primary_wbg_shims, &mut base_wbg_state);

        if has_shared {
            let mut shared_shims: HashSet<String> = HashSet::new();
            for name in &owned_names[shared_idx] {
                if let Some(item) = table.get(name) {
                    collect_wbg_rt_calls(&item.js, &mut shared_shims);
                }
            }
            let shared_set: HashSet<String> = owned_names[shared_idx]
                .iter()
                .chain(owned_names[0].iter())
                .map(|n| n.as_str().to_owned())
                .collect();
            wbg_snippets[shared_idx] =
                emit_wbg_chunk(wbg_sections, &shared_set, &shared_shims, &mut base_wbg_state);
        }

        for i in 0..k {
            let mut chunk_state = base_wbg_state.clone();
            let chunk_set: HashSet<String> =
                chunk_reaches[i].iter().map(|n| n.as_str().to_owned()).collect();
            wbg_snippets[1 + i] =
                emit_wbg_chunk(wbg_sections, &chunk_set, &chunk_wbg_shims[i], &mut chunk_state);
        }
    }

    // 5. Cross-unit imports and exports (strict DAG: Chunk -> Primary, Shared?; Shared -> Primary).
    let mut imported: Vec<BTreeMap<usize, BTreeSet<String>>> = vec![BTreeMap::new(); num_units];
    let mut exported: Vec<BTreeSet<String>> = vec![BTreeSet::new(); num_units];
    for at in 0..num_units {
        if at == shared_idx && !has_shared {
            continue;
        }
        let mut refs_to_check: Vec<JsName> = Vec::new();
        for name in &owned_names[at] {
            if let Some(item) = table.get(name) {
                refs_to_check.extend(item.refs.iter().cloned());
            }
        }
        for wbg_sym in &wbg_snippets[at].referenced_items {
            refs_to_check.push(JsName::new(wbg_sym.clone()));
        }
        for referenced in &refs_to_check {
            let from = if let Some((root_unit, _)) = root_to_chunk.get(referenced) {
                if *root_unit == at {
                    continue;
                }
                // Cross-unit calls to another chunk's split root route through Primary's stub.
                0
            } else {
                let Some(&from) = owner.get(referenced) else { continue };
                from
            };
            if from == at {
                continue;
            }
            let sym = referenced.as_str().to_owned();
            imported[at].entry(from).or_default().insert(sym.clone());
            exported[from].insert(sym);
        }
    }

    // Replicate `ItemKind::Import` items into every unit that needs them.
    let rt_name = JsName::new(SHIM_NAMESPACE.to_owned());
    for at in 0..num_units {
        if at == shared_idx && !has_shared {
            continue;
        }
        let mut wanted: BTreeSet<JsName> = replicated_imports(table, &owner, at);
        if (at == 0 || (1..=k).contains(&at) || !wbg_snippets[at].js.is_empty())
            && table.contains_key(&rt_name)
        {
            wanted.insert(rt_name.clone());
        }
        owned_names[at].extend(wanted);
    }

    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("app");
    let primary_file = format!("{stem}.js");
    let shared_file = format!("{}.js", opts.shared_chunk);

    let unit_spec = |at: usize| -> String {
        if at == 0 {
            format!("./{primary_file}")
        } else if at == shared_idx {
            format!("./{shared_file}")
        } else {
            format!("./chunk_{}.js", chunk_ids[at - 1])
        }
    };

    let crossings: Vec<Vec<LinkItem>> = imported
        .iter()
        .map(|from_map| {
            from_map
                .iter()
                .map(|(&from_at, names)| {
                    let borrowed: BTreeSet<&str> = names.iter().map(String::as_str).collect();
                    cross_chunk_import_spec(&unit_spec(from_at), &borrowed)
                })
                .collect()
        })
        .collect();

    // Build print order: [Primary, Shared?, Chunk_0..Chunk_{k-1}].
    let mut unit_indices: Vec<usize> = Vec::with_capacity(num_units);
    unit_indices.push(0);
    if has_shared {
        unit_indices.push(shared_idx);
    }
    for i in 0..k {
        unit_indices.push(1 + i);
    }

    let mut units: Vec<Unit<'_>> = Vec::with_capacity(unit_indices.len());
    for &at in &unit_indices {
        let mut items = order(table, &owned_names[at]);
        if at == 0 {
            items.extend(primary_stubs.iter());
        } else if (1..=k).contains(&at) {
            for slot in &mut items {
                if let Some(fixed) = chunk_root_overrides.get(&slot.name) {
                    *slot = fixed;
                }
            }
        }
        items.splice(0..0, crossings[at].iter());
        let unit_label = if at == 0 {
            label.to_owned()
        } else if at == shared_idx {
            opts.shared_chunk.clone()
        } else {
            format!("chunk_{}", chunk_ids[at - 1])
        };
        let unit_path = if at == 0 {
            Some(path.to_path_buf())
        } else if at == shared_idx {
            Some(path.with_file_name(&shared_file))
        } else {
            Some(path.with_file_name(format!("chunk_{}.js", chunk_ids[at - 1])))
        };
        let unit_exports: BTreeSet<&str> = exported[at].iter().map(String::as_str).collect();
        units.push(Unit { label: unit_label, path: unit_path, items, exports: unit_exports });
    }

    // 6. Print all units in ONE call so item renames, `$f$` property mangling, and `$`-prefixed
    //    runtime aliases stay 100% synchronized across Primary, Shared, and every lazy chunk.
    let printed = print_units(sess, &units);

    let mut primary_out = String::new();
    let mut manifest_chunks: BTreeMap<String, String> = BTreeMap::new();

    for ((&at, unit), mut text) in unit_indices.iter().zip(&units).zip(printed) {
        if !wbg_snippets[at].js.is_empty() {
            text.push_str(&wbg_snippets[at].js);
        }
        if (1..=k).contains(&at) {
            let id = &chunk_ids[at - 1];
            let access = split_table_access(id);
            for root in &chunk_roots[id] {
                if opts.minify {
                    text.push_str(&format!("__rt.__nv_split_table{access}={};\n", root.as_str()));
                } else {
                    text.push_str(&format!(
                        "__rt.__nv_split_table{access} = {};\n",
                        root.as_str()
                    ));
                }
            }
            manifest_chunks.insert(id.clone(), format!("chunk_{id}.js"));
        }

        if at == 0 {
            primary_out = text;
        } else if let Some(out_path) = &unit.path
            && let Err(err) = fs::write(out_path, text.as_bytes())
        {
            sess.dcx().err(format!("error writing `{}`: {err}", out_path.display()));
        }
    }

    let json = format_split_manifest_json(
        &primary_file,
        &opts.shim_module,
        has_shared.then_some(shared_file.as_str()),
        &manifest_chunks,
    );
    let manifest_path = path.with_file_name(format!("{stem}.split-manifest.json"));
    if let Err(err) = fs::write(&manifest_path, json.as_bytes()) {
        sess.dcx().err(format!("error writing `{}`: {err}", manifest_path.display()));
    }

    Some(primary_out)
}

fn format_split_manifest_json(
    primary: &str,
    shim: &str,
    shared: Option<&str>,
    chunks: &BTreeMap<String, String>,
) -> String {
    use crate::sourcemap::write_json_string;
    let mut out = String::from("{\n  \"primary\": ");
    write_json_string(&mut out, primary);
    out.push_str(",\n  \"shim\": ");
    write_json_string(&mut out, shim);
    out.push_str(",\n");
    if let Some(sh) = shared {
        out.push_str("  \"shared\": ");
        write_json_string(&mut out, sh);
        out.push_str(",\n");
    }
    out.push_str("  \"chunks\": {");
    if !chunks.is_empty() {
        out.push('\n');
        for (idx, (id, file)) in chunks.iter().enumerate() {
            out.push_str("    ");
            write_json_string(&mut out, id);
            out.push_str(": ");
            write_json_string(&mut out, file);
            if idx + 1 < chunks.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("  ");
    }
    out.push_str("}\n}\n");
    out
}

fn discover_split_chunks(
    table: &BTreeMap<JsName, LinkItem>,
    reachable: &[JsName],
    prefix: &str,
) -> BTreeMap<String, Vec<JsName>> {
    let mut chunks: BTreeMap<String, Vec<JsName>> = BTreeMap::new();
    let mut sorted: Vec<&JsName> = reachable.iter().collect();
    sorted.sort();
    for name in sorted {
        let Some(item) = table.get(name) else { continue };
        if item.kind != ItemKind::Fn {
            continue;
        }
        if let Some(id) = split_chunk_id(item, prefix) {
            chunks.entry(id.to_owned()).or_default().push(name.clone());
        }
    }
    chunks
}

fn split_chunk_id<'a>(item: &'a LinkItem, prefix: &str) -> Option<&'a str> {
    let raw = item.linkage.fixed_name.as_deref().unwrap_or(item.name.as_str());
    let rest = raw.strip_prefix(prefix)?;
    let id = rest.split('$').next().unwrap_or(rest);
    (!id.is_empty() && is_valid_split_chunk_id(id)).then_some(id)
}

fn is_valid_split_chunk_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn split_table_access(chunk_id: &str) -> String {
    let mut chars = chunk_id.chars();
    let is_ident = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '$'))
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'));
    if is_ident {
        format!(".{chunk_id}")
    } else {
        let escaped = chunk_id.replace('\\', "\\\\").replace('"', "\\\"");
        format!("[\"{escaped}\"]")
    }
}

fn synthesize_split_stub(orig: &LinkItem, chunk_id: &str, minify: bool) -> LinkItem {
    let name = orig.name.as_str();
    let access = split_table_access(chunk_id);
    let js = if minify {
        format!("function {name}(...a){{return __rt.__nv_split_table{access}(...a)}}\n")
    } else {
        format!("\nfunction {name}(...args) {{\n  return __rt.__nv_split_table{access}(...args);\n}}\n")
    };
    let mut refs = BTreeSet::new();
    refs.insert(JsName::new(SHIM_NAMESPACE.to_owned()));
    LinkItem {
        name: orig.name.clone(),
        kind: ItemKind::Fn,
        js,
        refs,
        zombies: Vec::new(),
        seeds: Vec::new(),
        ir: None,
        linkage: Linkage {
            fixed_name: Some(
                orig.linkage.fixed_name.clone().unwrap_or_else(|| name.to_owned()),
            ),
            root: orig.linkage.root,
            exported: orig.linkage.exported,
        },
        debug_path: format!("dynamic split stub for `{}`", orig.debug_path),
        map: ItemMap::default(),
        dts: orig.dts.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_table_access_handles_plain_and_hyphenated_chunk_ids() {
        assert_eq!(split_table_access("lazy"), ".lazy");
        assert_eq!(split_table_access("playground_2"), ".playground_2");
        assert_eq!(split_table_access("my-chunk"), "[\"my-chunk\"]");
        assert_eq!(split_table_access("123_num"), "[\"123_num\"]");
    }

    #[test]
    fn split_manifest_json_formats_optional_shared_and_chunks() {
        let mut chunks = BTreeMap::new();
        chunks.insert("alpha".to_owned(), "chunk_alpha.js".to_owned());
        chunks.insert("beta".to_owned(), "chunk_beta.js".to_owned());
        let with_shared = format_split_manifest_json("app.js", "./shim.js", Some("shared.js"), &chunks);
        assert!(with_shared.contains("\"primary\": \"app.js\""));
        assert!(with_shared.contains("\"shared\": \"shared.js\""));
        assert!(with_shared.contains("\"alpha\": \"chunk_alpha.js\","));
        assert!(with_shared.contains("\"beta\": \"chunk_beta.js\"\n"));

        let no_shared = format_split_manifest_json("app.js", "./shim.js", None, &chunks);
        assert!(!no_shared.contains("\"shared\""));

        // Escapes quotes, backslashes, whitespace escapes, and control characters per JSON RFC 8259.
        let mut special = BTreeMap::new();
        special.insert("k\"\\".to_owned(), "a\nb\rc\td\u{08}e\u{0c}f\u{01}.js".to_owned());
        let escaped = format_split_manifest_json("p\"1.js", "./s\\h.js", None, &special);
        assert!(escaped.contains("\"primary\": \"p\\\"1.js\""));
        assert!(escaped.contains("\"shim\": \"./s\\\\h.js\""));
        assert!(escaped.contains("\"k\\\"\\\\\": \"a\\nb\\rc\\td\\be\\ff\\u0001.js\""));
    }

    #[test]
    fn synthesize_split_stub_preserves_fixed_name_and_dispatches_to_table() {
        let orig = LinkItem {
            name: JsName::new("__nv_split_my_chunk".to_owned()),
            kind: ItemKind::Fn,
            js: "function __nv_split_my_chunk(){return 1}\n".to_owned(),
            refs: BTreeSet::new(),
            zombies: Vec::new(),
            seeds: Vec::new(),
            ir: None,
            linkage: Linkage::exported("__nv_split_my_chunk".to_owned()),
            debug_path: "demo::__nv_split_my_chunk".to_owned(),
            map: ItemMap::default(),
            dts: None,
        };
        let stub = synthesize_split_stub(&orig, "my-chunk", true);
        assert_eq!(stub.linkage.fixed_name.as_deref(), Some("__nv_split_my_chunk"));
        assert!(stub.js.contains("__rt.__nv_split_table[\"my-chunk\"](...a)"), "js={}", stub.js);
        assert!(stub.refs.contains(&JsName::new(SHIM_NAMESPACE.to_owned())));
    }
}
