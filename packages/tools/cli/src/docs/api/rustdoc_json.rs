//! Rustdoc JSON (`format_version` ~60) -> [`ApiCrate`] + [`ApiItem`] extractor.

use std::collections::{BTreeSet, HashMap};

use nativeview_mdx::{ApiCrate, ApiItem, ApiItemKind, ApiMember, ApiMemberKind, first_doc_summary};
use serde_json::{Map, Value};

use super::format_sig::{
    extract_span, fmt_function_sig, fmt_generics, fmt_type, fmt_variant_sig, id_to_key,
};

use super::ExtractedCrate;

pub(super) fn extract_crate(
    doc: &Value,
    foreign_docs: &HashMap<String, Value>,
    crate_idx: u16,
    pkg_name: &str,
    lib_name: &str,
    version: &str,
    published: bool,
) -> Result<ExtractedCrate, String> {
    let index = doc
        .get("index")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{pkg_name}: missing rustdoc `index` object"))?;
    let paths = doc.get("paths").and_then(Value::as_object);
    let root_id = doc
        .get("root")
        .and_then(id_to_key)
        .ok_or_else(|| format!("{pkg_name}: missing rustdoc `root` id"))?;
    let root_item = index
        .get(&root_id)
        .ok_or_else(|| format!("{pkg_name}: root id `{root_id}` not in index"))?;

    let crate_docs = root_item
        .get("docs")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let krate = ApiCrate {
        name: pkg_name.to_owned(),
        lib_name: lib_name.to_owned(),
        version: version.to_owned(),
        summary: first_doc_summary(&crate_docs),
        docs: crate_docs,
        published,
    };

    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    collect_module_items(
        index,
        paths,
        foreign_docs,
        root_item,
        crate_idx,
        "",
        0,
        &mut seen,
        &mut items,
    );

    items.sort_by(|a, b| {
        a.module_path
            .cmp(&b.module_path)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.name.cmp(&b.name))
    });
    // Drop submodule re-exports (e.g. `prelude::view!`) already exported at crate root.
    let root_names: BTreeSet<(ApiItemKind, String)> = items
        .iter()
        .filter(|it| it.module_path.is_empty())
        .map(|it| (it.kind, it.name.clone()))
        .collect();
    items.retain(|it| it.module_path.is_empty() || !root_names.contains(&(it.kind, it.name.clone())));

    Ok(ExtractedCrate { krate, items })
}

