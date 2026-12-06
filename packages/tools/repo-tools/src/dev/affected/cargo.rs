//! What a change to `Cargo.lock` or a `Cargo.toml` does to the build, from the files at the base
//! revision and in the worktree (no second `cargo metadata`, no checkout of the base):
//!
//! - **lock**: every external `[[package]]` entry that is new or changed (version, source,
//!   checksum, dependency list) is a changed package; whatever reaches it through normal or build
//!   edges rebuilds ([`super::affected`] walks the resolved graph).
//! - **member manifest**: a change confined to `dev-dependencies` and test / bench / example
//!   targets touches that member's tests only; any other change (dependencies, features, lib,
//!   package fields) changes the member itself, so its dependents rebuild too.
//! - **root manifest**: `[patch]`, `[replace]`, `[profile]`, `workspace.package`,
//!   `workspace.lints`, `workspace.resolver` and anything else outside `workspace.members` /
//!   `exclude` / `default-members` / `dependencies` / `metadata` changes how everything builds:
//!   all. A changed `workspace.dependencies` entry changes every package of that name.
//!
//! Feature unification is not modelled: a member enabling a new feature of an external crate is
//! a change to that member, not to every other user of the crate (the land verifier's nightly
//! full gate covers that edge).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use toml::{Table, Value};

use super::{CargoFile, Workspace};
use crate::util::{fail, git, Res};

/// What the manifest and lock changes of one diff select.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CargoDelta {
    /// Every package: a workspace-wide setting changed, or the base is unknown.
    pub all: bool,
    /// External packages (`(name, version, source)`) that are new or changed in the lock.
    pub changed_packages: BTreeSet<(String, String, String)>,
    /// Package names (external or member) whose `workspace.dependencies` entry changed.
    pub changed_names: BTreeSet<String>,
    /// Members whose library changed (dependents rebuild).
    pub dirty_members: BTreeSet<String>,
    /// Members whose tests alone changed.
    pub test_members: BTreeSet<String>,
}

/// One `[[package]]` entry of a lock file: `(name, version, source)` -> `(checksum, dependencies)`.
type LockEntries = BTreeMap<(String, String, String), (String, Vec<String>)>;

fn parse(text: &str, what: &str) -> Res<Table> {
    text.parse::<Table>().or_else(|e| fail(format!("{what}: {e}")))
}

fn str_of(t: &Table, key: &str) -> String {
    t.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// The external (`source`-carrying) entries of a lock file.
pub fn lock_entries(text: &str) -> Res<LockEntries> {
    let lock = parse(text, "Cargo.lock")?;
    let mut out = LockEntries::new();
    for pkg in lock.get("package").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_table) {
        let source = str_of(pkg, "source");
        if source.is_empty() {
            continue; // a workspace member: its own manifest says what changed
        }
        let mut deps: Vec<String> =
            pkg.get("dependencies").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
        deps.sort();
        out.insert((str_of(pkg, "name"), str_of(pkg, "version"), source), (str_of(pkg, "checksum"), deps));
    }
    Ok(out)
}

/// External packages that are new or changed between the `base` and `head` lock files.
pub fn changed_lock_packages(base: &str, head: &str) -> Res<BTreeSet<(String, String, String)>> {
    let base = lock_entries(base)?;
    Ok(lock_entries(head)?.into_iter().filter(|(key, value)| base.get(key) != Some(value)).map(|(key, _)| key).collect())
}

/// Top-level keys of a member manifest that only build its tests, benches and examples.
const TEST_ONLY_KEYS: [&str; 5] = ["dev-dependencies", "dev_dependencies", "test", "bench", "example"];

/// `(library part, test-only part)` of a member manifest; `target.<cfg>.dev-dependencies` belongs
/// to the test-only part.
fn split_member(mut t: Table) -> (Table, Table) {
    let mut tests = Table::new();
    for key in TEST_ONLY_KEYS {
        if let Some(v) = t.remove(key) {
            tests.insert(key.into(), v);
        }
    }
    if let Some(Value::Table(targets)) = t.get_mut("target") {
        for (cfg, spec) in targets.iter_mut() {
            let Value::Table(spec) = spec else { continue };
            for key in ["dev-dependencies", "dev_dependencies"] {
                if let Some(v) = spec.remove(key) {
                    tests.insert(format!("target.{cfg}.{key}"), v);
                }
            }
        }
        targets.retain(|_, spec| spec.as_table().is_none_or(|s| !s.is_empty()));
    }
    if t.get("target").and_then(Value::as_table).is_some_and(Table::is_empty) {
        t.remove("target");
    }
    (t, tests)
}

