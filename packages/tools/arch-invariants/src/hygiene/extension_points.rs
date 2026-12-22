//! `[INV:extension-point-has-consumers]` (`docs/design/archive/backend-slimming.md` §3): every named
//! extension point ships with at least two real consumers, or it does not land (no speculative
//! "god hooks").
//!
//! An extension point is every `pub trait` declared under [`EXTENSION_POINT_DIRS`] plus the
//! backend-specific [`NAMED_EXTENSION_POINTS`]. A consumer is a crate other than the declaring
//! one with a production (non-test, non-bench) `impl <Trait> for ..` whose trait path resolves
//! to the declaring crate (through the file's `use` imports, renames and globs, or a full
//! path); a same-named trait of another crate never counts, and two impls in one crate count
//! once. Registered hooks and statically ordered built-ins (`nativeview_layout::CloseRequestAction`,
//! `DefaultAction` #0, which every scene host's dispatch funnel calls directly) count alike: the
//! rule is a production implementation, not a registration call.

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
pub const NAMED_EXTENSION_POINTS: &[&str] = &[
    "SkiaTableSystem",
    "SvgTableSystem",
    "TuiTableSystem",
    "WebTableSystem",
    "PaintLayer",
];

/// Consumers an extension point needs.
pub const MIN_CONSUMERS: usize = 2;

/// One declared extension point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionPoint {
    pub name: String,
    /// Rust name of the declaring crate (`nativeview_engine`).
    pub krate: String,
    pub file: String,
    pub line: usize,
}

/// One trait a file implements: its resolved crate (Rust name) and its name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ImplementedTrait {
    pub krate: String,
    pub name: String,
}

/// `pub trait` declarations of `ast` (a file of crate `krate`) outside `#[cfg(test)]` code.
pub fn pub_traits(rel: &str, krate: &str, ast: &syn::File, mut accept: impl FnMut(&str) -> bool) -> Vec<ExtensionPoint> {
    struct Traits<'a, F> {
        rel: &'a str,
        krate: &'a str,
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
                    krate: self.krate.to_owned(),
                    file: self.rel.to_owned(),
                    line: t.ident.span().start().line,
                });
            }
        }
    }
    let mut traits = Traits { rel, krate, accept: &mut accept, out: Vec::new() };
    traits.visit_file(ast);
    traits.out
}

/// A file's `use` imports: local name → full path, and glob roots.
#[derive(Default)]
struct Imports {
    names: BTreeMap<String, Vec<String>>,
    globs: Vec<Vec<String>>,
}

impl Imports {
    fn add(&mut self, prefix: &mut Vec<String>, tree: &syn::UseTree) {
        match tree {
            syn::UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                self.add(prefix, &p.tree);
                prefix.pop();
            }
            syn::UseTree::Name(n) => self.bind(prefix, &n.ident, &n.ident),
            syn::UseTree::Rename(r) => self.bind(prefix, &r.ident, &r.rename),
            syn::UseTree::Glob(_) => self.globs.push(prefix.clone()),
            syn::UseTree::Group(g) => g.items.iter().for_each(|t| self.add(prefix, t)),
        }
    }

    fn bind(&mut self, prefix: &[String], ident: &syn::Ident, local: &syn::Ident) {
        let mut path = prefix.to_vec();
        if ident != "self" {
            path.push(ident.to_string());
        }
        let local = if ident == "self" { prefix.last().cloned().unwrap_or_default() } else { local.to_string() };
        self.names.insert(local, path);
    }

    /// The crates (Rust names) `path` may name: a full path's root crate, an imported name's,
    /// every glob root's for an unresolved single name; `own` for `crate` / `self` / `super` and
    /// items defined in the file itself.
    fn roots(&self, path: &syn::Path, own: &str) -> Vec<String> {
        let segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        let Some(first) = segs.first() else { return Vec::new() };
        let root = |seg: &str| if matches!(seg, "crate" | "self" | "super") { own.to_owned() } else { seg.to_owned() };
        if path.leading_colon.is_some() {
            return vec![root(first)];
        }
        if let Some(full) = self.names.get(first) {
            return full.first().map(|seg| root(seg)).into_iter().collect();
        }
        if segs.len() > 1 {
            return vec![root(first)];
        }
        let mut roots: Vec<String> = self.globs.iter().filter_map(|g| g.first().map(|seg| root(seg))).collect();
        roots.push(own.to_owned());
        roots
    }
}

/// The traits `ast` (a file of crate `own`) implements outside `#[cfg(test)]` code, each
/// resolved to the crates its path may name.
pub fn implemented_traits(ast: &syn::File, own: &str) -> BTreeSet<ImplementedTrait> {
    struct Scan<'a> {
        own: &'a str,
        imports: Imports,
        impls: Vec<syn::Path>,
    }
    impl<'ast> Visit<'ast> for Scan<'_> {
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

        fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
            self.imports.add(&mut Vec::new(), &u.tree);
        }

        fn visit_item_impl(&mut self, imp: &'ast syn::ItemImpl) {
            if is_cfg_test_attr(&imp.attrs) {
                return;
            }
            if let Some((_, path, _)) = imp.trait_.as_ref() {
                self.impls.push(path.clone());
            }
            visit::visit_item_impl(self, imp);
        }
    }
    let mut scan = Scan { own, imports: Imports::default(), impls: Vec::new() };
    if !is_cfg_test_attr(&ast.attrs) {
        scan.visit_file(ast);
    }
    let mut out = BTreeSet::new();
    for path in &scan.impls {
        let Some(last) = path.segments.last().map(|s| s.ident.to_string()) else { continue };
        // A single imported name may be a rename: the trait's own name is its path's last.
        let imported = (path.segments.len() == 1).then(|| scan.imports.names.get(&last)).flatten();
        let name = imported.and_then(|full| full.last().cloned()).unwrap_or(last);
        for krate in scan.imports.roots(path, scan.own) {
            out.insert(ImplementedTrait { krate, name: name.clone() });
        }
    }
    out
}

