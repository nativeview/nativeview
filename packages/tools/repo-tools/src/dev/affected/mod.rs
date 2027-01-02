//! The workspace packages a change touching `files` affects (`scripts/test-affected.sh`).
//!
//! [`affected`] returns `None` (test every package) when:
//! - no file is given;
//! - a workspace-wide Cargo or toolchain setting changed (`rust-toolchain.toml`, `.cargo/**`,
//!   `clippy.toml`), or a lock / manifest changed and the base revision is unknown ([`cargo`]);
//! - a changed file lies outside every workspace package and no package declares reading it.
//!
//! Otherwise the sorted affected packages. A *dirty* package is one whose library changed; the
//! packages depending on it through normal or build edges are dirty too (transitively, through
//! external crates as well), and a package dev-depending on a dirty one is affected (its tests)
//! without becoming dirty itself. Dirty are:
//! - packages owning a changed file;
//! - what the lock and manifest changes name ([`cargo::CargoDelta`]): changed external packages,
//!   members whose manifest changed outside their test-only tables (a change confined to
//!   `dev-dependencies` / test targets affects that member alone);
//! - packages whose library reads a changed file outside their own directory: a relative literal
//!   (`include_str!("../../x")`, `"../fixtures"`, `rerun-if-changed=../x`) resolved against the
//!   source file (`include_*!`) or the manifest dir (runtime reads, build scripts) in a build
//!   script or library code before its `#[cfg(test)]` part.
//!
//! Also selected, without their dependents:
//! - packages whose tests read a changed file that way (`tests/`, `benches/`, `examples/`, or
//!   after `#[cfg(test)]` in a source file: also test data such as `workspace = "../.."`);
//! - packages that read paths they compute at runtime (`.join("..")`, `workspace_root`,
//!   `repo_root`, `CARGO_MANIFEST_DIR` walked up with `.parent()` / `.ancestors()` / `".."`): any change
//!   selects them (not their dependents: the reads are in their own tests).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::util::{fail, git, io, rel_posix, Res};

pub mod cargo;

use cargo::CargoDelta;

/// `"../x"`, `"/../x"` (the tail of `concat!(env!("CARGO_MANIFEST_DIR"), "/../x")`) or
/// `"cargo:rerun-if-changed=../x"` (relative to the manifest dir), optionally the argument of
/// `include_str!` / `include_bytes!` (relative to the source file).
static RELATIVE_LITERAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(include_(?:str|bytes)!\s*\(\s*)?"(?:cargo::?rerun-if-changed=)?/?((?:\.\./)+[^"]*)""#)
        .expect("relative literal regex")
});
static COMPUTED_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\.join\(\s*"\.\."\s*\)|workspace_root|repo_root|REPO_ROOT"#).expect("computed path regex")
});
/// A literal path ends at the first character a path never holds in these sources (escapes,
/// format holes, anchors, globs).
static PATH_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\\{}#?*\s]").expect("path end regex"));

#[derive(Debug, Default)]
pub struct Workspace {
    /// Package dir (repo-relative, `.` for the root) -> name.
    pub dirs: BTreeMap<String, String>,
    /// Package key (a member's name, an external package's [`external_key`]) -> the packages
    /// depending on it, `true` for a dev-only edge.
    pub rdeps: BTreeMap<String, BTreeMap<String, bool>>,
    /// Package name -> its keys (one per resolved version of an external crate).
    pub keys: BTreeMap<String, BTreeSet<String>>,
    /// Name -> has a lib target with doctests.
    pub doctests: BTreeMap<String, bool>,
    /// Name -> repo-relative paths it reads outside its dir -> whether its library build reads it
    /// (else only its tests do).
    pub reads: BTreeMap<String, BTreeMap<String, bool>>,
    pub reads_anything: BTreeSet<String>,
}

/// POSIX `normpath` of a relative path (`a/./b/../c` -> `a/c`, leading `..` kept, `` -> `.`).
pub fn normpath(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." if out.last().is_some_and(|l| *l != "..") => {
                out.pop();
            }
            _ => out.push(seg),
        }
    }
    if out.is_empty() { ".".into() } else { out.join("/") }
}

/// The graph key of an external package, as the lock names it.
pub fn external_key(name: &str, version: &str, source: &str) -> String {
    format!("{name} {version} {source}")
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(p, _)| p)
}

fn join(base: &str, rel: &str) -> String {
    if base.is_empty() || base == "." { rel.to_string() } else { format!("{base}/{rel}") }
}

/// `path` equals `prefix` or lies beneath it.
pub fn under(path: &str, prefix: &str) -> bool {
    path == prefix || path.strip_prefix(prefix.trim_end_matches('/')).is_some_and(|r| r.starts_with('/'))
}

impl Workspace {
    /// Records that `from` depends on `to`; an edge is dev-only when every declaration of it is.
    pub fn add_edge(&mut self, from: &str, to: &str, dev_only: bool) {
        let edge = self.rdeps.entry(to.into()).or_default().entry(from.into()).or_insert(dev_only);
        *edge &= dev_only;
    }

