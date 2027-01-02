use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use super::cargo::{changed_lock_packages, delta, member_delta, root_delta, CargoDelta};
use super::{affected, external_key, normpath, CargoFile, Workspace};

const DIRS: [(&str, &str); 6] = [
    ("crates/core", "core"),
    ("crates/ui", "ui"),
    ("crates/app", "app"),
    ("crates/tool", "tool"),
    ("crates/core/nested", "nested"),
    ("crates/gen", "gen"),
];

fn ws(sources: &[(&str, &str)]) -> Workspace {
    let mut ws = Workspace::default();
    for (dir, name) in DIRS {
        ws.dirs.insert(dir.into(), name.into());
        ws.keys.entry(name.into()).or_default().insert(name.into());
        ws.doctests.insert(name.into(), name != "app");
    }
    ws.add_edge("ui", "core", false);
    ws.add_edge("app", "ui", false);
    let pkg_dir: BTreeMap<&str, &str> = DIRS.iter().map(|(d, n)| (*n, *d)).collect();
    for (path, text) in sources {
        let name = ws.owner(path).expect("owner").to_string();
        let dir = pkg_dir[name.as_str()];
        ws.add_reads(&name, dir, path, text);
    }
    ws
}

fn run(files: &[&str], sources: &[(&str, &str)]) -> Option<Vec<String>> {
    run_with(files, &ws(sources), &CargoDelta::default())
}

fn run_with(files: &[&str], ws: &Workspace, cargo: &CargoDelta) -> Option<Vec<String>> {
    let files: Vec<String> = files.iter().map(|f| (*f).to_string()).collect();
    affected(&files, ws, cargo)
}

const REG: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// [`ws`] plus external crates: `core` uses `serde 1.0.1` (normal, through `serde_core`), `tool`
/// dev-depends on `criterion`, `gen` builds with `cc`, and `tool` dev-depends on `core`.
fn ws_with_externals() -> Workspace {
    let mut w = ws(&[]);
    let serde = external_key("serde", "1.0.1", REG);
    let serde_core = external_key("serde_core", "1.0.1", REG);
    for (from, to, dev) in [
        ("core", serde.as_str(), false),
        (serde.as_str(), serde_core.as_str(), false),
        ("tool", "criterion 0.8.0 r", true),
        ("gen", "cc 1.2.0 r", false),
        ("tool", "core", true),
    ] {
        w.add_edge(from, to, dev);
    }
    for key in [&serde, &serde_core] {
        w.keys.entry(key.split(' ').next().unwrap_or_default().into()).or_default().insert(key.clone());
    }
    w
}

fn lock(entries: &[(&str, &str, &str, &[&str])]) -> String {
    let mut out = String::from("version = 4\n");
    for (name, version, source, deps) in entries {
        out += &format!("\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n");
        if !source.is_empty() {
            out += &format!("source = \"{source}\"\nchecksum = \"{name}{version}\"\n");
        }
        let deps: Vec<String> = deps.iter().map(|d| format!("\"{d}\"")).collect();
        out += &format!("dependencies = [{}]\n", deps.join(", "));
    }
    out
}

const MEMBER: &str = "[package]\nname = \"ui\"\nversion = \"0.1.0\"\n\n[dependencies]\ncore = { path = \"../core\" }\n\n[dev-dependencies]\ntempfile = \"3\"\n";

fn some(names: &[&str]) -> Option<Vec<String>> {
    Some(names.iter().map(|n| (*n).to_string()).collect())
}

#[test]
fn reverse_dependency_closure() {
    assert_eq!(run(&["crates/core/src/lib.rs"], &[]), some(&["app", "core", "ui"]));
    assert_eq!(run(&["crates/app/tests/t.rs"], &[]), some(&["app"]));
    assert_eq!(run(&["crates/tool/src/x.rs", "crates/ui/src/a.rs"], &[]), some(&["app", "tool", "ui"]));
}

#[test]
fn deepest_package_owns_a_file() {
    assert_eq!(run(&["crates/core/nested/src/lib.rs"], &[]), some(&["nested"]));
}

#[test]
fn cargo_files_are_the_lock_the_root_and_member_manifests() {
    let w = ws(&[]);
    assert_eq!(w.cargo_file("Cargo.lock"), Some(CargoFile::Lock));
    assert_eq!(w.cargo_file("Cargo.toml"), Some(CargoFile::Root));
    assert_eq!(w.cargo_file("crates/ui/Cargo.toml"), Some(CargoFile::Member("ui".into())));
    // A fixture manifest inside a member is an ordinary file of that member.
    assert_eq!(w.cargo_file("crates/ui/tests/fixture/Cargo.toml"), None);
    assert_eq!(run(&["crates/ui/tests/fixture/Cargo.toml"], &[]), some(&["app", "ui"]));
}

