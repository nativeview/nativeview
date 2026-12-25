//! `[INV:ui-components-public-imports]`: every `#[component]` file under
//! `packages/framework/ui/src/components/` only references public items outside its own file
//! (`nativeview_ui::parts::*`, `nativeview_primitives::*`, public `recipes`/`theme`, etc.) so any
//! component can be copied verbatim into an application crate without hitting private modules.
//!
//! Checks AST `use` trees, type/expr paths, AND macro token streams (`view!`, etc.), catches
//! `pub(crate)` modules/items/associated methods/`pub(crate) use` aliases and globs into private
//! modules, and fails on unresolved crate-internal paths.
//!
//! Complex multi-file engines (`Sheet`, `Slider`, `DataGrid`, `Table`, `TreeView`, etc.) stay
//! listed explicitly in the shrink-only [`UI_COMPONENTS_PRIVATE_IMPORT_ALLOWLIST`].

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

use crate::ratchet::Baseline;
use crate::source::files::item_attrs;
use crate::{is_cfg_test_attr, RepoIndex, Violation};

use super::baseline::{UI_COMPONENTS_PRIVATE_IMPORT_ALLOWLIST, UI_PUBLIC_IMPORTS_BASELINE_FILE};
use super::crate_graph::{resolve_use_target, CrateGraph, UI_SRC_DIR};

const INVARIANT: &str = "[INV:ui-components-public-imports]";
const TABLE: Baseline = Baseline {
    file: UI_PUBLIC_IMPORTS_BASELINE_FILE,
    constant: "UI_COMPONENTS_PRIVATE_IMPORT_ALLOWLIST",
    invariant: INVARIANT,
};

pub const UI_COMPONENTS_DIR: &str = "packages/framework/ui/src/components";

/// Scan counts and violations for [`check_ui_components_public_imports`].
#[derive(Debug, Default)]
pub struct PublicImportsReport {
    pub component_files: usize,
    pub violations: Vec<Violation>,
}

fn has_component_fn(ast: &syn::File) -> bool {
    ast.items.iter().any(|item| {
        if is_cfg_test_attr(item_attrs(item).unwrap_or(&[])) {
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

struct ImportCollector<'a> {
    owner_mod: &'a [String],
    paths: Vec<(Vec<String>, usize)>,
    local_imports: BTreeMap<String, Vec<String>>,
}

impl ImportCollector<'_> {
    fn collect_use_tree(&mut self, prefix: &mut Vec<String>, tree: &syn::UseTree) {
        match tree {
            syn::UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                self.collect_use_tree(prefix, &p.tree);
                prefix.pop();
            }
            syn::UseTree::Name(n) => {
                let ident = n.ident.to_string();
                let mut full = prefix.clone();
                full.push(ident.clone());
                let resolved = resolve_use_target(self.owner_mod, prefix, &ident);
                if !resolved.is_empty() {
                    self.local_imports.insert(ident, resolved);
                }
                self.paths.push((full, n.ident.span().start().line));
            }
            syn::UseTree::Rename(r) => {
                let mut full = prefix.clone();
                full.push(r.ident.to_string());
                let resolved = resolve_use_target(self.owner_mod, prefix, &r.ident.to_string());
                if !resolved.is_empty() {
                    self.local_imports.insert(r.rename.to_string(), resolved);
                }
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

    /// Walks arbitrary macro token streams (`view!`, etc.) to extract every multi-segment
    /// `ident::ident(::ident)*` path so paths inside macros cannot bypass the guard (M5).
    fn collect_macro_token_paths(&mut self, stream: TokenStream) {
        let trees: Vec<TokenTree> = stream.into_iter().collect();
        let mut i = 0usize;
        while i < trees.len() {
            match &trees[i] {
                TokenTree::Group(g) => {
                    self.collect_macro_token_paths(g.stream());
                    i += 1;
                }
                TokenTree::Ident(first) => {
                    let line = first.span().start().line;
                    let mut segs = vec![first.to_string()];
                    let mut j = i + 1;
                    while j + 2 < trees.len()
                        && matches!(&trees[j], TokenTree::Punct(p) if p.as_char() == ':')
                        && matches!(&trees[j + 1], TokenTree::Punct(p) if p.as_char() == ':')
                    {
                        if let TokenTree::Ident(next) = &trees[j + 2] {
                            segs.push(next.to_string());
                            j += 3;
                        } else {
                            break;
                        }
                    }
                    if segs.len() >= 2 {
                        self.paths.push((segs, line));
                        i = j;
                    } else {
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }
    }
}

impl<'ast> Visit<'ast> for ImportCollector<'_> {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if is_cfg_test_attr(item_attrs(item).unwrap_or(&[])) {
            return;
        }
        match item {
            syn::Item::Use(u) => {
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

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.collect_macro_token_paths(mac.tokens.clone());
        visit::visit_macro(self, mac);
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

        let mut collector = ImportCollector {
            owner_mod,
            paths: Vec::new(),
            local_imports: BTreeMap::new(),
        };
        collector.visit_file(ast);

        let mut file_findings: Vec<(usize, String)> = Vec::new();
        for (segs, line) in &collector.paths {
            let line = *line;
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
                    } else if let Some(reason) =
                        graph.check_local_assoc_call(owner_mod, &collector.local_imports, segs)
                    {
                        file_findings.push((line, reason));
                    }
                }
                _ => {}
            }
        }

        if !file_findings.is_empty() {
            live_debt.insert(rel.clone());
            if !allow.contains(rel.as_str()) {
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
                "pub(crate) use super::internal::secret as hidden_alias;\npub fn open() {}\npub(crate) fn hidden() {}\npub struct Widget;\nimpl Widget { pub fn ok() {} pub(crate) fn secret_method() {} }\n".into(),
            ),
        ]
    }

    #[test]
    fn clean_component_using_parts_passes() {
        let mut files = fixture_base();
        files.push((
            format!("{UI_COMPONENTS_DIR}/button.rs"),
            "use crate::parts::helper;\nuse crate::components::pub_mod::{open, Widget};\n#[component]\npub fn Button() { helper(); open(); Widget::ok(); }\n#[cfg(test)]\nmod tests { use super::*; use crate::components::internal::secret; }\n".into(),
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
    fn macro_tokens_private_methods_aliases_and_unresolved_paths_are_caught() {
        let mut files = fixture_base();
        files.push((
            format!("{UI_COMPONENTS_DIR}/button.rs"),
            r#"
use crate::components::pub_mod::hidden_alias;
use crate::components::pub_mod::Widget;
use crate::components::pub_mod::nonexistent_thing;
#[component]
pub fn Button() {
    Widget::secret_method();
    view! { crate::components::internal::secret() };
}
"#
            .into(),
        ));
        let report = check_ui_components_public_imports_in(&files, &[]);
        assert_eq!(report.violations.len(), 4, "{:?}", report.violations);
        assert!(report.violations[0].reason.contains("non-public `use` alias"));
        assert!(report.violations[1].reason.contains("unresolved crate-internal path"));
        assert!(report.violations[2].reason.contains("non-public associated item"));
        assert!(report.violations[3].reason.contains("non-public module"));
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
