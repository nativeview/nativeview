//! The repository every guard reads, through one file-access surface ([`SourceTree`]).
//!
//! [`RepoIndex`] is the live working tree: tracked files, the cargo package graph, and file reads
//! (untracked files on disk included, so a new file fails before it is committed). Guards never
//! touch the file system directly; they ask the index. That makes [`RepoIndex::overlaid`] exact:
//! the same guards run on the working tree with planned files laid over it (the `nv new module`
//! round trip, `[INV:module-scaffold-roundtrip]`), including the package graph of new crates.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use guppy::graph::PackageGraph;
use guppy::MetadataCommand;

use crate::{rel_path, repo_root, rust_modules, source_files, walk_files_no_symlinks, ParsedRustFile};

/// Repository-relative file access: the working tree, a fixture directory, or an overlay.
pub trait SourceTree {
    /// Text of the file `rel`, if it exists and is UTF-8.
    fn read_text(&self, rel: &str) -> Option<String>;
    fn is_file(&self, rel: &str) -> bool;
    /// Every file at or below the directory `dir` (`""` is the root), sorted; symlinks and build
    /// output directories ([`walk_files_no_symlinks`]) are skipped.
    fn files_under(&self, dir: &str) -> Vec<String>;
    /// Names of the immediate subdirectories of `dir`, sorted.
    fn dirs_in(&self, dir: &str) -> Vec<String>;
}

/// A directory on disk (the working tree, or a test fixture).
pub struct DiskTree(pub PathBuf);

impl SourceTree for DiskTree {
    fn read_text(&self, rel: &str) -> Option<String> {
        fs::read_to_string(self.0.join(rel)).ok()
    }

    fn is_file(&self, rel: &str) -> bool {
        self.0.join(rel).is_file()
    }

    fn files_under(&self, dir: &str) -> Vec<String> {
        let mut all = Vec::new();
        walk_files_no_symlinks(&self.0.join(dir.trim_end_matches('/')), &mut all);
        let mut rels: Vec<String> = all.iter().map(|p| rel_path(&self.0, p)).collect();
        rels.sort();
        rels
    }

    fn dirs_in(&self, dir: &str) -> Vec<String> {
        let Ok(entries) = fs::read_dir(self.0.join(dir)) else { return Vec::new() };
        let mut out: Vec<String> =
            entries.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        out.sort();
        out
    }
}

pub struct RepoIndex {
    pub root: PathBuf,
    pub tracked: Vec<String>,
    pub graph: Arc<PackageGraph>,
    /// A directory holding this repository's files for tools that read the file system
    /// themselves (`nativeview_codegen` discovery): [`Self::root`], or an overlay's shadow workspace.
    pub fs_root: PathBuf,
    disk: DiskTree,
    /// Planned files laid over the working tree (path → content); empty for the live index.
    overlay: BTreeMap<String, String>,
    text_cache: RwLock<BTreeMap<String, Option<String>>>,
    /// Memo of [`DiskTree::files_under`] per directory: every guard walks the same trees.
    walk_cache: Mutex<BTreeMap<String, Arc<Vec<String>>>>,
    rust_kinds: OnceLock<rust_modules::RustFileKinds>,
}

impl RepoIndex {
    fn build() -> Self {
        let root = repo_root();
        let tracked = git_tracked_files(&root);
        let graph = package_graph(&root, true);
        Self::new(root.clone(), root, tracked, Arc::new(graph), BTreeMap::new(), BTreeMap::new())
    }

    fn new(
        root: PathBuf,
        fs_root: PathBuf,
        tracked: Vec<String>,
        graph: Arc<PackageGraph>,
        overlay: BTreeMap<String, String>,
        text_cache: BTreeMap<String, Option<String>>,
    ) -> Self {
        Self {
            disk: DiskTree(root.clone()),
            root,
            fs_root,
            tracked,
            graph,
            overlay,
            text_cache: RwLock::new(text_cache),
            walk_cache: Mutex::default(),
            rust_kinds: OnceLock::new(),
        }
    }