#[test]
fn workspace_wide_settings_select_all() {
    for f in ["rust-toolchain.toml", ".cargo/config.toml", "clippy.toml"] {
        assert_eq!(run(&[f], &[]), None, "{f}");
    }
    let all = CargoDelta { all: true, ..CargoDelta::default() };
    assert_eq!(run_with(&["Cargo.toml"], &ws(&[]), &all), None);
}

#[test]
fn dev_dependency_change_selects_only_the_owner() {
    let mut d = CargoDelta::default();
    let dev_only = MEMBER.replace("tempfile = \"3\"", "tempfile = \"3\"\ncriterion = \"0.8\"");
    member_delta("ui", Some(MEMBER), Some(&dev_only), &mut d).expect("delta");
    assert_eq!((d.dirty_members.len(), d.test_members.len()), (0, 1));
    // The lock gains criterion, which only `tool` (dev) already used: `tool`'s tests rebuild.
    d.changed_packages.insert(("criterion".into(), "0.8.0".into(), "r".into()));
    assert_eq!(run_with(&["crates/ui/Cargo.toml", "Cargo.lock"], &ws_with_externals(), &d), some(&["tool", "ui"]));
    // `target.<cfg>.dev-dependencies` and test targets are test-only too.
    let mut d = CargoDelta::default();
    let target_dev = format!("{MEMBER}\n[target.'cfg(unix)'.dev-dependencies]\nlibc = \"0.2\"\n\n[[test]]\nname = \"t\"\n");
    member_delta("ui", Some(MEMBER), Some(&target_dev), &mut d).expect("delta");
    assert_eq!(d, CargoDelta { test_members: ["ui".to_string()].into(), ..CargoDelta::default() });
}

#[test]
fn normal_dependency_on_a_leaf_selects_the_leaf_and_its_dependents() {
    let mut d = CargoDelta::default();
    let added = MEMBER.replace("[dependencies]\n", "[dependencies]\nitoa = \"1\"\n");
    member_delta("ui", Some(MEMBER), Some(&added), &mut d).expect("delta");
    let base = lock(&[("ui", "0.1.0", "", &["core"])]);
    let head = lock(&[("ui", "0.1.0", "", &["core", "itoa"]), ("itoa", "1.0.0", REG, &[])]);
    d.changed_packages = changed_lock_packages(&base, &head).expect("lock");
    assert_eq!(d.changed_packages, [("itoa".to_string(), "1.0.0".to_string(), REG.to_string())].into());
    // `itoa` is new: nothing else reaches it; `ui` changed, so `app` (normal) rebuilds.
    assert_eq!(run_with(&["crates/ui/Cargo.toml", "Cargo.lock"], &ws_with_externals(), &d), some(&["app", "ui"]));
    // A feature or package-field change is a library change too.
    let mut d = CargoDelta::default();
    member_delta("ui", Some(MEMBER), Some(&format!("{MEMBER}\n[features]\nfast = []\n")), &mut d).expect("delta");
    assert_eq!(d.dirty_members, ["ui".to_string()].into());
}

#[test]
fn version_bump_of_a_shared_crate_selects_everything_reaching_it() {
    let base = lock(&[("serde", "1.0.1", REG, &["serde_core"]), ("serde_core", "1.0.1", REG, &[]), ("cc", "1.2.0", REG, &[])]);
    let head = lock(&[("serde", "1.0.1", REG, &["serde_core"]), ("serde_core", "1.0.2", REG, &[]), ("cc", "1.2.0", REG, &[])]);
    let changed = changed_lock_packages(&base, &head).expect("lock");
    assert_eq!(changed, [("serde_core".to_string(), "1.0.2".to_string(), REG.to_string())].into());
    // The graph is the worktree's: `serde 1.0.1` now resolves to `serde_core 1.0.2`.
    let mut w = ws_with_externals();
    w.add_edge(&external_key("serde", "1.0.1", REG), &external_key("serde_core", "1.0.2", REG), false);
    let d = CargoDelta { changed_packages: changed, ..CargoDelta::default() };
    // serde_core -> serde -> core -> ui -> app (normal); `tool` dev-depends on `core`: tests only.
    assert_eq!(run_with(&["Cargo.lock"], &w, &d), some(&["app", "core", "tool", "ui"]));
    // Unchanged lock: nothing.
    assert_eq!(changed_lock_packages(&base, &base).expect("lock").len(), 0);
}