/// The crate directory a workspace-relative source path belongs to (the directory above its
/// `src/`).
pub fn crate_of(rel: &str) -> &str {
    rel.split_once("/src/").map_or(rel, |(krate, _)| krate)
}

/// Extension points with fewer than [`MIN_CONSUMERS`] consumer crates. `impls` maps a source
/// file to the traits it implements ([`implemented_traits`]).
pub fn check_extension_point_consumers(
    points: &[ExtensionPoint],
    impls: &BTreeMap<String, BTreeSet<ImplementedTrait>>,
) -> Vec<Violation> {
    points
        .iter()
        .filter_map(|point| {
            let declared_in = crate_of(&point.file);
            let wanted = ImplementedTrait { krate: point.krate.clone(), name: point.name.clone() };
            let consumers: BTreeSet<&str> = impls
                .iter()
                .filter(|(rel, traits)| crate_of(rel) != declared_in && traits.contains(&wanted))
                .map(|(rel, _)| crate_of(rel))
                .collect();
            (consumers.len() < MIN_CONSUMERS).then(|| {
                Violation::new(
                    &point.file,
                    point.line,
                    format!("pub trait {}", point.name),
                    format!(
                        "Extension point `{}::{}` has {} consumer crate(s) {consumers:?}; it needs at least \
                         {MIN_CONSUMERS} real (non-test) implementations in other crates \
                         ([INV:extension-point-has-consumers]): land it with its consumers or delete it",
                        point.krate,
                        point.name,
                        consumers.len()
                    ),
                )
            })
        })
        .collect()
}

/// Rust names of the workspace crates by directory (the library target's name, else the
/// package's, `-` → `_`).
fn rust_crate_names(idx: &RepoIndex) -> BTreeMap<String, String> {
    use guppy::graph::BuildTargetId;
    idx.graph
        .workspace()
        .iter()
        .filter_map(|pkg| {
            let dir = idx.graph_rel(pkg.manifest_path().parent()?.as_std_path());
            let lib = pkg.build_target(&BuildTargetId::Library).map(|t| t.name().to_owned());
            Some((dir, lib.unwrap_or_else(|| pkg.name().to_owned()).replace('-', "_")))
        })
        .collect()
}

/// Scans the workspace: declared extension points and every production file's trait impls.
pub fn scan_extension_points(idx: &RepoIndex) -> (Vec<ExtensionPoint>, BTreeMap<String, BTreeSet<ImplementedTrait>>) {
    let rs_files: Vec<&String> = idx
        .tracked
        .iter()
        .filter(|rel| rel.ends_with(".rs") && idx.is_production_source(rel))
        .collect();
    let names = rust_crate_names(idx);
    let crate_name = |rel: &str| -> String {
        let dir = crate_of(rel);
        names.get(dir).cloned().unwrap_or_else(|| dir.rsplit('/').next().unwrap_or(dir).replace('-', "_"))
    };
    let mut points = Vec::new();
    for dir in EXTENSION_POINT_DIRS {
        for rel in idx.rs_files_under(dir) {
            if let Some(parsed) = idx.parse_rust(&rel) {
                points.extend(pub_traits(&rel, &crate_name(&rel), &parsed.ast, |_| true));
            }
        }
    }
    for name in NAMED_EXTENSION_POINTS {
        let needle = format!("pub trait {name}");
        for rel in &rs_files {
            if let Some(parsed) = idx.parse_rust_if_contains(rel, &needle) {
                points.extend(pub_traits(rel, &crate_name(rel), &parsed.ast, |n| n == *name));
            }
        }
    }
    type ImplsMemo = crate::source::memo::ContentMemo<(u64, usize), std::sync::Arc<[ImplementedTrait]>>;
    static IMPLS_MEMO: std::sync::LazyLock<ImplsMemo> = std::sync::LazyLock::new(ImplsMemo::new);
    let mut impls = BTreeMap::new();
    for rel in rs_files {
        let Some(raw) = idx.read_text_arc(rel) else { continue };
        if !raw.contains("impl") || !points.iter().any(|p| raw.contains(p.name.as_str())) {
            continue;
        }
        let krate = crate_name(rel);
        let kb = krate.as_bytes();
        let key = (nativeview_hash::xxh64(kb, 0), kb.len());
        let found = IMPLS_MEMO.get_or_insert(key, &raw, || {
            let Ok(ast) = syn::parse_file(&raw) else {
                return std::sync::Arc::from([]);
            };
            implemented_traits(&ast, &krate).into_iter().collect::<Vec<_>>().into()
        });
        impls.insert(rel.clone(), found.iter().cloned().collect());
    }
    (points, impls)
}

/// [`check_extension_point_consumers`] over the live repository.
pub fn check_repo_extension_points(idx: &RepoIndex) -> Vec<Violation> {
    let (points, impls) = scan_extension_points(idx);
    check_extension_point_consumers(&points, &impls)
}
