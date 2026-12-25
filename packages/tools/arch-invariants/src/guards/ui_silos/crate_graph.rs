//! Module-visibility graph for `packages/framework/ui/src/` used by
//! `[INV:ui-components-public-imports]`.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{TokenStream, TokenTree};

use crate::is_cfg_test_attr;

pub(super) const UI_SRC_DIR: &str = "packages/framework/ui/src";

#[derive(Debug, Default)]
pub(super) struct ModInfo {
    pub(super) is_pub: bool,
    pub(super) pub_items: BTreeSet<String>,
    pub(super) private_items: BTreeSet<String>,
    pub(super) private_use_aliases: BTreeSet<String>,
    pub(super) private_methods: BTreeMap<String, BTreeSet<String>>,
    pub(super) pub_reexports: BTreeMap<String, Vec<String>>,
    pub(super) pub_glob_reexports: Vec<Vec<String>>,
    pub(super) has_external_pub_glob: bool,
    pub(super) has_opaque_macros: bool,
}

#[derive(Debug, Default)]
pub(super) struct CrateGraph {
    pub(super) mods: BTreeMap<Vec<String>, ModInfo>,
    pub(super) file_to_mod: BTreeMap<String, Vec<String>>,
}

impl CrateGraph {
    pub(super) fn build(files: &BTreeMap<String, (String, syn::File)>) -> Self {
        let mut g = Self::default();
        let root_file = format!("{UI_SRC_DIR}/lib.rs");
        if files.contains_key(&root_file) {
            g.walk_file(&root_file, Vec::new(), true, files);
        }
        g
    }

    fn walk_file(
        &mut self,
        file: &str,
        mod_path: Vec<String>,
        is_pub: bool,
        files: &BTreeMap<String, (String, syn::File)>,
    ) {
        let Some((_, ast)) = files.get(file) else {
            return;
        };
        self.file_to_mod.insert(file.to_owned(), mod_path.clone());
        let dir = file.rsplit_once('/').map_or("", |(d, _)| d);
        let stem = file
            .rsplit_once('/')
            .map_or(file, |(_, f)| f)
            .strip_suffix(".rs")
            .unwrap_or("");
        let child_dir = if matches!(stem, "lib" | "mod") {
            dir.to_owned()
        } else {
            format!("{dir}/{stem}")
        };
        self.walk_items(&ast.items, &mod_path, is_pub, dir, &child_dir, files);
    }