#[test]
fn dev_edges_do_not_propagate() {
    // `tool` dev-depends on `core`; a package depending on `tool` does not see `core`.
    let mut w = ws_with_externals();
    w.dirs.insert("crates/cli".into(), "cli".into());
    w.add_edge("cli", "tool", false);
    let none = CargoDelta::default();
    assert_eq!(run_with(&["crates/core/src/lib.rs"], &w, &none), some(&["app", "core", "tool", "ui"]));
    assert_eq!(run_with(&["crates/tool/src/lib.rs"], &w, &none), some(&["cli", "tool"]));
    // An edge declared both normal and dev is normal.
    w.add_edge("cli", "core", true);
    w.add_edge("cli", "core", false);
    assert!(!w.rdeps["core"]["cli"]);
}

#[test]
fn root_manifest_changes() {
    let base = "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.dependencies]\nserde = \"1\"\ncc = \"1\"\nfoo = { package = \"bar\", version = \"1\" }\n\n[profile.dev]\nopt-level = 0\n";
    let mut d = CargoDelta::default();
    root_delta(Some(base), Some(&base.replace("opt-level = 0", "opt-level = 1")), &mut d).expect("profile");
    assert!(d.all, "[profile] is workspace-wide");
    let mut d = CargoDelta::default();
    let bumped = base.replace("serde = \"1\"", "serde = { version = \"1\", features = [\"derive\"] }").replace("bar\", version = \"1\"", "bar\", version = \"2\"");
    root_delta(Some(base), Some(&bumped), &mut d).expect("deps");
    assert!(!d.all);
    assert_eq!(d.changed_names, ["bar".to_string(), "serde".to_string()].into());
    // A changed workspace dependency selects every package of that name and what reaches it.
    assert_eq!(run_with(&["Cargo.toml"], &ws_with_externals(), &d), some(&["app", "core", "tool", "ui"]));
    let mut d = CargoDelta::default();
    root_delta(Some(base), Some(&base.replace("crates/*", "crates/*\", \"tools/*")), &mut d).expect("members");
    assert_eq!(d, CargoDelta::default(), "new members bring their own files");
    let mut d = CargoDelta::default();
    root_delta(None, Some(base), &mut d).expect("new root");
    assert!(d.all);
}

/// `delta` against a real git base: the root, a member and the lock compared with `HEAD`.
#[test]
fn delta_compares_the_worktree_with_the_base_revision() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let sh = |args: &[&str]| {
        let ok = Command::new("git").arg("-C").arg(root).args(args).output().expect("git").status.success();
        assert!(ok, "git {args:?}");
    };
    let put = |path: &str, text: &str| {
        let p = root.join(path);
        std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
        std::fs::write(p, text).expect("write");
    };
    put("Cargo.toml", "[workspace]\nmembers = [\"crates/ui\"]\n");
    put("crates/ui/Cargo.toml", MEMBER);
    put("Cargo.lock", &lock(&[("ui", "0.1.0", "", &["core"])]));
    sh(&["init", "-q"]);
    sh(&["add", "."]);
    sh(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "base"]);
    put("crates/ui/Cargo.toml", &MEMBER.replace("tempfile = \"3\"", "tempfile = \"3\"\nitoa = \"1\""));
    put("Cargo.lock", &lock(&[("ui", "0.1.0", "", &["core", "itoa"]), ("itoa", "1.0.0", REG, &[])]));
    let w = ws(&[]);
    let files: Vec<String> = ["Cargo.lock", "crates/ui/Cargo.toml", "crates/ui/src/lib.rs"].map(String::from).to_vec();
    let d = delta(Path::new(root), &files, &w, Some("HEAD")).expect("delta");
    assert!(!d.all);
    assert_eq!(d.test_members, ["ui".to_string()].into());
    assert_eq!(d.changed_packages.len(), 1);
    // An unknown base revision cannot be compared with: all.
    assert!(delta(Path::new(root), &files, &w, Some("no-such-rev")).expect("delta").all);
    // No Cargo file in the diff: no base needed.
    assert_eq!(delta(Path::new(root), &files[2..], &w, None).expect("delta"), CargoDelta::default());
}

