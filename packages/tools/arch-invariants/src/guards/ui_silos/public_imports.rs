//! `[INV:ui-components-public-imports]`: every `#[component]` file under
//! `packages/framework/ui/src/components/` only references public items outside its own file
//! (`nativeview_ui::parts::*`, `nativeview_primitives::*`, public `recipes`/`theme`, etc.) so any
//! component can be copied verbatim into an application crate without hitting private modules.
//!
//! Complex multi-file engines (`Sheet`, `Slider`, `DataGrid`, `Table`, `TreeView`, etc.) stay
//! listed explicitly in the shrink-only [`UI_COMPONENTS_PRIVATE_IMPORT_ALLOWLIST`].

use std::collections::{BTreeMap, BTreeSet};

use syn::spanned::Spanned;
use syn::visit::{self, Visit};

use crate::ratchet::Baseline;
use crate::{is_cfg_test_attr, RepoIndex, Violation};

use super::baseline::{UI_COMPONENTS_PRIVATE_IMPORT_ALLOWLIST, UI_PUBLIC_IMPORTS_BASELINE_FILE};

const INVARIANT: &str = "[INV:ui-components-public-imports]";
const TABLE: Baseline = Baseline {
    file: UI_PUBLIC_IMPORTS_BASELINE_FILE,
    constant: "UI_COMPONENTS_PRIVATE_IMPORT_ALLOWLIST",
    invariant: INVARIANT,
};

pub const UI_SRC_DIR: &str = "packages/framework/ui/src";
pub const UI_COMPONENTS_DIR: &str = "packages/framework/ui/src/components";

/// Scan counts and violations for [`check_ui_components_public_imports`].
#[derive(Debug, Default)]
pub struct PublicImportsReport {
    pub component_files: usize,
    pub violations: Vec<Violation>,
}

#[derive(Debug, Default)]
struct ModInfo {
    is_pub: bool,
    private_items: BTreeSet<String>,
    pub_reexports: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Default)]
struct CrateGraph {
    mods: BTreeMap<Vec<String>, ModInfo>,
    file_to_mod: BTreeMap<String, Vec<String>>,
}

