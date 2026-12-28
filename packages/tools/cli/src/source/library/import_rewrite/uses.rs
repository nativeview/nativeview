//! `use`-tree alias extraction, local-shadowing collection, and `use` item formatting helpers for
//! `import_rewrite` and `root_alias`.

use std::collections::BTreeSet;

use nativeview_edit::{Change, Patch};
use syn::spanned::Spanned;

use crate::add::rewrite::{LineIndex, collect_flat_use_leaves};

use nativeview_abi::push_unique;

fn collect_self_aliases(tree: &syn::UseTree, default_name: &str, aliases: &mut Vec<String>) {
    match tree {
        syn::UseTree::Name(n) if n.ident == "self" => push_unique(aliases, default_name.to_owned()),
        syn::UseTree::Rename(r) if r.ident == "self" => push_unique(aliases, r.rename.to_string()),
        syn::UseTree::Group(g) => {
            for item in &g.items {
                collect_self_aliases(item, default_name, aliases);
            }
        }
        _ => {}
    }
}

fn collect_under_nativeview_aliases(tree: &syn::UseTree, aliases: &mut Vec<String>) {
    match tree {
        syn::UseTree::Name(n) if n.ident == "ui" => push_unique(aliases, "ui".to_owned()),
        syn::UseTree::Rename(r) if r.ident == "ui" => push_unique(aliases, r.rename.to_string()),
        syn::UseTree::Path(p) if p.ident == "ui" => collect_self_aliases(&p.tree, "ui", aliases),
        syn::UseTree::Group(g) => {
            for item in &g.items {
                collect_under_nativeview_aliases(item, aliases);
            }
        }
        _ => {}
    }
}

fn collect_displaced_root_aliases(tree: &syn::UseTree, da: &str, aliases: &mut Vec<String>) {
    match tree {
        syn::UseTree::Name(n) if n.ident == da => push_unique(aliases, da.to_owned()),
        syn::UseTree::Rename(r) if r.ident == da => push_unique(aliases, r.rename.to_string()),
        syn::UseTree::Path(p) if p.ident == da => collect_self_aliases(&p.tree, da, aliases),
        syn::UseTree::Path(p) if p.ident == "super" => {
            collect_displaced_root_aliases(&p.tree, da, aliases);
        }
        syn::UseTree::Group(g) => {
            for item in &g.items {
                collect_displaced_root_aliases(item, da, aliases);
            }
        }
        _ => {}
    }
}

/// Collects UI crate aliases declared directly by `tree` (including `{self}` and displaced
/// `crate::<da>` / `super::...::<da>` forms).
pub(crate) fn collect_ui_aliases(
    tree: &syn::UseTree,
    displaced_root_alias: Option<&str>,
    aliases: &mut Vec<String>,
) {
    match tree {
        syn::UseTree::Rename(r) if r.ident == "nativeview_ui" => {
            push_unique(aliases, r.rename.to_string());
        }
        syn::UseTree::Path(p) if p.ident == "nativeview_ui" => {
            fn find_self_rename(t: &syn::UseTree, aliases: &mut Vec<String>) {
                match t {
                    syn::UseTree::Rename(r) if r.ident == "self" => {
                        push_unique(aliases, r.rename.to_string());
                    }
                    syn::UseTree::Group(g) => {
                        for item in &g.items {
                            find_self_rename(item, aliases);
                        }
                    }
                    _ => {}
                }
            }
            find_self_rename(&p.tree, aliases);
        }
        syn::UseTree::Path(p) if p.ident == "nativeview" => {
            collect_under_nativeview_aliases(&p.tree, aliases);
        }
        syn::UseTree::Path(p) if p.ident == "crate" || p.ident == "super" => {
            if let Some(da) = displaced_root_alias {
                collect_displaced_root_aliases(&p.tree, da, aliases);
            }
        }
        _ => {}
    }
}

/// Collects every identifier explicitly bound into the current scope by a non-glob `use` tree
/// so glob-shadow insertion never introduces duplicate-import `E0252` errors (M2).
pub(in super::super) fn collect_explicit_imported_names(
    tree: &syn::UseTree,
    out: &mut BTreeSet<String>,
) {
    fn walk(tree: &syn::UseTree, parent: Option<&str>, out: &mut BTreeSet<String>) {
        match tree {
            syn::UseTree::Path(p) => walk(&p.tree, Some(&p.ident.to_string()), out),
            syn::UseTree::Name(n) => {
                let s = n.ident.to_string();
                if s == "self" {
                    if let Some(p) = parent {
                        out.insert(p.to_owned());
                    }
                } else {
                    out.insert(s);
                }
            }
            syn::UseTree::Rename(r) => {
                let s = r.rename.to_string();
                if s != "_" {
                    out.insert(s);
                }
            }
            syn::UseTree::Group(g) => {
                for item in &g.items {
                    walk(item, parent, out);
                }
            }
            syn::UseTree::Glob(_) => {}
        }
    }
    walk(tree, None, out);
}