/// How the manifest of member `name` changed: `None` absent before (a new member: dirty) or now.
pub fn member_delta(name: &str, base: Option<&str>, head: Option<&str>, delta: &mut CargoDelta) -> Res<()> {
    let (Some(base), Some(head)) = (base, head) else {
        if head.is_some() {
            delta.dirty_members.insert(name.into());
        }
        return Ok(());
    };
    let (base_lib, base_tests) = split_member(parse(base, name)?);
    let (head_lib, head_tests) = split_member(parse(head, name)?);
    if base_lib != head_lib {
        delta.dirty_members.insert(name.into());
    } else if base_tests != head_tests {
        delta.test_members.insert(name.into());
    }
    Ok(())
}

/// Root manifest keys whose change selects no package by itself (`members` / `exclude` add or drop
/// packages whose own files are in the diff; `dependencies` is compared entry by entry).
const ROOT_LOCAL_KEYS: [&str; 5] = ["members", "exclude", "default-members", "dependencies", "metadata"];

/// The root manifest with the keys [`ROOT_LOCAL_KEYS`] removed from `[workspace]`.
fn root_global(mut t: Table) -> (Table, Table) {
    let mut deps = Table::new();
    if let Some(Value::Table(ws)) = t.get_mut("workspace") {
        if let Some(Value::Table(d)) = ws.remove("dependencies") {
            deps = d;
        }
        for key in ROOT_LOCAL_KEYS {
            ws.remove(key);
        }
    }
    (t, deps)
}

/// The revision a diff's Cargo files are compared with: `explicit`, else `$LAND_BASE`, else the
/// merge base of `HEAD` with the `.pi/land.json` target (an agent's `test_changed`). `None` when
/// none is known, e.g. the land verifier on the target itself without `LAND_BASE`.
pub fn base_rev(root: &Path, explicit: Option<&str>) -> Res<Option<String>> {
    if let Some(base) = explicit.map(str::to_string).or_else(|| std::env::var("LAND_BASE").ok().filter(|b| !b.is_empty())) {
        return Ok(Some(base));
    }
    if std::env::var("LAND_RUNNER").is_ok_and(|r| r == "verifier") {
        return Ok(None);
    }
    let Ok(config) = std::fs::read_to_string(root.join(".pi/land.json")) else { return Ok(None) };
    let config: serde_json::Value = serde_json::from_str(&config).or_else(|e| fail(format!(".pi/land.json: {e}")))?;
    let field = |k: &str, default: &str| config[k].as_str().unwrap_or(default).to_string();
    let (target, remote) = (field("target", "main"), field("remote", "origin"));
    let target = if config["mode"].as_str() == Some("local") { format!("refs/heads/{target}") } else { format!("refs/remotes/{remote}/{target}") };
    Ok(git(root, &["merge-base", "HEAD", &target]).ok().map(|out| String::from_utf8_lossy(&out).trim().to_string()))
}

/// What the Cargo files among `files` changed between `base` ([`base_rev`]) and the worktree.
pub fn delta(root: &Path, files: &[String], ws: &Workspace, base: Option<&str>) -> Res<CargoDelta> {
    let cargo_files: Vec<(&String, CargoFile)> = files.iter().filter_map(|f| Some((f, ws.cargo_file(f)?))).collect();
    let mut delta = CargoDelta::default();
    if cargo_files.is_empty() {
        return Ok(delta);
    }
    let Some(base) = base_rev(root, base)? else {
        delta.all = true;
        return Ok(delta);
    };
    let then = |path: &str| git(root, &["show", &format!("{base}:{path}")]).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    let now = |path: &str| std::fs::read_to_string(root.join(path)).ok();
    for (path, file) in cargo_files {
        match file {
            CargoFile::Lock => match (then(path), now(path)) {
                (Some(base), Some(head)) => delta.changed_packages.extend(changed_lock_packages(&base, &head)?),
                _ => delta.all = true,
            },
            CargoFile::Root => root_delta(then(path).as_deref(), now(path).as_deref(), &mut delta)?,
            CargoFile::Member(name) => member_delta(&name, then(path).as_deref(), now(path).as_deref(), &mut delta)?,
        }
    }
    Ok(delta)
}

/// How the root manifest changed; a missing side means the workspace itself changed: all.
pub fn root_delta(base: Option<&str>, head: Option<&str>, delta: &mut CargoDelta) -> Res<()> {
    let (Some(base), Some(head)) = (base, head) else {
        delta.all = true;
        return Ok(());
    };
    let (base_global, base_deps) = root_global(parse(base, "Cargo.toml")?);
    let (head_global, head_deps) = root_global(parse(head, "Cargo.toml")?);
    if base_global != head_global {
        delta.all = true;
    }
    let names: BTreeSet<&String> = base_deps.keys().chain(head_deps.keys()).collect();
    for name in names {
        if base_deps.get(name) != head_deps.get(name) {
            // `foo = { package = "bar" }` renames: the package is `bar`.
            let spec = head_deps.get(name).or_else(|| base_deps.get(name));
            let package = spec.and_then(Value::as_table).and_then(|s| s.get("package")).and_then(Value::as_str);
            delta.changed_names.insert(package.unwrap_or(name).to_string());
        }
    }
    Ok(())
}
