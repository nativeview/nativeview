//! The workspace packages a change touching `files` affects (`scripts/test-affected.sh`).
//!
//! [`affected`] returns `None` (test every package) when:
//! - no file is given;
//! - a manifest or lock file changed (`Cargo.toml` / `Cargo.lock` anywhere: feature unification
//!   can change any package's build);
//! - a changed file lies outside every workspace package and no package declares reading it.
//!
//! Otherwise the sorted affected packages:
//! - packages owning a changed file, plus everything that depends on them (normal, dev and build
//!   edges, transitively);
//! - packages whose Rust sources read a changed file outside their own directory: a relative
//!   literal (`include_str!("../../x")`, `"../fixtures"`, `rerun-if-changed=../x`) resolved
//!   against the source file (`include_*!`) or the manifest dir (runtime reads, build scripts),
//!   plus their dependents, since `include_*!` / build-script inputs change the compiled crate;
//! - packages that read paths they compute at runtime (`.join("..")`, `workspace_root`,
//!   `repo_root`, `CARGO_MANIFEST_DIR` walked up with `.parent()` / `.ancestors()`): any change
//!   selects them (not their dependents: the reads are in their own tests).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::util::{fail, git, io, rel_posix, Res};

const MANIFESTS: [&str; 2] = ["Cargo.toml", "Cargo.lock"];

/// `"../x"`, `"/../x"` (the tail of `concat!(env!("CARGO_MANIFEST_DIR"), "/../x")`) or
/// `"cargo:rerun-if-changed=../x"` (relative to the manifest dir), optionally the argument of
/// `include_str!` / `include_bytes!` (relative to the source file).
static RELATIVE_LITERAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(include_(?:str|bytes)!\s*\(\s*)?"(?:cargo::?rerun-if-changed=)?/?((?:\.\./)+[^"]*)""#)
        .expect("relative literal regex")
});
static COMPUTED_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\.join\(\s*"\.\."\s*\)|"\.\."|workspace_root|repo_root|REPO_ROOT"#).expect("computed path regex")
});
/// A literal path ends at the first character a path never holds in these sources (escapes,
/// format holes, anchors, globs).
static PATH_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\\{}#?*\s]").expect("path end regex"));

#[derive(Debug, Default)]
pub struct Workspace {
    /// Package dir (repo-relative, `.` for the root) -> name.
    pub dirs: BTreeMap<String, String>,
    /// Name -> workspace packages it depends on.
    pub deps: BTreeMap<String, BTreeSet<String>>,
    /// Name -> has a lib target with doctests.
    pub doctests: BTreeMap<String, bool>,
    /// Name -> repo-relative paths it reads outside its dir.
    pub reads: BTreeMap<String, BTreeSet<String>>,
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
        for c in RELATIVE_LITERAL.captures_iter(text) {
            let base = if c.get(1).is_some() { parent(path) } else { pkg };
            let literal = PATH_END.split(&c[2]).next().unwrap_or("");
            let target = normpath(&join(base, literal));
            if target == "." || target == ".." || target.starts_with("../") {
                self.reads_anything.insert(name.into()); // the repo root or above it
            } else if pkg != "." && !under(&target, pkg) {
                self.reads.entry(name.into()).or_default().insert(target);
            }
        }
        if COMPUTED_PATH.is_match(text)
            || (text.contains("CARGO_MANIFEST_DIR") && (text.contains(".parent()") || text.contains(".ancestors()")))
        {
            self.reads_anything.insert(name.into());
        }
    }

    /// From `cargo metadata --format-version 1` JSON (with `resolve`).
    pub fn from_metadata(meta: &Value) -> Workspace {
        let root = Path::new(meta["workspace_root"].as_str().unwrap_or(""));
        let members: BTreeSet<&str> =
            meta["workspace_members"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let pkgs: BTreeMap<&str, &Value> = meta["packages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some((p["id"].as_str()?, p)))
            .filter(|(id, _)| members.contains(id))
            .collect();
        let name = |p: &Value| p["name"].as_str().unwrap_or("").to_string();
        let mut ws = Workspace::default();
        for p in pkgs.values() {
            let manifest = Path::new(p["manifest_path"].as_str().unwrap_or(""));
            let dir = rel_posix(manifest.parent().unwrap_or(root), root);
            ws.dirs.insert(if dir.is_empty() { ".".into() } else { dir }, name(p));
            ws.deps.insert(name(p), BTreeSet::new());
            let doctest = p["targets"].as_array().into_iter().flatten().any(|t| {
                t["doctest"].as_bool() == Some(true)
                    && t["kind"].as_array().into_iter().flatten().any(|k| matches!(k.as_str(), Some("lib" | "rlib" | "proc-macro")))
            });
            ws.doctests.insert(name(p), doctest);
        }
        for node in meta["resolve"]["nodes"].as_array().into_iter().flatten() {
            let Some(p) = node["id"].as_str().and_then(|id| pkgs.get(id)) else { continue };
            let deps = node["dependencies"].as_array().into_iter().flatten().filter_map(Value::as_str);
            ws.deps.insert(name(p), deps.filter_map(|d| pkgs.get(d)).map(|d| name(d)).collect());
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

/// See the module docs.
pub fn affected(files: &[String], ws: &Workspace) -> Option<Vec<String>> {
    if files.is_empty() || files.iter().any(|f| MANIFESTS.contains(&f.rsplit('/').next().unwrap_or(""))) {
        return None;
    }
    let mut roots = BTreeSet::new();
    for path in files {
        let readers: BTreeSet<&String> =
            ws.reads.iter().filter(|(_, targets)| targets.iter().any(|t| under(path, t))).map(|(n, _)| n).collect();
        let owner = ws.owner(path);
        if owner.is_none() && readers.is_empty() {
            return None;
        }
        roots.extend(readers.into_iter().cloned());
        roots.extend(owner.map(str::to_string));
    }
    let mut rdeps: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, deps) in &ws.deps {
        for d in deps {
            rdeps.entry(d).or_default().push(name);
        }
    }
    let mut seen = roots.clone();
    let mut stack: Vec<String> = roots.into_iter().collect();
    while let Some(n) = stack.pop() {
        for r in rdeps.get(n.as_str()).into_iter().flatten() {
            if seen.insert((*r).to_string()) {
                stack.push((*r).to_string());
            }
        }
    }
    seen.extend(ws.reads_anything.iter().cloned());
    Some(seen.into_iter().collect())
}

/// `ALL`, or one `<package>\t<has doctests 0|1>` line per affected package. `files` may be
/// repo-relative or absolute.
pub fn report(root: &Path, files: &[String]) -> Res<String> {
    let ws = Workspace::load(root)?;
    let files: Vec<String> = files.iter().map(|f| rel_posix(Path::new(f), root)).collect();
    Ok(match affected(&files, &ws) {
        None => "ALL\n".into(),
        Some(names) => names.iter().map(|n| format!("{n}\t{}\n", u8::from(ws.doctests.get(n) == Some(&true)))).collect(),
    })
}

#[cfg(test)]
mod tests;