/// Returns `true` when any item in `items` explicitly imports or defines `ident`.
pub(in super::super) fn items_shadow_ident(items: &[syn::Item], ident: &str) -> bool {
    let mut names = BTreeSet::new();
    for item in items {
        match item {
            syn::Item::Use(u) => collect_explicit_imported_names(&u.tree, &mut names),
            other => super::collect_local_defined_item_name(other, &mut names),
        }
    }
    names.contains(ident)
}

/// Collects the identifier defined by a local item (`fn`, `struct`, `enum`, `type`, `const`,
/// `static`, `mod`, `trait`, `union`, `trait_alias`) so glob-shadow insertion never introduces
/// `E0255` and scope-aware alias rewrites respect local shadowing.
pub(in super::super) fn collect_local_defined_item_name(
    item: &syn::Item,
    out: &mut BTreeSet<String>,
) {
    let ident = match item {
        syn::Item::Fn(i) => Some(&i.sig.ident),
        syn::Item::Struct(i) => Some(&i.ident),
        syn::Item::Enum(i) => Some(&i.ident),
        syn::Item::Type(i) => Some(&i.ident),
        syn::Item::Const(i) => Some(&i.ident),
        syn::Item::Static(i) => Some(&i.ident),
        syn::Item::Mod(i) => Some(&i.ident),
        syn::Item::Trait(i) => Some(&i.ident),
        syn::Item::Union(i) => Some(&i.ident),
        syn::Item::TraitAlias(i) => Some(&i.ident),
        _ => None,
    };
    if let Some(id) = ident {
        out.insert(id.to_string());
    }
}

fn tree_has_glob(tree: &syn::UseTree) -> bool {
    match tree {
        syn::UseTree::Glob(_) => true,
        syn::UseTree::Group(g) => g.items.iter().any(tree_has_glob),
        _ => false,
    }
}

