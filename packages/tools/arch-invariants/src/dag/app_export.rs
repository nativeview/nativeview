//! `[INV:app-export-leaf-only]`: `export_nv_app!(App)` (the default `nv_get_interface` form)
//! appears only in leaf packages. `nv_get_interface` is one global symbol, so a package that
//! exports it must never be linked together with another app: it may have no `[[bin]]` targets
//! that link a linkable (`lib`/`rlib`/`dylib`) lib, and no workspace dependents (normal, build, or
//! dev). An app that others link keeps its code in an rlib and exports from a thin `cdylib/` crate.
//! Each file belongs to its nearest enclosing `Cargo.toml` (nested standalone example workspaces
//! are their own leaves).

use std::collections::BTreeSet;

use guppy::graph::{BuildTargetId, BuildTargetKind, PackageMetadata};
use syn::visit::Visit;

use crate::dag::workspace_rel_dir;
use crate::{RepoIndex, Violation};

const MACRO: &str = "export_nv_app";

/// 1-based lines of `export_nv_app!` invocations in `src` that export the default
/// `nv_get_interface` symbol (no `symbol = …` argument).
pub fn default_nv_get_interface_exports(src: &str) -> Vec<usize> {
    struct Finder(Vec<usize>);
    impl<'ast> Visit<'ast> for Finder {
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            let is_export = mac.path.segments.last().is_some_and(|s| s.ident == MACRO);
            let named_symbol = mac.tokens.clone().into_iter().any(|t| matches!(&t, proc_macro2::TokenTree::Ident(i) if i == "symbol"));
            if is_export && !named_symbol {
                self.0.push(mac.path.segments.first().map_or(1, |s| s.ident.span().start().line));
            }
            syn::visit::visit_macro(self, mac);
        }
    }
    let Ok(file) = syn::parse_file(src) else { return Vec::new() };
    let mut finder = Finder(Vec::new());
    finder.visit_file(&file);
    finder.0
}

pub fn check_app_export_leaf_only(idx: &RepoIndex) -> Vec<Violation> {
    let graph = &idx.graph;
    let depended_on: BTreeSet<_> = graph
        .workspace()
        .iter()
        .flat_map(|pkg| pkg.direct_links().map(|link| link.to().id().clone()).collect::<Vec<_>>())
        .collect();

    let mut violations = Vec::new();
    let mut exports = 0usize;
    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg).filter(|d| !d.is_empty()) else { continue };
        for rel in idx.rs_files_under(&dir) {
            if !idx.is_production_source(&rel) || owning_manifest_dir(idx, &rel) != dir {
                continue;
            }
            let Some(src) = idx.read_text(&rel).filter(|s| s.contains(MACRO)) else { continue };
            for line in default_nv_get_interface_exports(&src) {
                exports += 1;
                let mut reasons = Vec::new();
                if has_bin_linking_lib(&pkg) {
                    reasons.push("has [[bin]] targets that link its lib");
                }
                if depended_on.contains(pkg.id()) {
                    reasons.push("is a dependency of another workspace package");
                }
                if !reasons.is_empty() {
                    violations.push(Violation::new(
                        rel.clone(),
                        line,
                        format!("export_nv_app! in `{}`", pkg.name()),
                        format!(
                            "`{}` exports `nv_get_interface` but {}; move the export into a thin `crate-type = [\"cdylib\"]` crate (see examples/studio-workspace/cdylib)",
                            pkg.name(),
                            reasons.join(" and ")
                        ),
                    ));
                }
            }
        }
    }
    if exports == 0 {
        violations.push(Violation::new("Cargo.toml", 1, MACRO, "scanned zero `nv_get_interface` exports: the guard is vacuous"));
    }
    violations
}

/// Directory of the nearest `Cargo.toml` above `rel`.
fn owning_manifest_dir(idx: &RepoIndex, rel: &str) -> String {
    let mut dir = rel;
    while let Some((parent, _)) = dir.rsplit_once('/') {
        if idx.is_file(&format!("{parent}/Cargo.toml")) {
            return parent.to_owned();
        }
        dir = parent;
    }
    String::new()
}

/// `[[bin]]` targets link the package's lib only when it builds a Rust-linkable crate type.
fn has_bin_linking_lib(pkg: &PackageMetadata<'_>) -> bool {
    let linkable_lib = pkg.build_targets().any(|t| match t.kind() {
        BuildTargetKind::LibraryOrExample(types) if matches!(t.id(), BuildTargetId::Library) => {
            types.iter().any(|ty| matches!(ty.as_str(), "lib" | "rlib" | "dylib"))
        }
        _ => false,
    });
    linkable_lib && pkg.build_targets().any(|t| matches!(t.id(), BuildTargetId::Binary(_)))
}