    fn walk_items(
        &mut self,
        items: &[syn::Item],
        mod_path: &[String],
        is_pub: bool,
        dir: &str,
        child_dir: &str,
        files: &BTreeMap<String, (String, syn::File)>,
    ) {
        let info = self.mods.entry(mod_path.to_vec()).or_default();
        info.is_pub |= is_pub;

        let mut child_mods: Vec<(Vec<String>, bool, Option<String>, Option<&[syn::Item]>)> =
            Vec::new();
        for item in items {
            if is_cfg_test_attr(item_attrs(item)) {
                continue;
            }
            match item {
                syn::Item::Mod(m) => {
                    let name = m.ident.to_string();
                    let sub_pub = matches!(m.vis, syn::Visibility::Public(_));
                    let mut sub_path = mod_path.to_vec();
                    sub_path.push(name.clone());
                    let entry = self.mods.entry(mod_path.to_vec()).or_default();
                    if sub_pub {
                        entry.pub_items.insert(name.clone());
                    } else {
                        entry.private_items.insert(name.clone());
                    }
                    if let Some((_, content)) = &m.content {
                        child_mods.push((sub_path, sub_pub, None, Some(content.as_slice())));
                    } else {
                        let explicit = m
                            .attrs
                            .iter()
                            .find(|a| a.path().is_ident("path"))
                            .and_then(|a| match &a.meta {
                                syn::Meta::NameValue(nv) => match &nv.value {
                                    syn::Expr::Lit(syn::ExprLit {
                                        lit: syn::Lit::Str(s),
                                        ..
                                    }) => Some(format!("{dir}/{}", s.value())),
                                    _ => None,
                                },
                                _ => None,
                            });
                        let candidate = explicit.unwrap_or_else(|| {
                            let flat = format!("{child_dir}/{name}.rs");
                            if files.contains_key(&flat) {
                                flat
                            } else {
                                format!("{child_dir}/{name}/mod.rs")
                            }
                        });
                        child_mods.push((sub_path, sub_pub, Some(candidate), None));
                    }
                }
                syn::Item::Use(u) => {
                    let is_pub_use = matches!(u.vis, syn::Visibility::Public(_));
                    let mut aliases = Vec::new();
                    let mut globs = Vec::new();
                    let mut ext_glob = false;
                    flatten_use(
                        mod_path,
                        &mut Vec::new(),
                        &u.tree,
                        &mut aliases,
                        &mut globs,
                        &mut ext_glob,
                    );
                    let entry = self.mods.entry(mod_path.to_vec()).or_default();
                    if is_pub_use {
                        for (local, target) in aliases {
                            entry.pub_items.insert(local.clone());
                            if !target.is_empty() {
                                entry.pub_reexports.insert(local, target);
                            }
                        }
                        entry.pub_glob_reexports.extend(globs);
                        entry.has_external_pub_glob |= ext_glob;
                    } else {
                        for (local, _) in aliases {
                            entry.private_use_aliases.insert(local);
                        }
                    }
                }
                syn::Item::Impl(imp) if imp.trait_.is_none() => {
                    if let syn::Type::Path(tp) = imp.self_ty.as_ref()
                        && let Some(ty_seg) = tp.path.segments.last()
                    {
                        let ty_name = ty_seg.ident.to_string();
                        let entry = self.mods.entry(mod_path.to_vec()).or_default();
                        for impl_item in &imp.items {
                            match impl_item {
                                syn::ImplItem::Fn(f)
                                    if !matches!(f.vis, syn::Visibility::Public(_)) =>
                                {
                                    entry
                                        .private_methods
                                        .entry(ty_name.clone())
                                        .or_default()
                                        .insert(f.sig.ident.to_string());
                                }
                                syn::ImplItem::Const(c)
                                    if !matches!(c.vis, syn::Visibility::Public(_)) =>
                                {
                                    entry
                                        .private_methods
                                        .entry(ty_name.clone())
                                        .or_default()
                                        .insert(c.ident.to_string());
                                }
                                _ => {}
                            }
                        }
                    }
                }
                syn::Item::Macro(m) => {
                    let entry = self.mods.entry(mod_path.to_vec()).or_default();
                    if m.mac.path.is_ident("recipe") {
                        for name in extract_pub_recipe_names(m.mac.tokens.clone()) {
                            entry.pub_items.insert(format!("{name}Props"));
                            entry.pub_items.insert(format!("{name}Slots"));
                            entry.pub_items.insert(format!("{name}Resolved"));
                            entry.pub_items.insert(name);
                        }
                    } else {
                        entry.has_opaque_macros = true;
                    }
                }
                _ => {
                    if let Some((ident, vis)) = item_ident_and_vis(item) {
                        let entry = self.mods.entry(mod_path.to_vec()).or_default();
                        if matches!(vis, syn::Visibility::Public(_)) {
                            entry.pub_items.insert(ident);
                        } else {
                            entry.private_items.insert(ident);
                        }
                    }
                }
            }
        }

        for (sub_path, sub_pub, sub_file, inline) in child_mods {
            if let Some(content) = inline {
                let sub_dir = format!(
                    "{child_dir}/{}",
                    sub_path.last().map(String::as_str).unwrap_or("")
                );
                self.walk_items(content, &sub_path, sub_pub, dir, &sub_dir, files);
            } else if let Some(path) = sub_file {
                self.walk_file(&path, sub_path, sub_pub, files);
            }
        }
    }

    fn resolve_pub_in_mod(
        &self,
        cur: &[String],
        seg: &str,
        depth: usize,
    ) -> Option<Vec<String>> {
        if depth > 8 {
            return None;
        }
        let info = self.mods.get(cur)?;
        if let Some(target) = info.pub_reexports.get(seg) {
            return Some(target.clone());
        }
        if info.pub_items.contains(seg) {
            let mut next = cur.to_vec();
            next.push(seg.to_owned());
            return Some(next);
        }
        for glob_mod in &info.pub_glob_reexports {
            if let Some(found) = self.resolve_pub_in_mod(glob_mod, seg, depth + 1) {
                return Some(found);
            }
        }
        None
    }

    fn mod_has_external_or_opaque_pub(&self, cur: &[String], depth: usize) -> bool {
        if depth > 8 {
            return false;
        }
        let Some(info) = self.mods.get(cur) else {
            return false;
        };
        if info.has_external_pub_glob || info.has_opaque_macros {
            return true;
        }
        info.pub_glob_reexports
            .iter()
            .any(|g| self.mod_has_external_or_opaque_pub(g, depth + 1))
    }