/// Returns `true` when `items` contains `use <prefix>::*;` (e.g. `use super::*;` / `use crate::*;`).
pub(in super::super) fn items_have_glob_prefix(items: &[syn::Item], prefix: &str) -> bool {
    items.iter().any(|item| {
        let syn::Item::Use(u) = item else {
            return false;
        };
        matches!(&u.tree, syn::UseTree::Path(p) if p.ident == prefix && tree_has_glob(&p.tree))
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn rewrite_single_use_item(
    src: &str,
    index: &LineIndex,
    u: &syn::ItemUse,
    exported_syms: &[&str],
    aliases: &[String],
    displaced_root_alias: Option<&str>,
    local_mod_path: &str,
    glob_insert: &mut Option<(usize, String, String)>,
    edits: &mut Vec<(usize, usize, String)>,
) {
    let Some((root_prefix, inner)) = ui_use_root(&u.tree, aliases, displaced_root_alias) else {
        return;
    };
    let mut leaves = Vec::new();
    collect_flat_use_leaves(inner, &mut Vec::new(), &mut leaves);

    let mut moved: Vec<String> = Vec::new();
    let mut kept: Vec<String> = Vec::new();
    let mut has_glob = false;
    for (segs, disp) in leaves {
        let is_ui_leaf = root_prefix != "nativeview"
            || matches!(segs.first().map(String::as_str), Some("ui" | "prelude"));
        if is_ui_leaf && segs.last().map(String::as_str) == Some("*") {
            has_glob = true;
            kept.push(disp);
            continue;
        }
        let sym_name = segs.last().map(String::as_str).unwrap_or("");
        if is_ui_leaf && exported_syms.contains(&sym_name) {
            let leaf_disp = if let Some((_, alias)) = disp.split_once(" as ") {
                format!("{sym_name} as {alias}")
            } else {
                sym_name.to_owned()
            };
            moved.push(leaf_disp);
        } else {
            kept.push(normalize_kept_leaf(disp));
        }
    }

    let use_start = index.offset(src, u.use_token.span().start());
    let vis_start = match &u.vis {
        syn::Visibility::Inherited => use_start,
        v => index.spanned_range(src, v).0,
    };
    let semi_end = index.offset(src, u.semi_token.span().end());
    let vis_prefix = &src[vis_start..use_start];
    let indent = line_indent_before(src, vis_start);

    if has_glob && glob_insert.is_none() {
        let line_end = line_end_after(src, semi_end);
        *glob_insert = Some((line_end, indent.to_owned(), vis_prefix.to_owned()));
    }
    if moved.is_empty() {
        return;
    }

    let non_doc_attrs = format_non_doc_attrs(src, index, &u.attrs, indent);
    let local_stmt = format_local_use_stmt(vis_prefix, local_mod_path, &moved);
    let repl = if kept.is_empty() {
        local_stmt
    } else {
        let kept_stmt = format_root_use_stmt(vis_prefix, &root_prefix, &kept);
        format!("{kept_stmt}\n{non_doc_attrs}{indent}{local_stmt}")
    };
    edits.push((vis_start, semi_end, repl));
}

fn normalize_kept_leaf(disp: String) -> String {
    if let Some((path, alias)) = disp.split_once(" as ") {
        if let Some(prefix) = path.strip_suffix("::self") {
            return format!("{prefix} as {alias}");
        }
    } else if let Some(prefix) = disp.strip_suffix("::self") {
        return prefix.to_owned();
    }
    disp
}

fn line_indent_before(src: &str, offset: usize) -> &str {
    let line_start = src[..offset].rfind('\n').map_or(0, |i| i + 1);
    let prefix = &src[line_start..offset];
    if prefix.bytes().all(|b| b == b' ' || b == b'\t') {
        prefix
    } else {
        ""
    }
}

fn line_end_after(src: &str, offset: usize) -> usize {
    let mut end = offset;
    let bytes = src.as_bytes();
    while end < bytes.len() && (bytes[end] == b' ' || bytes[end] == b'\t') {
        end += 1;
    }
    if end < bytes.len() && bytes[end] == b'\r' {
        end += 1;
    }
    if end < bytes.len() && bytes[end] == b'\n' {
        end += 1;
    }
    end
}

fn format_non_doc_attrs(
    src: &str,
    index: &LineIndex,
    attrs: &[syn::Attribute],
    indent: &str,
) -> String {
    let mut out = String::new();
    for attr in attrs {
        if attr.path().is_ident("doc") {
            continue;
        }
        let (s, e) = index.spanned_range(src, attr);
        out.push_str(indent);
        out.push_str(src[s..e].trim());
        out.push('\n');
    }
    out
}

pub(in super::super) fn edits_to_patch(
    src: &str,
    mut edits: Vec<(usize, usize, String)>,
) -> (String, Patch) {
    edits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    let mut changes = Vec::with_capacity(edits.len());
    let mut cursor = 0usize;
    for (start, end, replacement) in edits {
        if start < cursor || end < start || end > src.len() {
            continue;
        }
        if src[start..end] != replacement {
            changes.push(Change::new(start..end, replacement));
        }
        cursor = end;
    }
    let patch = Patch::new(changes);
    let next = patch.apply(src);
    (next, patch)
}

fn format_root_use_stmt(vis_prefix: &str, root_prefix: &str, kept: &[String]) -> String {
    if kept.len() == 1 {
        let only = kept[0].as_str();
        if only == "self" {
            return format!("{vis_prefix}use {root_prefix};");
        }
        if let Some(alias) = only.strip_prefix("self as ") {
            return format!("{vis_prefix}use {root_prefix} as {alias};");
        }
        if let Some(sub) = only.strip_suffix("::self") {
            return format!("{vis_prefix}use {root_prefix}::{sub};");
        }
        return format!("{vis_prefix}use {root_prefix}::{only};");
    }
    format!("{vis_prefix}use {root_prefix}::{{{}}};", kept.join(", "))
}

pub(super) fn format_local_use_stmt(
    vis_prefix: &str,
    local_mod_path: &str,
    items: &[String],
) -> String {
    let mut uniq = items.to_vec();
    uniq.sort();
    uniq.dedup();
    if uniq.len() == 1 {
        format!("{vis_prefix}use {local_mod_path}::{};", uniq[0])
    } else {
        format!("{vis_prefix}use {local_mod_path}::{{{}}};", uniq.join(", "))
    }
}

fn ui_use_root<'a>(
    tree: &'a syn::UseTree,
    aliases: &[String],
    displaced_root_alias: Option<&str>,
) -> Option<(String, &'a syn::UseTree)> {
    let syn::UseTree::Path(p1) = tree else {
        return None;
    };
    let first = p1.ident.to_string();
    if first == "nativeview_ui" {
        return Some(("nativeview_ui".to_owned(), p1.tree.as_ref()));
    }
    if first == "nativeview" {
        return match p1.tree.as_ref() {
            syn::UseTree::Path(p2) if p2.ident == "ui" => {
                Some(("nativeview::ui".to_owned(), p2.tree.as_ref()))
            }
            syn::UseTree::Path(p2) if p2.ident == "prelude" => {
                Some(("nativeview".to_owned(), p1.tree.as_ref()))
            }
            syn::UseTree::Group(_) => Some(("nativeview".to_owned(), p1.tree.as_ref())),
            _ => None,
        };
    }
    if let Some(da) = displaced_root_alias {
        if first == "crate"
            && let syn::UseTree::Path(p2) = p1.tree.as_ref()
            && p2.ident == da
        {
            return Some((format!("crate::{da}"), p2.tree.as_ref()));
        }
        if first == "super" {
            let mut prefix = String::from("super");
            let mut cur = p1.tree.as_ref();
            while let syn::UseTree::Path(pn) = cur {
                if pn.ident == "super" {
                    prefix.push_str("::super");
                    cur = pn.tree.as_ref();
                } else if pn.ident == da {
                    prefix.push_str("::");
                    prefix.push_str(da);
                    return Some((prefix, pn.tree.as_ref()));
                } else {
                    break;
                }
            }
        }
    }
    if aliases.iter().any(|a| a == &first) {
        return Some((first, p1.tree.as_ref()));
    }
    None
}
