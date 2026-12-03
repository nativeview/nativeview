//! The live backend source trees the placement guards check: every `packages/backends/*` directory
//! classified by [`BackendKind`] (`Rust` crate vs `Native` non-Rust UI toolkit).
//!
//! For [`BackendKind::Rust`] backends (`Cargo.toml` present), this captures top-level `src/`
//! entries and every Rust file under `src/` with its module-tree kind ([`RustFileKind`], from the
//! same [`RustFileKinds`] as every other guard: the live scan passes
//! [`crate::RepoIndex::rust_file_kinds`]) and production LOC.
//!
//! For [`BackendKind::Native`] backends (Swift/ObjC++/Kotlin/Java/Dart/C++ toolkits without a
//! crate `Cargo.toml`, e.g. `apple`, `swiftui`, `android`, `compose`, `flutter`, `qt`, `gtk`,
//! `windows`), Rust `src/` module-tree entries are skipped so `BACKEND_SUBMODULES` and
//! `rust_modules` do not falsely fail on non-Rust layouts (like Android/Compose `src/main/kotlin`
//! or test fixtures under `src/test/resources/*.rs`), while `BACKEND_PROD_LOC` and multi-language
//! policy/boundary guards still track every production source file.
//!
//! Files are listed from the [`SourceTree`] (untracked files included), so a new file fails before
//! it is committed.

use std::collections::{BTreeMap, BTreeSet};

use super::{backend_src, BACKENDS_DIR};
use crate::rust_modules::{RustFileKind, RustFileKinds};
use crate::source_files::production_loc;
use crate::SourceTree;

/// Language family of a `packages/backends/<name>` directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendKind {
    /// Rust crate (`packages/backends/<name>/Cargo.toml` exists): checked by
    /// `BACKEND_SUBMODULES`, `rust_modules`, `CAPABILITY_NAME_EXCEPTIONS`, and `BACKEND_PROD_LOC`.
    Rust,
    /// Non-Rust UI-toolkit backend (no `Cargo.toml`): tracked by multi-language
    /// `BACKEND_PROD_LOC`, policy, and boundary guards without Rust `src/lib.rs` module checks.
    Native,
}

/// One Rust file under a Rust backend's `src/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendFile {
    pub kind: RustFileKind,
    /// Production lines ([`production_loc`]); 0 for test files.
    pub loc: usize,
}

#[derive(Debug, Default)]
pub struct BackendTree {
    /// Every directory under `packages/backends/` classified as [`BackendKind::Rust`] or
    /// [`BackendKind::Native`].
    pub backends: BTreeMap<String, BackendKind>,
    /// Rust backend crate directory names under `packages/backends/` (`BackendKind::Rust`).
    pub crates: BTreeSet<String>,
    /// `(crate, "name.rs" | "name/")`: top-level `src/` entries of [`BackendKind::Rust`] crates.
    pub entries: BTreeSet<(String, String)>,
    /// Repository-relative path of every `.rs` file under a [`BackendKind::Rust`] backend `src/`.
    pub files: BTreeMap<String, BackendFile>,
}

impl BackendTree {
    /// Classification of `packages/backends/<name>`, if present.
    pub fn kind_of(&self, name: &str) -> Option<BackendKind> {
        self.backends.get(name).copied()
    }

    /// Names of all [`BackendKind::Rust`] directories under `packages/backends/`.
    pub fn rust_backends(&self) -> impl Iterator<Item = &str> {
        self.backends
            .iter()
            .filter_map(|(name, &kind)| (kind == BackendKind::Rust).then_some(name.as_str()))
    }

    /// Names of all [`BackendKind::Native`] directories under `packages/backends/`.
    pub fn native_backends(&self) -> impl Iterator<Item = &str> {
        self.backends
            .iter()
            .filter_map(|(name, &kind)| (kind == BackendKind::Native).then_some(name.as_str()))
    }

    /// Production LOC of the Rust files at or below `prefix` (a file, or a directory ending in `/`).
    pub fn production_loc_under(&self, prefix: &str) -> usize {
        self.files
            .iter()
            .filter(|(rel, f)| f.kind == RustFileKind::Production && under(rel, prefix))
            .map(|(_, f)| f.loc)
            .sum()
    }
}

/// `rel` is the file `prefix`, or inside the directory `prefix/`.
pub fn under(rel: &str, prefix: &str) -> bool {
    rel == prefix || (prefix.ends_with('/') && rel.starts_with(prefix))
}

/// Classifies `packages/backends/<dir>` as [`BackendKind::Rust`] when `<dir>/Cargo.toml` exists,
/// otherwise [`BackendKind::Native`].
pub fn classify_backend(source: &dyn SourceTree, dir: &str) -> BackendKind {
    if source.is_file(&format!("{BACKENDS_DIR}/{dir}/Cargo.toml")) {
        BackendKind::Rust
    } else {
        BackendKind::Native
    }
}

/// Scans every backend directory in `source` (a repository, overlay or fixture directory),
/// classifying each by [`BackendKind`] and scanning Rust files of [`BackendKind::Rust`] crates
/// with `kinds` (built from the same `source`).
pub fn scan_backend_tree(source: &dyn SourceTree, kinds: &RustFileKinds) -> BackendTree {
    let mut tree = BackendTree::default();
    for krate in source.dirs_in(BACKENDS_DIR) {
        let kind = classify_backend(source, &krate);
        tree.backends.insert(krate.clone(), kind);
        if kind == BackendKind::Native {
            continue;
        }
        let rels = source.files_under(&format!("{BACKENDS_DIR}/{krate}"));
        let src = backend_src(&krate);
        for rel in rels.iter().filter(|r| r.starts_with(&src)) {
            let top = &rel[src.len()..];
            match top.split_once('/') {
                Some((dir, _)) => tree.entries.insert((krate.clone(), format!("{dir}/"))),
                None if top.ends_with(".rs") => tree.entries.insert((krate.clone(), top.to_string())),
                None => false,
            };
            if !rel.ends_with(".rs") {
                continue;
            }
            let file_kind = kinds.kind(rel);
            let loc = match file_kind {
                RustFileKind::Test => 0,
                _ => source.read_text(rel).map_or(0, |text| production_loc(rel, &text)),
            };
            tree.files.insert(rel.clone(), BackendFile { kind: file_kind, loc });
        }
        tree.crates.insert(krate);
    }
    tree
}