    pub(super) fn check_crate_path(&self, owner_mod: &[String], segs: &[String]) -> Option<String> {
        let mut cur: Vec<String> = Vec::new();
        let mut i = 0usize;
        let mut hops = 0usize;
        while i < segs.len() && hops < 16 {
            hops += 1;
            let seg = &segs[i];
            if seg == "*" {
                if let Some(cur_info) = self.mods.get(&cur)
                    && cur != owner_mod
                    && !cur_info.is_pub
                {
                    return Some(format!(
                        "glob-imports non-public module `crate::{}::*`",
                        cur.join("::")
                    ));
                }
                return None;
            }
            let mut next = cur.clone();
            next.push(seg.clone());
            if let Some(info) = self.mods.get(&next) {
                if !info.is_pub && next != owner_mod {
                    return Some(format!(
                        "references non-public module `crate::{}` (publish via `nativeview_ui::parts` or `nativeview-primitives`)",
                        next.join("::")
                    ));
                }
                cur = next;
                i += 1;
                continue;
            }
            if let Some(cur_info) = self.mods.get(&cur) {
                if cur != owner_mod {
                    if cur_info.private_items.contains(seg) {
                        let prefix = format_mod_prefix(&cur);
                        return Some(format!(
                            "references non-public item `crate::{prefix}{seg}` outside its own file"
                        ));
                    }
                    if cur_info.private_use_aliases.contains(seg)
                        && self.resolve_pub_in_mod(&cur, seg, 0).is_none()
                    {
                        let prefix = format_mod_prefix(&cur);
                        return Some(format!(
                            "references non-public `use` alias `crate::{prefix}{seg}` outside its own file"
                        ));
                    }
                }

                if let Some(target) = self.resolve_pub_in_mod(&cur, seg, 0) {
                    if let Some(member) = segs.get(i + 1) {
                        let (def_mod, def_ty) = if !target.is_empty() {
                            (
                                &target[..target.len() - 1],
                                target.last().map(String::as_str).unwrap_or(""),
                            )
                        } else {
                            (cur.as_slice(), seg.as_str())
                        };
                        if def_mod != owner_mod
                            && let Some(def_info) = self.mods.get(def_mod)
                            && def_info
                                .private_methods
                                .get(def_ty)
                                .is_some_and(|m| m.contains(member))
                        {
                            return Some(format!(
                                "calls non-public associated item `{def_ty}::{member}` outside its own file"
                            ));
                        }
                    }
                    if self.mods.contains_key(&target) {
                        cur = target;
                        i += 1;
                        continue;
                    }
                    return None;
                }

                if cur != owner_mod && !self.mod_has_external_or_opaque_pub(&cur, 0) {
                    let prefix = format_mod_prefix(&cur);
                    return Some(format!(
                        "references unresolved crate-internal path `crate::{prefix}{seg}`"
                    ));
                }
            }
            return None;
        }
        None
    }

    pub(super) fn check_local_assoc_call(
        &self,
        owner_mod: &[String],
        local_imports: &BTreeMap<String, Vec<String>>,
        segs: &[String],
    ) -> Option<String> {
        if segs.len() < 2 {
            return None;
        }
        let ty = &segs[0];
        let member = &segs[1];
        let full_target = local_imports.get(ty)?;
        let mut resolved = full_target.clone();
        for _ in 0..8 {
            if resolved.is_empty() {
                break;
            }
            let (parent, leaf) = (&resolved[..resolved.len() - 1], &resolved[resolved.len() - 1]);
            if let Some(info) = self.mods.get(parent)
                && let Some(next) = info.pub_reexports.get(leaf)
                && next != &resolved
            {
                resolved = next.clone();
                continue;
            }
            break;
        }
        if resolved.is_empty() {
            return None;
        }
        let (def_mod, def_ty) = (&resolved[..resolved.len() - 1], &resolved[resolved.len() - 1]);
        if def_mod != owner_mod
            && let Some(info) = self.mods.get(def_mod)
            && info
                .private_methods
                .get(def_ty)
                .is_some_and(|ms| ms.contains(member))
        {
            return Some(format!(
                "calls non-public associated item `{def_ty}::{member}` outside its own file"
            ));
        }
        None
    }
}

fn format_mod_prefix(cur: &[String]) -> String {
    if cur.is_empty() {
        String::new()
    } else {
        format!("{}::", cur.join("::"))
    }
}