    /// This index with `files` (repository-relative path → content) laid over the working tree:
    /// new paths join [`Self::tracked`], existing ones read their planned content. The overlay is
    /// also materialized as a shadow workspace in `scratch` ([`Self::fs_root`]: overlaid files
    /// written, every other entry a symlink into the working tree), and when a `Cargo.toml`
    /// changes the package graph comes from `cargo metadata` on it.
    pub fn overlaid(&self, files: impl IntoIterator<Item = (String, String)>, scratch: &Path) -> Self {
        let overlay: BTreeMap<String, String> = files.into_iter().collect();
        let mut tracked: BTreeSet<String> = self.tracked.iter().cloned().collect();
        tracked.extend(overlay.keys().cloned());
        materialize(&self.root, &overlay, scratch);
        let graph = if overlay.keys().any(|r| r == "Cargo.toml" || r.ends_with("/Cargo.toml")) {
            Arc::new(package_graph(scratch, false))
        } else {
            Arc::clone(&self.graph)
        };
        let cache = self.text_cache.read().map(|c| c.clone()).unwrap_or_default();
        Self::new(self.root.clone(), scratch.to_path_buf(), tracked.into_iter().collect(), graph, overlay, cache)
    }

    /// Repository-relative form of a path from [`Self::graph`] (a shadow workspace's or the
    /// working tree's).
    pub fn graph_rel(&self, path: &Path) -> String {
        let ws = self.graph.workspace().root().as_std_path();
        match path.strip_prefix(ws) {
            Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
            Err(_) => rel_path(&self.root, path),
        }
    }

    /// Production vs test Rust files by the workspace module trees ([`rust_modules`]).
    pub fn rust_file_kinds(&self) -> &rust_modules::RustFileKinds {
        self.rust_kinds.get_or_init(|| rust_modules::RustFileKinds::build(self, &rust_modules::crate_roots(self)))
    }

    /// [`source_files::is_production_source`] over this repository's module trees.
    pub fn is_production_source(&self, rel: &str) -> bool {
        source_files::is_production_source(self.rust_file_kinds(), rel)
    }

    /// [`source_files::is_test_tooling`] over this repository's module trees: Rust test-ness by
    /// the module tree, never by file name.
    pub fn is_test_tooling(&self, rel: &str) -> bool {
        source_files::is_test_tooling(self.rust_file_kinds(), rel)
    }

    pub fn read_text(&self, rel: &str) -> Option<String> {
        if let Some(text) = self.overlay.get(rel) {
            return Some(text.clone());
        }
        if let Ok(guard) = self.text_cache.read()
            && let Some(cached) = guard.get(rel)
        {
            return cached.clone();
        }
        let val = self.disk.read_text(rel);
        if let Ok(mut guard) = self.text_cache.write() {
            guard.insert(rel.to_string(), val.clone());
        }
        val
    }

    pub fn is_file(&self, rel: &str) -> bool {
        self.overlay.contains_key(rel) || self.disk.is_file(rel)
    }

    /// `rel` is a file, or a directory holding at least one file.
    pub fn exists(&self, rel: &str) -> bool {
        self.is_file(rel) || !self.files_under(rel).is_empty()
    }

    pub fn files_under(&self, dir: &str) -> Vec<String> {
        let prefix = dir_prefix(dir);
        let walked = {
            let mut cache = self.walk_cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Arc::clone(cache.entry(dir.to_string()).or_insert_with(|| Arc::new(self.disk.files_under(dir))))
        };
        let mut files: BTreeSet<String> = walked.iter().cloned().collect();
        files.extend(self.overlay.keys().filter(|r| r.starts_with(&prefix)).cloned());
        files.into_iter().collect()
    }

    pub fn dirs_in(&self, dir: &str) -> Vec<String> {
        let prefix = dir_prefix(dir);
        let mut dirs: BTreeSet<String> = self.disk.dirs_in(dir).into_iter().collect();
        dirs.extend(self.overlay.keys().filter_map(|r| Some(r.strip_prefix(&prefix)?.split_once('/')?.0.to_string())));
        dirs.into_iter().collect()
    }

    /// Tracked files that exist plus every file under `dirs`: what a guard banning paths or
    /// symbols scans, so an untracked reintroduction fails before it is committed.
    pub fn live_files(&self, dirs: &[&str]) -> BTreeSet<String> {
        let mut seen: BTreeSet<String> = self.tracked.iter().filter(|rel| self.is_file(rel)).cloned().collect();
        for dir in dirs {
            seen.extend(self.files_under(dir));
        }
        seen
    }

    /// Rust files under `dir`.
    pub fn rs_files_under(&self, dir: &str) -> Vec<String> {
        self.files_under(dir).into_iter().filter(|rel| rel.ends_with(".rs")).collect()
    }