    /// The package whose directory most deeply contains `path`.
    pub fn owner(&self, path: &str) -> Option<&str> {
        let mut p = parent(path);
        while !p.is_empty() {
            if let Some(name) = self.dirs.get(p) {
                return Some(name);
            }
            p = parent(p);
        }
        self.dirs.get(".").map(String::as_str)
    }

    /// Records what the Rust source `path` (in package `name` at dir `pkg`) reads.
    pub fn add_reads(&mut self, name: &str, pkg: &str, path: &str, text: &str) {
        let build_script = path.ends_with("build.rs");
        let test_only = ["/tests/", "/benches/", "/examples/"].iter().any(|d| path.contains(d));
        let tests_from = if test_only { 0 } else { text.find("#[cfg(test)]").unwrap_or(usize::MAX) };
        for c in RELATIVE_LITERAL.captures_iter(text) {
            let whole = c.get(0).expect("match");
            let base = if c.get(1).is_some() { parent(path) } else { pkg };
            let literal = PATH_END.split(&c[2]).next().unwrap_or("");
            let target = normpath(&join(base, literal));
            let builds = build_script || whole.as_str().contains("rerun-if-changed") || whole.start() < tests_from;
            if target == "." || target == ".." || target.starts_with("../") {
                self.reads_anything.insert(name.into()); // the repo root or above it
            } else if pkg != "." && !under(&target, pkg) {
                *self.reads.entry(name.into()).or_default().entry(target).or_default() |= builds;
            }
        }
        if COMPUTED_PATH.is_match(text)
            || (text.contains("CARGO_MANIFEST_DIR") && [".parent()", ".ancestors()", "\"..\""].iter().any(|up| text.contains(up)))
        {
            self.reads_anything.insert(name.into());
        }
    }