#[test]
fn files_outside_every_package_and_no_files_select_all() {
    assert_eq!(run(&["docs/architecture.md", "crates/ui/src/a.rs"], &[]), None);
    assert_eq!(run(&["crates/README.md"], &[]), None);
    assert_eq!(run(&[], &[]), None);
}

#[test]
fn cross_package_reads_select_the_reader_and_its_dependents() {
    let sources = [
        // runtime read relative to the manifest dir, as tests and build scripts do
        ("crates/tool/tests/spec.rs", r#"let s = read("../core/src/spec.rs");"#),
        // compile-time read relative to the source file
        ("crates/ui/src/lib.rs", r#"const H: &str = include_str!("../../tool/data/h.txt");"#),
        // a package-local read is no cross-package edge
        ("crates/app/src/lib.rs", r#"#![doc = include_str!("../README.md")]"#),
    ];
    assert_eq!(run(&["crates/core/src/spec.rs"], &sources), some(&["app", "core", "tool", "ui"]));
    assert_eq!(run(&["crates/tool/data/h.txt"], &sources), some(&["app", "tool", "ui"]));
    assert_eq!(run(&["crates/app/README.md"], &sources), some(&["app"]));
}

#[test]
fn reads_outside_every_package_count_as_readers() {
    let sources =
        [("crates/gen/tests/docs.rs", r#"let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/content/{page}.md");"#)];
    assert_eq!(run(&["docs/content/a.md"], &[]), None);
    assert_eq!(run(&["docs/content/a.md"], &sources), some(&["gen"]));
}

#[test]
fn escaped_and_templated_literals_keep_their_path() {
    let w = ws(&[("crates/gen/build.rs", r#"println!("cargo:rerun-if-changed=../tool/templates\n");"#)]);
    assert_eq!(w.reads["gen"], [("crates/tool/templates".to_string(), true)].into());
}

#[test]
fn test_reads_select_the_reader_alone() {
    let sources = [
        // test data in a source file's `#[cfg(test)]` part, and a test file's fixture read
        ("crates/core/src/toml.rs", "pub fn parse() {}\n#[cfg(test)]\nmod tests { const T: &str = \"workspace = \\\"../tool\\\"\"; }"),
        ("crates/ui/tests/golden.rs", r#"const G: &str = include_str!("../../tool/golden.txt");"#),
        // library code before the tests: compiled in, so `core`'s dependents rebuild
        ("crates/core/src/lib.rs", r#"pub const SPEC: &str = include_str!("../../gen/spec.txt");"#),
    ];
    let w = ws(&sources);
    assert_eq!(w.reads["core"], [("crates/gen/spec.txt".to_string(), true), ("crates/tool".to_string(), false)].into());
    assert_eq!(run(&["crates/tool/src/x.rs"], &sources), some(&["core", "tool"]));
    assert_eq!(run(&["crates/tool/golden.txt"], &sources), some(&["core", "tool", "ui"]));
    assert_eq!(run(&["crates/gen/spec.txt"], &sources), some(&["app", "core", "gen", "ui"]));
}

#[test]
fn a_name_refused_for_its_dots_is_not_a_path_up() {
    let reads_anything = |src| ws(&[("crates/gen/tests/t.rs", src)]).reads_anything.contains("gen");
    for src in [r#"let bad = name.contains("..");"#, r#"url.split('/').any(|seg| seg == "..")"#] {
        assert!(!reads_anything(src), "{src}");
    }
    for src in [
        r#"let root = dir.join("..");"#,
        r#"let root = Path::new(env!("CARGO_MANIFEST_DIR")).components().chain(up("..")).collect();"#,
    ] {
        assert!(reads_anything(src), "{src}");
    }
}

#[test]
fn computed_repo_paths_select_the_reader_on_any_change() {
    let walk = [("crates/gen/tests/walk.rs", r#"let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();"#)];
    assert_eq!(run(&["crates/core/src/x.rs"], &walk), some(&["app", "core", "gen", "ui"]));
    let named = [("crates/gen/tests/walk.rs", "let root = workspace_root();")];
    assert_eq!(run(&["crates/app/src/x.rs"], &named), some(&["app", "gen"]));
}

#[test]
fn doctest_flag_marks_packages_with_doctest_libs() {
    let w = ws(&[]);
    assert!(!w.doctests["app"]);
    assert!(w.doctests["core"]);
}

#[test]
fn normpath_matches_posix() {
    for (input, want) in [("a/./b/../c", "a/c"), ("../x", "../x"), ("a/../../x", "../x"), ("", "."), ("a/..", ".")] {
        assert_eq!(normpath(input), want, "{input}");
    }
}