    pub fn parse_rust(&self, rel: &str) -> Option<ParsedRustFile> {
        self.parse_rust_if_contains(rel, "")
    }

    pub fn parse_rust_if_contains(&self, rel: &str, needle: &str) -> Option<ParsedRustFile> {
        let raw = self.read_text(rel)?;
        if !raw.contains(needle) {
            return None;
        }
        let ast = syn::parse_file(&raw)
            .map_err(|e| format!("{rel}:{}:{}: {e}", e.span().start().line, e.span().start().column))
            .expect("workspace Rust file must parse with syn");
        Some(ParsedRustFile { raw, ast })
    }
}

impl SourceTree for RepoIndex {
    fn read_text(&self, rel: &str) -> Option<String> {
        Self::read_text(self, rel)
    }

    fn is_file(&self, rel: &str) -> bool {
        Self::is_file(self, rel)
    }

    fn files_under(&self, dir: &str) -> Vec<String> {
        Self::files_under(self, dir)
    }

    fn dirs_in(&self, dir: &str) -> Vec<String> {
        Self::dirs_in(self, dir)
    }
}

fn dir_prefix(dir: &str) -> String {
    let dir = dir.trim_end_matches('/');
    if dir.is_empty() { String::new() } else { format!("{dir}/") }
}

static REPO_INDEX: OnceLock<RepoIndex> = OnceLock::new();

pub fn repo_index() -> &'static RepoIndex {
    REPO_INDEX.get_or_init(RepoIndex::build)
}

fn package_graph(workspace: &Path, locked: bool) -> PackageGraph {
    let mut cmd = MetadataCommand::new();
    let options: &[&str] = if locked { &["--offline", "--locked"] } else { &["--offline"] };
    cmd.current_dir(workspace).other_options(options.iter().copied());
    PackageGraph::from_command(&mut cmd).expect("guppy failed to load workspace cargo metadata")
}

/// Writes the working tree with `overlay` applied into `scratch`: directories holding an overlaid
/// file are real, every other entry is a symlink into `root`, and `Cargo.lock` is a copy (cargo
/// may add the new crates to it, never to the real one).
fn materialize(root: &Path, overlay: &BTreeMap<String, String>, scratch: &Path) {
    let _ = fs::remove_dir_all(scratch);
    let mut real_dirs = BTreeSet::from([String::new()]);
    for rel in overlay.keys() {
        let mut dir = rel.as_str();
        while let Some((parent, _)) = dir.rsplit_once('/') {
            real_dirs.insert(parent.to_string());
            dir = parent;
        }
    }
    for dir in &real_dirs {
        fs::create_dir_all(scratch.join(dir)).expect("create shadow workspace dir");
        let Ok(entries) = fs::read_dir(root.join(dir)) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            let skip = dir.is_empty() && matches!(name.as_str(), "target" | ".git");
            if skip || real_dirs.contains(&rel) || overlay.contains_key(&rel) {
                continue;
            }
            link(&entry.path(), &scratch.join(&rel));
        }
    }
    for (rel, text) in overlay {
        fs::write(scratch.join(rel), text).expect("write shadow workspace file");
    }
    if !overlay.contains_key("Cargo.lock") {
        let _ = fs::remove_file(scratch.join("Cargo.lock"));
        fs::copy(root.join("Cargo.lock"), scratch.join("Cargo.lock")).expect("copy Cargo.lock");
    }
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) {
    std::os::unix::fs::symlink(target, at).expect("symlink into the working tree");
}

#[cfg(windows)]
fn link(target: &Path, at: &Path) {
    let made = if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, at)
    } else {
        std::os::windows::fs::symlink_file(target, at)
    };
    made.expect("symlink into the working tree");
}

/// Tracked paths under `root`, sorted, each once: `git ls-files` lists an unmerged path once per
/// conflict stage, which would count its lines several times during a conflicted rebase.
pub fn git_tracked_files(root: &Path) -> Vec<String> {
    let out = Command::new("git").arg("ls-files").arg("-z").current_dir(root).output().expect("git ls-files failed");
    assert!(out.status.success(), "git ls-files exited non-zero");
    let mut files: Vec<String> = out
        .stdout
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).replace('\\', "/"))
        .collect();
    files.sort();
    files.dedup();
    files
}
