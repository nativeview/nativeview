//! The live backend source trees the placement guards check: every `packages/backends/*` crate,
//! its top-level `src/` entries, and every Rust file anywhere under `src/` with its module-tree
//! kind ([`RustFileKind`], from the same [`RustFileKinds`] as every other guard: the live scan
//! passes [`crate::RepoIndex::rust_file_kinds`]) and production LOC. Files are listed from the
//! file system (untracked files included), so a new file fails before it is committed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use super::{backend_src, BACKENDS_DIR};
use crate::rust_modules::{RustFileKind, RustFileKinds};
use crate::source_files::production_loc;
use crate::{rel_path, walk_files_no_symlinks};

/// One Rust file under a backend's `src/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendFile {
    pub kind: RustFileKind,
    /// Production lines ([`production_loc`]); 0 for test files.
    pub loc: usize,
}

#[derive(Debug, Default)]
pub struct BackendTree {
    /// Directory names under `packages/backends/`.
    pub crates: BTreeSet<String>,
    /// `(crate, "name.rs" | "name/")`: the top-level `src/` entries.
    pub entries: BTreeSet<(String, String)>,
    /// Repository-relative path of every `.rs` file under a backend `src/`.
    pub files: BTreeMap<String, BackendFile>,
}

impl BackendTree {
    /// Production LOC of the files at or below `prefix` (a file, or a directory ending in `/`).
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

/// Scans every backend crate under `root` (a repository or a fixture directory), classifying its
/// Rust files with `kinds` (built from the same `root`).
pub fn scan_backend_tree(root: &Path, kinds: &RustFileKinds) -> BackendTree {
    let mut tree = BackendTree::default();
    let Ok(dir) = fs::read_dir(root.join(BACKENDS_DIR)) else { return tree };
    for entry in dir.flatten().filter(|e| e.path().is_dir()) {
        let krate = entry.file_name().to_string_lossy().into_owned();
        let mut all = Vec::new();
        walk_files_no_symlinks(&entry.path(), &mut all);
        let rels: Vec<String> = all.iter().map(|p| rel_path(root, p)).collect();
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
            let kind = kinds.kind(rel);
            let loc = match kind {
                RustFileKind::Test => 0,
                _ => fs::read_to_string(root.join(rel)).map_or(0, |text| production_loc(rel, &text)),
            };
            tree.files.insert(rel.clone(), BackendFile { kind, loc });
        }
        tree.crates.insert(krate);
    }
    tree
}
