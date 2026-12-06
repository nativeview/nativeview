//! Rust production vs test code by the module tree rustc compiles, never by file name.
//!
//! From every crate root (lib, bin, build script and example targets are production; test and bench
//! targets are test) the walk follows `mod x;` declarations (`x.rs`, `x/mod.rs`, `#[path]`,
//! inline-module directories) and `include!("…")` of a literal path. A file is test code only when
//! every route to it passes a `#[cfg(test)]` module or starts at a test target, so a
//! `pool_tests.rs` declared as a plain `mod pool_tests;` is production at any depth. Files no root
//! reaches are [`RustFileKind::Unreached`]; callers decide how strict to be.

use std::collections::{BTreeSet, VecDeque};

use crate::{is_cfg_test_attr, SourceTree};

/// How rustc reaches a Rust file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RustFileKind {
    Production,
    Test,
    /// No crate root reaches it: dead, or hidden from the guards.
    Unreached,
}

/// A crate root: repository-relative path and whether its whole tree is test code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CrateRoot {
    pub rel: String,
    pub test: bool,
}

/// The production and test files reached from a set of crate roots.
#[derive(Debug, Default)]
pub struct RustFileKinds {
    production: BTreeSet<String>,
    test: BTreeSet<String>,
}

impl RustFileKinds {
    /// Walks every root's module tree in `tree` (a repository, overlay or fixture directory).
    pub fn build(tree: &dyn SourceTree, roots: &[CrateRoot]) -> Self {
        let mut kinds = Self::default();
        let mut queue: VecDeque<(String, bool, bool)> =
            roots.iter().map(|r| (normalize(&r.rel), r.test, true)).collect();
        while let Some((rel, test, mod_rs)) = queue.pop_front() {
            let set = if test { &mut kinds.test } else { &mut kinds.production };
            if !set.insert(rel.clone()) {
                continue;
            }
            let Some(text) = tree.read_text(&rel) else { continue };
            // A file declares child modules only through the `mod` keyword.
            if !text.contains("mod") {
                continue;
            }
            let Ok(ast) = syn::parse_file(&text) else { continue };
            let exists = |p: &str| tree.is_file(p);
            for child in declared_files(&rel, mod_rs, &ast.items, &exists) {
                queue.push_back((child.rel, test || child.test, child.mod_rs));
            }
        }
        kinds
    }

    pub fn kind(&self, rel: &str) -> RustFileKind {
        if self.production.contains(rel) {
            RustFileKind::Production
        } else if self.test.contains(rel) {
            RustFileKind::Test
        } else {
            RustFileKind::Unreached
        }
    }
}

/// A module file declared by its parent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredFile {
    pub rel: String,
    /// Behind a `#[cfg(test)]` module.
    pub test: bool,
    /// Its own child modules resolve in its directory (`mod.rs`, `#[path]` files).
    pub mod_rs: bool,
}

/// Module files `items` of `file` declare. `mod_rs`: `file` is a crate root, a `mod.rs` or a
/// `#[path]` file. `exists` picks between `x.rs` and `x/mod.rs`.
pub fn declared_files(file: &str, mod_rs: bool, items: &[syn::Item], exists: &dyn Fn(&str) -> bool) -> Vec<DeclaredFile> {
    let dir = file.rsplit_once('/').map_or("", |(d, _)| d);
    let stem = file.rsplit('/').next().unwrap_or(file).trim_end_matches(".rs");
    let base = if mod_rs { dir.to_string() } else { join(dir, stem) };
    let mut out = Vec::new();
    collect(items, dir, &base, false, exists, &mut out);
    out
}