impl CrateGraph {
    fn build(files: &BTreeMap<String, (String, syn::File)>) -> Self {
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
                    if !sub_pub {
                        self.mods
                            .entry(mod_path.to_vec())
                            .or_default()
                            .private_items
                            .insert(name.clone());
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
                syn::Item::Use(u) if matches!(u.vis, syn::Visibility::Public(_)) => {
                    let mut aliases = Vec::new();
                    flatten_pub_use(mod_path, &mut Vec::new(), &u.tree, &mut aliases);
                    let entry = self.mods.entry(mod_path.to_vec()).or_default();
                    for (local, target) in aliases {
                        entry.pub_reexports.insert(local, target);
                    }
                }
                _ => {
                    if let Some((ident, vis)) = item_ident_and_vis(item)
                        && !matches!(vis, syn::Visibility::Public(_))
                    {
                        self.mods
                            .entry(mod_path.to_vec())
                            .or_default()
                            .private_items
                            .insert(ident);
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

    /// Checks a `crate::...` path and returns a concise reason if it touches any non-`pub` module
    /// or non-`pub` item outside `owner_mod`.
    fn check_crate_path(&self, owner_mod: &[String], segs: &[String]) -> Option<String> {
        let mut cur: Vec<String> = Vec::new();
        let mut i = 0usize;
        let mut hops = 0usize;
        while i < segs.len() && hops < 16 {
            hops += 1;
            let seg = &segs[i];
            if seg == "*" {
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
                if let Some(target) = cur_info.pub_reexports.get(seg) {
                    cur = target.clone();
                    i += 1;
                    continue;
                }
                if cur != owner_mod && cur_info.private_items.contains(seg) {
                    let prefix = if cur.is_empty() {
                        String::new()
                    } else {
                        format!("{}::", cur.join("::"))
                    };
                    return Some(format!(
                        "references non-public item `crate::{prefix}{seg}` outside its own file"
                    ));
                }
            }
            return None;
        }
        None
    }
}

fn item_attrs(item: &syn::Item) -> &[syn::Attribute] {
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

fn flatten_pub_use(
    cur_mod: &[String],
    prefix: &mut Vec<String>,
    tree: &syn::UseTree,
    out: &mut Vec<(String, Vec<String>)>,
) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            flatten_pub_use(cur_mod, prefix, &p.tree, out);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            let ident = n.ident.to_string();
            let target = resolve_use_target(cur_mod, prefix, &ident);
            if !target.is_empty() {
                out.push((ident, target));
            }
        }
        syn::UseTree::Rename(r) => {
            let target = resolve_use_target(cur_mod, prefix, &r.ident.to_string());
            if !target.is_empty() {
                out.push((r.rename.to_string(), target));
            }
        }
        syn::UseTree::Group(g) => {
            for item in &g.items {
                flatten_pub_use(cur_mod, prefix, item, out);
            }
        }
        syn::UseTree::Glob(_) => {}
    }
}

fn resolve_use_target(cur_mod: &[String], prefix: &[String], leaf: &str) -> Vec<String> {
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

fn has_component_fn(ast: &syn::File) -> bool {
    ast.items.iter().any(|item| {
        if is_cfg_test_attr(item_attrs(item)) {
            return false;
        }
        match item {
            syn::Item::Fn(f) => f.attrs.iter().any(|a| {
                a.path().is_ident("component")
                    || a.path()
                        .segments
                        .last()
                        .is_some_and(|s| s.ident == "component")
            }),
            _ => false,
        }
    })
}

struct ImportCollector {
    paths: Vec<(Vec<String>, usize)>,
}

impl ImportCollector {
    fn collect_use_tree(&mut self, prefix: &mut Vec<String>, tree: &syn::UseTree) {
        match tree {
            syn::UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                self.collect_use_tree(prefix, &p.tree);
                prefix.pop();
            }
            syn::UseTree::Name(n) => {
                let mut full = prefix.clone();
                full.push(n.ident.to_string());
                self.paths.push((full, n.ident.span().start().line));
            }
            syn::UseTree::Rename(r) => {
                let mut full = prefix.clone();
                full.push(r.ident.to_string());
                self.paths.push((full, r.ident.span().start().line));
            }
            syn::UseTree::Glob(g) => {
                let mut full = prefix.clone();
                full.push("*".to_owned());
                self.paths.push((full, g.star_token.span.start().line));
            }
            syn::UseTree::Group(g) => {
                for item in &g.items {
                    self.collect_use_tree(prefix, item);
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for ImportCollector {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if is_cfg_test_attr(item_attrs(item)) {
            return;
        }
        match item {
            syn::Item::Use(u) => {
                // Skip `pub use self::...` pure barrel re-exports inside `mod.rs`.
                self.collect_use_tree(&mut Vec::new(), &u.tree);
            }
            _ => visit::visit_item(self, item),
        }
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if path.segments.len() >= 2 {
            let segs: Vec<String> = path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            self.paths.push((segs, path.span().start().line));
        }
        visit::visit_path(self, path);
    }
}

/// Pure testable core of `[INV:ui-components-public-imports]` over `(rel_path, source)` pairs.
pub fn check_ui_components_public_imports_in(
    files: &[(String, String)],
    allowlist: &[&str],
) -> PublicImportsReport {
    let mut parsed: BTreeMap<String, (String, syn::File)> = BTreeMap::new();
    for (rel, text) in files {
        if !rel.starts_with(UI_SRC_DIR) || !rel.ends_with(".rs") {
            continue;
        }
        if let Ok(ast) = syn::parse_file(text) {
            parsed.insert(rel.clone(), (text.clone(), ast));
        }
    }
    let graph = CrateGraph::build(&parsed);
    let allow: BTreeSet<&str> = allowlist.iter().copied().collect();

    let mut report = PublicImportsReport::default();
    let mut live_debt: BTreeSet<String> = BTreeSet::new();

    for (rel, (raw, ast)) in &parsed {
        if !rel.starts_with(UI_COMPONENTS_DIR) {
            continue;
        }
        if !has_component_fn(ast) {
            continue;
        }
        report.component_files += 1;
        let owner_mod = graph
            .file_to_mod
            .get(rel)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        let mut collector = ImportCollector { paths: Vec::new() };
        collector.visit_file(ast);

        let mut file_findings: Vec<(usize, String)> = Vec::new();
        for (segs, line) in collector.paths {
            match segs.first().map(String::as_str) {
                Some("crate") if segs.len() >= 2 => {
                    if let Some(reason) = graph.check_crate_path(owner_mod, &segs[1..]) {
                        file_findings.push((line, reason));
                    }
                }
                Some("super") => {
                    file_findings.push((
                        line,
                        format!(
                            "uses relative `super::` import `{}` referencing a sibling outside this file",
                            segs.join("::")
                        ),
                    ));
                }
                Some("self") if segs.len() >= 2 => {
                    let mut child = owner_mod.to_vec();
                    child.push(segs[1].clone());
                    if let Some(info) = graph.mods.get(&child)
                        && !info.is_pub
                    {
                        file_findings.push((
                            line,
                            format!(
                                "references private submodule `{}` outside this file",
                                segs.join("::")
                            ),
                        ));
                    }
                }
                Some(first) if segs.len() >= 2 => {
                    let mut child = owner_mod.to_vec();
                    child.push(first.to_owned());
                    if let Some(info) = graph.mods.get(&child)
                        && !info.is_pub
                    {
                        file_findings.push((
                            line,
                            format!(
                                "references private submodule `{}` outside this file",
                                segs.join("::")
                            ),
                        ));
                    }
                }
                _ => {}
            }
        }

        if !file_findings.is_empty() {
            live_debt.insert(rel.clone());
            if !allow.contains(rel.as_str()) {
                // Report the first violation per unique line in this file.
                let mut seen_lines = BTreeSet::new();
                for (line, reason) in file_findings {
                    if seen_lines.insert(line) {
                        report.violations.push(Violation::at(
                            rel,
                            raw,
                            line,
                            format!("{reason} ({INVARIANT})"),
                        ));
                    }
                }
            }
        }
    }

    report
        .violations
        .extend(TABLE.check(allowlist, |row| live_debt.contains(*row)));
    report
}

/// Enforces `[INV:ui-components-public-imports]` over the repository index.
pub fn check_ui_components_public_imports(idx: &RepoIndex) -> PublicImportsReport {
    let files: Vec<(String, String)> = idx
        .rs_files_under(UI_SRC_DIR)
        .into_iter()
        .filter(|rel| {
            !rel.ends_with("/tests.rs")
                && !rel.ends_with("_tests.rs")
                && !rel.contains("/tests/")
        })
        .filter_map(|rel| idx.read_text(&rel).map(|text| (rel, text)))
        .collect();
    check_ui_components_public_imports_in(&files, UI_COMPONENTS_PRIVATE_IMPORT_ALLOWLIST)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_base() -> Vec<(String, String)> {
        vec![
            (
                format!("{UI_SRC_DIR}/lib.rs"),
                "pub mod components;\npub mod parts;\n".into(),
            ),
            (
                format!("{UI_SRC_DIR}/parts.rs"),
                "pub fn helper() {}\n".into(),
            ),
            (
                format!("{UI_COMPONENTS_DIR}/mod.rs"),
                "pub(crate) mod internal;\npub mod pub_mod;\npub mod button;\n".into(),
            ),
            (
                format!("{UI_COMPONENTS_DIR}/internal.rs"),
                "pub fn secret() {}\n".into(),
            ),
            (
                format!("{UI_COMPONENTS_DIR}/pub_mod.rs"),
                "pub fn open() {}\npub(crate) fn hidden() {}\n".into(),
            ),
        ]
    }

    #[test]
    fn clean_component_using_parts_passes() {
        let mut files = fixture_base();
        files.push((
            format!("{UI_COMPONENTS_DIR}/button.rs"),
            "use crate::parts::helper;\nuse crate::components::pub_mod::open;\n#[component]\npub fn Button() { helper(); open(); }\n#[cfg(test)]\nmod tests { use super::*; use crate::components::internal::secret; }\n".into(),
        ));
        let report = check_ui_components_public_imports_in(&files, &[]);
        assert_eq!(report.component_files, 1);
        assert!(report.violations.is_empty(), "{:?}", report.violations);
    }

    #[test]
    fn private_module_and_item_and_super_imports_are_flagged() {
        let mut files = fixture_base();
        files.push((
            format!("{UI_COMPONENTS_DIR}/button.rs"),
            "use crate::components::internal::secret;\nuse crate::components::pub_mod::hidden;\nuse super::pub_mod::open;\n#[component]\npub fn Button() { secret(); hidden(); open(); }\n".into(),
        ));
        let report = check_ui_components_public_imports_in(&files, &[]);
        assert_eq!(report.violations.len(), 3, "{:?}", report.violations);
        assert!(report.violations[0].reason.contains("non-public module"));
        assert!(report.violations[1].reason.contains("non-public item"));
        assert!(report.violations[2].reason.contains("super::"));
    }

    #[test]
    fn bare_private_child_submodule_import_is_flagged() {
        let mut files = fixture_base();
        files.push((
            format!("{UI_COMPONENTS_DIR}/mod.rs"),
            "pub mod dial;\n".into(),
        ));
        files.push((
            format!("{UI_COMPONENTS_DIR}/dial/mod.rs"),
            "mod paint;\nuse paint::draw;\n#[component]\npub fn Dial() { draw(); }\n".into(),
        ));
        files.push((
            format!("{UI_COMPONENTS_DIR}/dial/paint.rs"),
            "pub(super) fn draw() {}\n".into(),
        ));
        let report = check_ui_components_public_imports_in(&files, &[]);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        assert!(report.violations[0].reason.contains("private submodule"));
    }

    #[test]
    fn stale_allowlist_entry_fails() {
        let mut files = fixture_base();
        let btn = format!("{UI_COMPONENTS_DIR}/button.rs");
        files.push((
            btn.clone(),
            "use crate::parts::helper;\n#[component]\npub fn Button() { helper(); }\n".into(),
        ));
        let report = check_ui_components_public_imports_in(&files, &[btn.as_str()]);
        assert_eq!(report.violations.len(), 1);
        assert!(report.violations[0].reason.contains("stale row"));
    }
}