#[allow(clippy::too_many_arguments)]
fn collect_module_items(
    index: &Map<String, Value>,
    paths: Option<&Map<String, Value>>,
    foreign_docs: &HashMap<String, Value>,
    module_item: &Value,
    crate_idx: u16,
    module_path: &str,
    depth: usize,
    seen: &mut BTreeSet<(String, ApiItemKind, String)>,
    out: &mut Vec<ApiItem>,
) {
    if depth > 2 {
        return;
    }
    let Some(child_ids) = module_item
        .get("inner")
        .and_then(|i| i.get("module"))
        .and_then(|m| m.get("items"))
        .and_then(Value::as_array)
    else {
        return;
    };

    for raw_id in child_ids {
        let Some(key) = id_to_key(raw_id) else {
            continue;
        };
        let Some(item) = index.get(&key) else {
            continue;
        };
        let Some(inner) = item.get("inner").and_then(Value::as_object) else {
            continue;
        };

        // Resolve `pub use` re-exports at the current module path (including cross-crate re-exports).
        if let Some(use_obj) = inner.get("use").and_then(Value::as_object) {
            if use_obj.get("is_glob").and_then(Value::as_bool) == Some(true) {
                if let Some(target_key) = use_obj.get("id").and_then(id_to_key)
                    && let Some(target) = index.get(&target_key)
                {
                    collect_module_items(
                        index,
                        paths,
                        foreign_docs,
                        target,
                        crate_idx,
                        module_path,
                        depth + 1,
                        seen,
                        out,
                    );
                }
                continue;
            }
            if let Some(target_key) = use_obj.get("id").and_then(id_to_key) {
                let alias = use_obj.get("name").and_then(Value::as_str);
                if let Some(target) = index.get(&target_key) {
                    push_item(
                        index,
                        paths,
                        foreign_docs,
                        target,
                        alias,
                        crate_idx,
                        module_path,
                        depth,
                        seen,
                        out,
                    );
                } else {
                    push_foreign_reexport(
                        paths,
                        foreign_docs,
                        item,
                        use_obj,
                        &target_key,
                        crate_idx,
                        module_path,
                        depth,
                        seen,
                        out,
                    );
                }
            }
            continue;
        }

        push_item(
            index,
            paths,
            foreign_docs,
            item,
            None,
            crate_idx,
            module_path,
            depth,
            seen,
            out,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn push_foreign_reexport(
    paths: Option<&Map<String, Value>>,
    foreign_docs: &HashMap<String, Value>,
    use_item: &Value,
    use_obj: &Map<String, Value>,
    target_key: &str,
    crate_idx: u16,
    module_path: &str,
    depth: usize,
    seen: &mut BTreeSet<(String, ApiItemKind, String)>,
    out: &mut Vec<ApiItem>,
) {
    let Some(path_entry) = paths.and_then(|p| p.get(target_key)) else {
        return;
    };
    let Some(path_segs) = path_entry.get("path").and_then(Value::as_array) else {
        return;
    };
    let segs: Vec<&str> = path_segs.iter().filter_map(Value::as_str).collect();
    let Some((&foreign_crate, rest)) = segs.split_first() else {
        return;
    };
    let Some(&orig_name) = rest.last() else {
        return;
    };
    let alias = use_obj
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(orig_name);
    if alias.starts_with("__") {
        return;
    }
    let kind_str = path_entry.get("kind").and_then(Value::as_str).unwrap_or("");
    let Some(kind) = path_kind_to_api_kind(kind_str) else {
        return;
    };

    // Prefer full item metadata (docs, signature, members, span) from the companion crate's JSON.
    if let Some(fdoc) = foreign_docs.get(foreign_crate)
        && let Some(findex) = fdoc.get("index").and_then(Value::as_object)
        && let Some(ftarget) = find_foreign_item(findex, orig_name, kind_str)
    {
        push_item(
            findex,
            fdoc.get("paths").and_then(Value::as_object),
            foreign_docs,
            ftarget,
            Some(alias),
            crate_idx,
            module_path,
            depth + 1,
            seen,
            out,
        );
        return;
    }

    let key = (module_path.to_owned(), kind, alias.to_owned());
    if !seen.insert(key) {
        return;
    }
    let docs = use_item
        .get("docs")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let (source_file, source_line) = extract_span(use_item);
    let source = use_obj
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or(alias);
    let signature = match kind_str {
        "proc_attribute" => format!("#[{alias}]"),
        "proc_derive" => format!("#[derive({alias})]"),
        "macro" | "proc_macro" => format!("{alias}!(...)"),
        _ => format!("pub use {source};"),
    };
    out.push(ApiItem {
        crate_idx,
        kind,
        name: alias.to_owned(),
        module_path: module_path.to_owned(),
        signature,
        summary: first_doc_summary(&docs),
        docs,
        source_file,
        source_line,
        members: Vec::new(),
    });
}

fn path_kind_to_api_kind(kind: &str) -> Option<ApiItemKind> {
    match kind {
        "struct" => Some(ApiItemKind::Struct),
        "enum" => Some(ApiItemKind::Enum),
        "trait" => Some(ApiItemKind::Trait),
        "function" => Some(ApiItemKind::Function),
        "macro" | "proc_macro" | "proc_attribute" | "proc_derive" => Some(ApiItemKind::Macro),
        "type_alias" => Some(ApiItemKind::TypeAlias),
        "constant" | "static" => Some(ApiItemKind::Constant),
        _ => None,
    }
}

fn find_foreign_item<'a>(
    findex: &'a Map<String, Value>,
    name: &str,
    kind_str: &str,
) -> Option<&'a Value> {
    let want_key = match kind_str {
        "proc_macro" | "proc_attribute" | "proc_derive" => "proc_macro",
        "macro" => "macro",
        other => other,
    };
    findex.values().find(|v| {
        v.get("name").and_then(Value::as_str) == Some(name)
            && v.get("inner").and_then(Value::as_object).is_some_and(|i| {
                i.contains_key(want_key)
                    || (kind_str == "macro" && i.contains_key("proc_macro"))
            })
    })
}

#[allow(clippy::too_many_arguments)]
fn push_item(
    index: &Map<String, Value>,
    paths: Option<&Map<String, Value>>,
    foreign_docs: &HashMap<String, Value>,
    item: &Value,
    alias_name: Option<&str>,
    crate_idx: u16,
    module_path: &str,
    depth: usize,
    seen: &mut BTreeSet<(String, ApiItemKind, String)>,
    out: &mut Vec<ApiItem>,
) {
    let Some(inner) = item.get("inner").and_then(Value::as_object) else {
        return;
    };
    let Some(name) = alias_name.or_else(|| item.get("name").and_then(Value::as_str)) else {
        return;
    };
    if name.starts_with("__") {
        return;
    }

    let (kind, signature, members) = if let Some(s) = inner.get("struct") {
        let sig = format!("pub struct {name}{}", fmt_generics(s.get("generics")));
        let members = extract_struct_members(index, s);
        (ApiItemKind::Struct, sig, members)
    } else if let Some(e) = inner.get("enum") {
        let sig = format!("pub enum {name}{}", fmt_generics(e.get("generics")));
        let members = extract_enum_members(index, e);
        (ApiItemKind::Enum, sig, members)
    } else if let Some(t) = inner.get("trait") {
        let uns = if t.get("is_unsafe").and_then(Value::as_bool) == Some(true) {
            "unsafe "
        } else {
            ""
        };
        let sig = format!("pub {uns}trait {name}{}", fmt_generics(t.get("generics")));
        let members = extract_trait_members(index, t);
        (ApiItemKind::Trait, sig, members)
    } else if let Some(f) = inner.get("function") {
        let sig = fmt_function_sig(name, f, true);
        (ApiItemKind::Function, sig, Vec::new())
    } else if inner.contains_key("macro") {
        (ApiItemKind::Macro, format!("macro_rules! {name}"), Vec::new())
    } else if let Some(pm) = inner.get("proc_macro") {
        let pkind = pm
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("bang");
        let sig = match pkind {
            "attr" => format!("#[{name}]"),
            "derive" => format!("#[derive({name})]"),
            _ => format!("{name}!(...)"),
        };
        (ApiItemKind::Macro, sig, Vec::new())
    } else if let Some(ta) = inner.get("type_alias") {
        let ty = ta.get("type").map(fmt_type).unwrap_or_else(|| "_".to_owned());
        let sig = format!("pub type {name}{} = {ty};", fmt_generics(ta.get("generics")));
        (ApiItemKind::TypeAlias, sig, Vec::new())
    } else if let Some(c) = inner.get("constant") {
        let ty = c.get("type").map(fmt_type).unwrap_or_else(|| "_".to_owned());
        (ApiItemKind::Constant, format!("pub const {name}: {ty};"), Vec::new())
    } else if inner.contains_key("module") {
        // Recurse into direct child modules only one level deep to keep index compact.
        if depth == 0 && module_path.is_empty() {
            collect_module_items(
                index,
                paths,
                foreign_docs,
                item,
                crate_idx,
                name,
                depth + 1,
                seen,
                out,
            );
        }
        return;
    } else {
        return;
    };

    let dedup_key = (module_path.to_owned(), kind, name.to_owned());
    if !seen.insert(dedup_key) {
        return;
    }

    let docs = item
        .get("docs")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let (source_file, source_line) = extract_span(item);

    out.push(ApiItem {
        crate_idx,
        kind,
        name: name.to_owned(),
        module_path: module_path.to_owned(),
        signature,
        summary: first_doc_summary(&docs),
        docs,
        source_file,
        source_line,
        members,
    });
}

fn extract_struct_members(index: &Map<String, Value>, s: &Value) -> Vec<ApiMember> {
    let mut members = Vec::new();
    if let Some(fields) = s
        .get("kind")
        .and_then(|k| k.get("plain"))
        .and_then(|p| p.get("fields"))
        .and_then(Value::as_array)
    {
        for fid in fields {
            let Some(key) = id_to_key(fid) else { continue };
            let Some(fitem) = index.get(&key) else { continue };
            let Some(fname) = fitem.get("name").and_then(Value::as_str) else { continue };
            let ty = fitem
                .get("inner")
                .and_then(|i| i.get("struct_field"))
                .map(fmt_type)
                .unwrap_or_else(|| "_".to_owned());
            let docs = fitem.get("docs").and_then(Value::as_str).unwrap_or("").to_owned();
            members.push(ApiMember {
                kind: ApiMemberKind::Field,
                name: fname.to_owned(),
                signature: format!("pub {fname}: {ty}"),
                summary: first_doc_summary(&docs),
                docs,
            });
        }
    }
    extract_inherent_impl_members(index, s.get("impls"), &mut members);
    members
}

fn extract_enum_members(index: &Map<String, Value>, e: &Value) -> Vec<ApiMember> {
    let mut members = Vec::new();
    if let Some(variants) = e.get("variants").and_then(Value::as_array) {
        for vid in variants {
            let Some(key) = id_to_key(vid) else { continue };
            let Some(vitem) = index.get(&key) else { continue };
            let Some(vname) = vitem.get("name").and_then(Value::as_str) else { continue };
            let docs = vitem.get("docs").and_then(Value::as_str).unwrap_or("").to_owned();
            let sig = fmt_variant_sig(index, vname, vitem.get("inner").and_then(|i| i.get("variant")));
            members.push(ApiMember {
                kind: ApiMemberKind::Variant,
                name: vname.to_owned(),
                signature: sig,
                summary: first_doc_summary(&docs),
                docs,
            });
        }
    }
    extract_inherent_impl_members(index, e.get("impls"), &mut members);
    members
}

fn extract_trait_members(index: &Map<String, Value>, t: &Value) -> Vec<ApiMember> {
    let mut members = Vec::new();
    let Some(ids) = t.get("items").and_then(Value::as_array) else {
        return members;
    };
    for raw_id in ids {
        let Some(key) = id_to_key(raw_id) else { continue };
        let Some(mitem) = index.get(&key) else { continue };
        push_member_item(mitem, false, &mut members);
    }
    members
}

fn extract_inherent_impl_members(
    index: &Map<String, Value>,
    impls: Option<&Value>,
    out: &mut Vec<ApiMember>,
) {
    let Some(impl_ids) = impls.and_then(Value::as_array) else {
        return;
    };
    let mut seen_names = BTreeSet::new();
    for raw_id in impl_ids {
        let Some(key) = id_to_key(raw_id) else { continue };
        let Some(imp_item) = index.get(&key) else { continue };
        let Some(imp) = imp_item.get("inner").and_then(|i| i.get("impl")) else { continue };
        // Keep inherent `impl Type { ... }` blocks only (`trait` is null and not synthetic).
        if !imp.get("trait").is_none_or(Value::is_null) {
            continue;
        }
        if imp.get("is_synthetic").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(method_ids) = imp.get("items").and_then(Value::as_array) else {
            continue;
        };
        for mid in method_ids {
            let Some(mkey) = id_to_key(mid) else { continue };
            let Some(mitem) = index.get(&mkey) else { continue };
            let Some(mname) = mitem.get("name").and_then(Value::as_str) else { continue };
            if !seen_names.insert(mname.to_owned()) {
                continue;
            }
            push_member_item(mitem, true, out);
        }
    }
}

fn push_member_item(mitem: &Value, is_pub: bool, out: &mut Vec<ApiMember>) {
    let Some(inner) = mitem.get("inner").and_then(Value::as_object) else {
        return;
    };
    let Some(name) = mitem.get("name").and_then(Value::as_str) else {
        return;
    };
    let docs = mitem.get("docs").and_then(Value::as_str).unwrap_or("").to_owned();
    let (kind, signature) = if let Some(f) = inner.get("function") {
        (ApiMemberKind::Method, fmt_function_sig(name, f, is_pub))
    } else if let Some(at) = inner.get("assoc_type") {
        let def = at
            .get("type")
            .filter(|v| !v.is_null())
            .map(|t| format!(" = {}", fmt_type(t)))
            .unwrap_or_default();
        (ApiMemberKind::AssocType, format!("type {name}{def};"))
    } else if let Some(ac) = inner.get("assoc_const") {
        let ty = ac.get("type").map(fmt_type).unwrap_or_else(|| "_".to_owned());
        let vis = if is_pub { "pub " } else { "" };
        (ApiMemberKind::AssocConst, format!("{vis}const {name}: {ty};"))
    } else {
        return;
    };
    out.push(ApiMember {
        kind,
        name: name.to_owned(),
        signature,
        summary: first_doc_summary(&docs),
        docs,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_reexported_struct_with_inherent_method_and_function() {
        let json: Value = serde_json::json!({
            "root": 0,
            "index": {
                "0": {
                    "name": "sample_crate",
                    "docs": "Sample crate summary.\n\nMore details.",
                    "inner": { "module": { "items": [1, 2] } }
                },
                "1": {
                    "name": "take_photo",
                    "docs": "Captures a photo.",
                    "span": { "filename": "packages/sample/src/lib.rs", "begin": [12, 1] },
                    "inner": {
                        "function": {
                            "header": { "is_const": false, "is_async": false, "is_unsafe": false },
                            "generics": { "params": [] },
                            "sig": {
                                "inputs": [["session_id", { "primitive": "u32" }]],
                                "output": { "primitive": "bool" }
                            }
                        }
                    }
                },
                "2": {
                    "inner": { "use": { "name": "Client", "id": 3, "is_glob": false } }
                },
                "3": {
                    "name": "Client",
                    "docs": "Client handle.",
                    "span": { "filename": "packages/sample/src/client.rs", "begin": [5, 1] },
                    "inner": {
                        "struct": {
                            "generics": { "params": [] },
                            "kind": { "plain": { "fields": [] } },
                            "impls": [4]
                        }
                    }
                },
                "4": {
                    "inner": {
                        "impl": {
                            "trait": null,
                            "is_synthetic": false,
                            "items": [5]
                        }
                    }
                },
                "5": {
                    "name": "open",
                    "docs": "Opens a session.",
                    "inner": {
                        "function": {
                            "header": { "is_const": false, "is_async": false, "is_unsafe": false },
                            "generics": { "params": [] },
                            "sig": {
                                "inputs": [["self", { "borrowed_ref": { "is_mutable": false, "type": { "generic": "Self" } } }]],
                                "output": { "primitive": "u32" }
                            }
                        }
                    }
                }
            }
        });

        let extracted = extract_crate(
            &json,
            &HashMap::new(),
            0,
            "sample-crate",
            "sample_crate",
            "0.1.0",
            true,
        )
        .expect("extract");
        assert_eq!(extracted.krate.summary, "Sample crate summary.");
        assert_eq!(extracted.items.len(), 2);
        let client = extracted
            .items
            .iter()
            .find(|i| i.name == "Client")
            .expect("Client");
        assert_eq!(client.members.len(), 1);
        assert_eq!(client.members[0].signature, "pub fn open(&self) -> u32");
        let func = extracted
            .items
            .iter()
            .find(|i| i.name == "take_photo")
            .expect("take_photo");
        assert_eq!(func.signature, "pub fn take_photo(session_id: u32) -> bool");
    }
}
