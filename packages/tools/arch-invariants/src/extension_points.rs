//! `[INV:extension-point-has-consumers]` (`docs/design/backend-slimming.md` §3): every named
//! extension point ships with at least two real consumers, or it does not land (no speculative
//! "god hooks").
//!
//! An extension point is every `pub trait` declared under [`EXTENSION_POINT_DIRS`] plus the
//! backend-specific [`NAMED_EXTENSION_POINTS`]. A consumer is a crate with a production
//! (non-test, non-bench) `impl <Trait> for ..`; two impls in one crate count once.

use std::collections::{BTreeMap, BTreeSet};

use syn::visit::{self, Visit};

use crate::{is_cfg_test_attr, RepoIndex, Violation};

/// Module trees whose every `pub trait` is an extension point.
pub const EXTENSION_POINT_DIRS: &[&str] = &[
    "packages/core/engine/src/ext",
    "packages/core/runtime/src/ext",
    "packages/core/resources/src",
    "packages/core/abi/src/scene_facts",
];

/// Extension points declared outside [`EXTENSION_POINT_DIRS`] (backend infrastructure).
pub const NAMED_EXTENSION_POINTS: &[&str] = &["SkiaTableSystem", "WebTableSystem", "PaintLayer"];

/// Consumers an extension point needs.
pub const MIN_CONSUMERS: usize = 2;

/// One declared extension point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionPoint {
    pub name: String,
    pub file: String,
    pub line: usize,
}

/// `pub trait` declarations of `ast` outside `#[cfg(test)]` code.
pub fn pub_traits(rel: &str, ast: &syn::File, mut accept: impl FnMut(&str) -> bool) -> Vec<ExtensionPoint> {
    struct Traits<'a, F> {
        rel: &'a str,
        accept: F,
        out: Vec<ExtensionPoint>,
    }
    impl<'ast, F: FnMut(&str) -> bool> Visit<'ast> for Traits<'_, F> {
        fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
            if !is_cfg_test_attr(&m.attrs) {
                visit::visit_item_mod(self, m);
            }
        }

        fn visit_item_trait(&mut self, t: &'ast syn::ItemTrait) {
            let name = t.ident.to_string();
            if matches!(t.vis, syn::Visibility::Public(_)) && !is_cfg_test_attr(&t.attrs) && (self.accept)(&name) {
                self.out.push(ExtensionPoint {
                    name,
                    file: self.rel.to_owned(),
                    line: t.ident.span().start().line,
                });
            }
        }
    }
    let mut traits = Traits { rel, accept: &mut accept, out: Vec::new() };
    traits.visit_file(ast);
    traits.out
}

/// Names of the traits `ast` implements outside `#[cfg(test)]` code (last path segment).
pub fn implemented_traits(ast: &syn::File) -> BTreeSet<String> {
    struct Impls(BTreeSet<String>);
    impl<'ast> Visit<'ast> for Impls {
        fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
            if !is_cfg_test_attr(&m.attrs) {
                visit::visit_item_mod(self, m);
            }
        }

        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            if !is_cfg_test_attr(&f.attrs) {
                visit::visit_item_fn(self, f);
            }
        }

        fn visit_item_impl(&mut self, imp: &'ast syn::ItemImpl) {
            if is_cfg_test_attr(&imp.attrs) {
                return;
            }
            if let Some(seg) = imp.trait_.as_ref().and_then(|(_, path, _)| path.segments.last()) {
                self.0.insert(seg.ident.to_string());
            }
            visit::visit_item_impl(self, imp);
        }
    }
    let mut impls = Impls(BTreeSet::new());
    if !is_cfg_test_attr(&ast.attrs) {
        impls.visit_file(ast);
    }
    impls.0
}

/// The crate a workspace-relative source path belongs to (the directory above its `src/`).
pub fn crate_of(rel: &str) -> &str {
    rel.split_once("/src/").map_or(rel, |(krate, _)| krate)
}

/// Extension points with fewer than [`MIN_CONSUMERS`] consumer crates. `impls` maps a source
/// file to the traits it implements.
pub fn check_extension_point_consumers(
    points: &[ExtensionPoint],
    impls: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<Violation> {
    points
        .iter()
        .filter_map(|point| {
            let consumers: BTreeSet<&str> = impls
                .iter()
                .filter(|(_, traits)| traits.contains(&point.name))
                .map(|(rel, _)| crate_of(rel))
                .collect();
            (consumers.len() < MIN_CONSUMERS).then(|| {
                Violation::new(
                    &point.file,
                    point.line,
                    format!("pub trait {}", point.name),
                    format!(
                        "Extension point `{}` has {} consumer crate(s) {consumers:?}; it needs at least \
                         {MIN_CONSUMERS} real (non-test) implementations ([INV:extension-point-has-consumers]): \
                         land it with its consumers or delete it",
                        point.name,
                        consumers.len()
                    ),
                )
            })
        })
        .collect()
}

/// Scans the workspace: declared extension points and every production file's trait impls.
pub fn scan_extension_points(idx: &RepoIndex) -> (Vec<ExtensionPoint>, BTreeMap<String, BTreeSet<String>>) {
    let rs_files: Vec<&String> = idx
        .tracked
        .iter()
        .filter(|rel| rel.ends_with(".rs") && idx.is_production_source(rel))
        .collect();
    let mut points = Vec::new();
    for dir in EXTENSION_POINT_DIRS {
        for rel in idx.rs_files_under(dir) {
            if let Some(parsed) = idx.parse_rust(&rel) {
                points.extend(pub_traits(&rel, &parsed.ast, |_| true));
            }
        }
    }
    for name in NAMED_EXTENSION_POINTS {
        let needle = format!("pub trait {name}");
        for rel in &rs_files {
            if let Some(parsed) = idx.parse_rust_if_contains(rel, &needle) {
                points.extend(pub_traits(rel, &parsed.ast, |n| n == *name));
            }
        }
    }
    let mut impls = BTreeMap::new();
    for rel in rs_files {
        let Some(raw) = idx.read_text(rel) else { continue };
        if !points.iter().any(|p| raw.contains(p.name.as_str())) {
            continue;
        }
        if let Some(parsed) = idx.parse_rust(rel) {
            impls.insert(rel.clone(), implemented_traits(&parsed.ast));
        }
    }
    (points, impls)
}

/// [`check_extension_point_consumers`] over the live repository.
pub fn check_repo_extension_points(idx: &RepoIndex) -> Vec<Violation> {
    let (points, impls) = scan_extension_points(idx);
    check_extension_point_consumers(&points, &impls)
}