    /// From `cargo metadata --format-version 1` JSON (with `resolve`).
    pub fn from_metadata(meta: &Value) -> Workspace {
        let root = Path::new(meta["workspace_root"].as_str().unwrap_or(""));
        let members: BTreeSet<&str> =
            meta["workspace_members"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let all: BTreeMap<&str, &Value> =
            meta["packages"].as_array().into_iter().flatten().filter_map(|p| Some((p["id"].as_str()?, p))).collect();
        let name = |p: &Value| p["name"].as_str().unwrap_or("").to_string();
        // Members by name, external packages by `name version source` (what the lock records).
        let key: BTreeMap<&str, String> = all
            .iter()
            .map(|(id, p)| {
                let k = if members.contains(id) {
                    name(p)
                } else {
                    external_key(&name(p), p["version"].as_str().unwrap_or(""), p["source"].as_str().unwrap_or(""))
                };
                (*id, k)
            })
            .collect();
        let mut ws = Workspace::default();
        for (id, k) in &key {
            ws.keys.entry(name(all[id])).or_default().insert(k.clone());
        }
        for p in all.iter().filter(|(id, _)| members.contains(*id)).map(|(_, p)| *p) {
            let manifest = Path::new(p["manifest_path"].as_str().unwrap_or(""));
            let dir = rel_posix(manifest.parent().unwrap_or(root), root);
            ws.dirs.insert(if dir.is_empty() { ".".into() } else { dir }, name(p));
            let doctest = p["targets"].as_array().into_iter().flatten().any(|t| {
                t["doctest"].as_bool() == Some(true)
                    && t["kind"].as_array().into_iter().flatten().any(|k| matches!(k.as_str(), Some("lib" | "rlib" | "proc-macro")))
            });
            ws.doctests.insert(name(p), doctest);
        }
        for node in meta["resolve"]["nodes"].as_array().into_iter().flatten() {
            let Some(from) = node["id"].as_str().and_then(|id| key.get(id)) else { continue };
            for dep in node["deps"].as_array().into_iter().flatten() {
                let Some(to) = dep["pkg"].as_str().and_then(|id| key.get(id)) else { continue };
                let dev_only = dep["dep_kinds"].as_array().into_iter().flatten().all(|k| k["kind"].as_str() == Some("dev"));
                ws.add_edge(from, to, dev_only);
            }
        }
        ws
    }

    /// Scans the repo-relative Rust sources `rs_files` under `root` for cross-package reads.
    pub fn scan_reads(&mut self, root: &Path, rs_files: &[String]) {
        let pkg_dir: BTreeMap<String, String> = self.dirs.iter().map(|(d, n)| (n.clone(), d.clone())).collect();
        for path in rs_files {
            let Some(name) = self.owner(path).map(str::to_string) else { continue };
            let Ok(bytes) = std::fs::read(root.join(path)) else { continue };
            let pkg = pkg_dir.get(&name).cloned().unwrap_or_default();
            self.add_reads(&name, &pkg, path, &String::from_utf8_lossy(&bytes));
        }
    }

    /// The workspace at `root`: `cargo metadata` plus a read scan of every tracked `.rs` file.
    pub fn load(root: &Path) -> Res<Workspace> {
        let out = io(
            Command::new("cargo").args(["metadata", "--format-version", "1", "--locked"]).current_dir(root).output(),
            root,
        )?;
        if !out.status.success() {
            return fail(format!("cargo metadata: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        let meta: Value = serde_json::from_slice(&out.stdout).or_else(|e| fail(format!("cargo metadata JSON: {e}")))?;
        let mut ws = Workspace::from_metadata(&meta);
        let listed = git(root, &["ls-files", "-z", "*.rs"])?;
        let rs: Vec<String> =
            String::from_utf8_lossy(&listed).split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect();
        ws.scan_reads(root, &rs);
        Ok(ws)
    }
}

/// What a Cargo file of the diff is to [`cargo::CargoDelta`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CargoFile {
    Lock,
    Root,
    Member(String),
}

impl Workspace {
    /// `Cargo.lock`, the root `Cargo.toml`, or a member's own `Cargo.toml` (any other manifest,
    /// a fixture or template, is an ordinary file of its owner).
    pub fn cargo_file(&self, path: &str) -> Option<CargoFile> {
        match path {
            "Cargo.lock" => Some(CargoFile::Lock),
            "Cargo.toml" if !self.dirs.contains_key(".") => Some(CargoFile::Root),
            _ => {
                let dir = path.strip_suffix("/Cargo.toml").or((path == "Cargo.toml").then_some("."))?;
                self.dirs.get(dir).map(|name| CargoFile::Member(name.clone()))
            }
        }
    }
}

fn is_workspace_wide_config(path: &str) -> bool {
    matches!(
        path,
        "rust-toolchain.toml" | "rust-toolchain" | "clippy.toml" | ".clippy.toml"
    ) || under(path, ".cargo")
}

/// See the module docs; `cargo` is what the diff's Cargo files changed.
pub fn affected(files: &[String], ws: &Workspace, cargo: &CargoDelta) -> Option<Vec<String>> {
    if files.is_empty() || cargo.all || files.iter().any(|f| is_workspace_wide_config(f)) {
        return None;
    }
    let mut dirty: BTreeSet<String> = cargo.dirty_members.clone();
    dirty.extend(cargo.changed_packages.iter().map(|(n, v, s)| external_key(n, v, s)));
    for name in &cargo.changed_names {
        dirty.extend(ws.keys.get(name).into_iter().flatten().cloned());
    }
    let mut out: BTreeSet<String> = cargo.test_members.clone();
    for path in files.iter().filter(|f| ws.cargo_file(f).is_none()) {
        let owner = ws.owner(path);
        let mut read = false;
        for (reader, targets) in &ws.reads {
            let Some(builds) = targets.iter().filter(|(t, _)| under(path, t)).map(|(_, b)| *b).reduce(|a, b| a || b) else { continue };
            read = true;
            if builds { dirty.insert(reader.clone()) } else { out.insert(reader.clone()) };
        }
        if owner.is_none() && !read {
            return None;
        }
        dirty.extend(owner.map(str::to_string));
    }
    let mut stack: Vec<String> = dirty.iter().cloned().collect();
    while let Some(n) = stack.pop() {
        for (dependent, dev_only) in ws.rdeps.get(&n).into_iter().flatten() {
            if !dev_only && dirty.insert(dependent.clone()) {
                stack.push(dependent.clone());
            }
        }
    }
    let members: BTreeSet<&String> = ws.dirs.values().collect();
    for key in &dirty {
        if members.contains(key) {
            out.insert(key.clone());
        }
        let dev_dependents = ws.rdeps.get(key).into_iter().flatten().filter(|(d, dev)| **dev && members.contains(d));
        out.extend(dev_dependents.map(|(d, _)| d.clone()));
    }
    out.extend(ws.reads_anything.iter().cloned());
    Some(out.into_iter().collect())
}

/// The packages owning `files`, without anything that depends on them.
pub fn owners(files: &[String], ws: &Workspace) -> Vec<String> {
    let names: BTreeSet<&str> = files.iter().filter_map(|f| ws.owner(f)).collect();
    names.into_iter().map(str::to_string).collect()
}

/// `ALL`, or one `<package>\t<has doctests 0|1>` line per affected package (with `owners_only`: per
/// owning package, never `ALL`). `files` may be repo-relative or absolute; `base` is the revision
/// the Cargo files are compared with ([`cargo::base_rev`] when `None`).
pub fn report(root: &Path, files: &[String], base: Option<&str>, owners_only: bool) -> Res<String> {
    let ws = Workspace::load(root)?;
    let files: Vec<String> = files.iter().map(|f| rel_posix(Path::new(f), root)).collect();
    let names = if owners_only {
        Some(owners(&files, &ws))
    } else {
        affected(&files, &ws, &cargo::delta(root, &files, &ws, base)?)
    };
    Ok(match names {
        None => "ALL\n".into(),
        Some(names) => names.iter().map(|n| format!("{n}\t{}\n", u8::from(ws.doctests.get(n) == Some(&true)))).collect(),
    })
}

#[cfg(test)]
mod tests;