fn extract_pub_recipe_names(stream: TokenStream) -> Vec<String> {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    let mut names = Vec::new();
    for w in trees.windows(3) {
        if let (TokenTree::Ident(vis), TokenTree::Ident(kw), TokenTree::Ident(name)) =
            (&w[0], &w[1], &w[2])
            && vis == "pub"
            && kw == "struct"
        {
            names.push(name.to_string());
        }
    }
    names
}

pub(super) fn item_attrs(item: &syn::Item) -> &[syn::Attribute] {
    match item {
        syn::Item::Const(i) => &i.attrs,
        syn::Item::Enum(i) => &i.attrs,
        syn::Item::ExternCrate(i) => &i.attrs,
        syn::Item::Fn(i) => &i.attrs,
        syn::Item::ForeignMod(i) => &i.attrs,
        syn::Item::Impl(i) => &i.attrs,
        syn::Item::Macro(i) => &i.attrs,
        syn::Item::Mod(i) => &i.attrs,
        syn::Item::Static(i) => &i.attrs,
        syn::Item::Struct(i) => &i.attrs,
        syn::Item::Trait(i) => &i.attrs,
        syn::Item::TraitAlias(i) => &i.attrs,
        syn::Item::Type(i) => &i.attrs,
        syn::Item::Union(i) => &i.attrs,
        syn::Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

fn item_ident_and_vis(item: &syn::Item) -> Option<(String, &syn::Visibility)> {
    match item {
        syn::Item::Const(i) => Some((i.ident.to_string(), &i.vis)),
        syn::Item::Enum(i) => Some((i.ident.to_string(), &i.vis)),
        syn::Item::Fn(i) => Some((i.sig.ident.to_string(), &i.vis)),
        syn::Item::Static(i) => Some((i.ident.to_string(), &i.vis)),
        syn::Item::Struct(i) => Some((i.ident.to_string(), &i.vis)),
        syn::Item::Trait(i) => Some((i.ident.to_string(), &i.vis)),
        syn::Item::TraitAlias(i) => Some((i.ident.to_string(), &i.vis)),
        syn::Item::Type(i) => Some((i.ident.to_string(), &i.vis)),
        syn::Item::Union(i) => Some((i.ident.to_string(), &i.vis)),
        _ => None,
    }
}

fn flatten_use(
    cur_mod: &[String],
    prefix: &mut Vec<String>,
    tree: &syn::UseTree,
    out: &mut Vec<(String, Vec<String>)>,
    globs: &mut Vec<Vec<String>>,
    ext_glob: &mut bool,
) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            flatten_use(cur_mod, prefix, &p.tree, out, globs, ext_glob);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            let ident = n.ident.to_string();
            let target = resolve_use_target(cur_mod, prefix, &ident);
            out.push((ident, target));
        }
        syn::UseTree::Rename(r) => {
            let target = resolve_use_target(cur_mod, prefix, &r.ident.to_string());
            out.push((r.rename.to_string(), target));
        }
        syn::UseTree::Group(g) => {
            for item in &g.items {
                flatten_use(cur_mod, prefix, item, out, globs, ext_glob);
            }
        }
        syn::UseTree::Glob(_) => {
            let target = resolve_use_target(cur_mod, prefix, "self");
            if target.is_empty()
                && prefix
                    .first()
                    .is_some_and(|f| f != "crate" && f != "self" && f != "super")
            {
                *ext_glob = true;
            } else {
                globs.push(target);
            }
        }
    }
}

pub(super) fn resolve_use_target(cur_mod: &[String], prefix: &[String], leaf: &str) -> Vec<String> {
    let mut resolved: Vec<String> = match prefix.first().map(String::as_str) {
        Some("crate") => prefix[1..].to_vec(),
        Some("self") => cur_mod
            .iter()
            .cloned()
            .chain(prefix[1..].iter().cloned())
            .collect(),
        Some("super") => {
            let mut base = cur_mod.to_vec();
            let mut idx = 0usize;
            while prefix.get(idx).map(String::as_str) == Some("super") {
                base.pop();
                idx += 1;
            }
            base.extend(prefix[idx..].iter().cloned());
            base
        }
        Some(first) if first == "std" || first == "core" || first.starts_with("nativeview_") => {
            return Vec::new();
        }
        Some(_) => cur_mod
            .iter()
            .cloned()
            .chain(prefix.iter().cloned())
            .collect(),
        None => cur_mod.to_vec(),
    };
    if leaf != "self" {
        resolved.push(leaf.to_owned());
    }
    resolved
}
