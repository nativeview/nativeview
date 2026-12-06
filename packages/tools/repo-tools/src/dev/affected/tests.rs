use std::collections::BTreeMap;

use super::{affected, normpath, Workspace};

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
        ws.deps.insert(name.into(), Default::default());
        ws.doctests.insert(name.into(), name != "app");
    }
    ws.deps.insert("ui".into(), ["core".to_string()].into());
    ws.deps.insert("app".into(), ["ui".to_string()].into());
    let pkg_dir: BTreeMap<&str, &str> = DIRS.iter().map(|(d, n)| (*n, *d)).collect();
    for (path, text) in sources {
        let name = ws.owner(path).expect("owner").to_string();
        let dir = pkg_dir[name.as_str()];
        ws.add_reads(&name, dir, path, text);
    }
    ws
}

fn run(files: &[&str], sources: &[(&str, &str)]) -> Option<Vec<String>> {
    let files: Vec<String> = files.iter().map(|f| (*f).to_string()).collect();
    affected(&files, &ws(sources))
}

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
fn any_manifest_or_lock_change_selects_all() {
    // Feature unification: a dependency's manifest can change how unrelated packages build.
    for f in ["crates/tool/Cargo.toml", "Cargo.lock", "Cargo.toml"] {
        assert_eq!(run(&[f], &[]), None, "{f}");
    }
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
    assert_eq!(w.reads["gen"], ["crates/tool/templates".to_string()].into());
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