/// `path_dir`: where `#[path]` resolves (the file's directory at top level, the inline module's
/// directory inside one); `base`: where `mod x;` resolves.
fn collect(items: &[syn::Item], path_dir: &str, base: &str, test: bool, exists: &dyn Fn(&str) -> bool, out: &mut Vec<DeclaredFile>) {
    for item in items {
        match item {
            syn::Item::Mod(m) => {
                let test = test || is_cfg_test_attr(&m.attrs);
                let name = m.ident.to_string();
                let name = name.trim_start_matches("r#");
                let path_attr = path_attr(&m.attrs);
                if let Some((_, sub)) = &m.content {
                    let sub_base = join(base, path_attr.as_deref().unwrap_or(name));
                    collect(sub, &sub_base, &sub_base, test, exists, out);
                    continue;
                }
                let decl = match path_attr {
                    Some(p) => DeclaredFile { rel: normalize(&join(path_dir, &p)), test, mod_rs: true },
                    None => {
                        let flat = join(base, &format!("{name}.rs"));
                        let nested = join(base, &format!("{name}/mod.rs"));
                        if !exists(&flat) && exists(&nested) {
                            DeclaredFile { rel: normalize(&nested), test, mod_rs: true }
                        } else {
                            DeclaredFile { rel: normalize(&flat), test, mod_rs: false }
                        }
                    }
                };
                out.push(decl);
            }
            syn::Item::Macro(m) if m.mac.path.is_ident("include") => {
                if let Ok(lit) = m.mac.parse_body::<syn::LitStr>() {
                    let test = test || is_cfg_test_attr(&m.attrs);
                    out.push(DeclaredFile { rel: normalize(&join(path_dir, &lit.value())), test, mod_rs: true });
                }
            }
            _ => {}
        }
    }
}

fn path_attr(attrs: &[syn::Attribute]) -> Option<String> {
    attrs.iter().find_map(|a| {
        let syn::Meta::NameValue(nv) = &a.meta else { return None };
        let syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) = &nv.value else { return None };
        nv.path.is_ident("path").then(|| s.value())
    })
}

fn join(dir: &str, rest: &str) -> String {
    if dir.is_empty() { rest.to_string() } else { format!("{dir}/{rest}") }
}

/// Resolves `.` and `..` components.
fn normalize(rel: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// Crate roots of every workspace package (from cargo metadata) plus, for tracked `Cargo.toml`
/// files outside the workspace, the conventional `src/lib.rs`, `src/main.rs`, `src/bin/*.rs`,
/// `build.rs` (production) and `tests/*.rs`, `benches/*.rs` (test).
pub fn crate_roots(idx: &crate::RepoIndex) -> Vec<CrateRoot> {
    use guppy::graph::BuildTargetId;
    let mut roots = BTreeSet::new();
    let mut workspace_dirs = BTreeSet::new();
    for pkg in idx.graph.workspace().iter() {
        if let Some(dir) = pkg.manifest_path().parent() {
            workspace_dirs.insert(idx.graph_rel(dir.as_std_path()));
        }
        for target in pkg.build_targets() {
            let test = matches!(target.id(), BuildTargetId::Test(_) | BuildTargetId::Benchmark(_));
            roots.insert(CrateRoot { rel: idx.graph_rel(target.path().as_std_path()), test });
        }
    }
    for manifest in idx.tracked.iter().filter(|r| r.ends_with("/Cargo.toml") || *r == "Cargo.toml") {
        let dir = manifest.trim_end_matches("Cargo.toml").trim_end_matches('/');
        if workspace_dirs.contains(dir) {
            continue;
        }
        roots.extend(conventional_roots(dir, idx.tracked.iter().map(String::as_str)));
    }
    roots.into_iter().collect()
}

/// Cargo's auto-discovered targets of the crate in `dir`, among the repository-relative `files`.
pub fn conventional_roots<'a>(dir: &str, files: impl Iterator<Item = &'a str>) -> Vec<CrateRoot> {
    let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let direct_rs = |rel: &str, d: &str| rel.strip_prefix(d).is_some_and(|f| !f.contains('/') && f.ends_with(".rs"));
    files
        .filter_map(|r| r.strip_prefix(prefix.as_str()))
        .filter_map(|rel| {
            let prod = matches!(rel, "src/lib.rs" | "src/main.rs" | "build.rs") || direct_rs(rel, "src/bin/");
            let test = direct_rs(rel, "tests/") || direct_rs(rel, "benches/");
            (prod || test).then(|| CrateRoot { rel: format!("{prefix}{rel}"), test })
        })
        .collect()
}
