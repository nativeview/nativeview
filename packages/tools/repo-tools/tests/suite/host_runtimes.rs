//! `scripts/host-runtimes.sh`: argument handling, toolchain reporting, temp-dir cleanup.

use std::path::Path;
use std::process::Command;

use crate::common::{put, repo_root, run_cmd, tmp, Run};

fn script() -> String {
    repo_root().join("scripts/host-runtimes.sh").display().to_string()
}

/// `bash host-runtimes.sh ARGS` with `TMPDIR=tmpdir` (and `PATH` when given), no `BUILD_ROOT`.
fn run(args: &[&str], tmpdir: &Path, path: Option<&str>) -> Run {
    let mut cmd = Command::new("/bin/bash");
    cmd.arg(script()).args(args).env("TMPDIR", tmpdir).env_remove("BUILD_ROOT");
    if let Some(path) = path {
        cmd.env("PATH", path);
    }
    run_cmd(cmd, None)
}

/// A directory of fake executables that exit 0.
fn fake_tools(root: &Path, names: &[&str]) -> String {
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).expect("bin");
    for name in names {
        put(&bin, name, "#!/bin/sh\nexit 0\n");
        Command::new("chmod").arg("+x").arg(bin.join(name)).status().expect("chmod");
    }
    bin.display().to_string()
}

/// `host_runtime_missing_tool SUITE` with only the fake `names` on PATH.
fn missing(suite: &str, names: &[&str]) -> String {
    let dir = tmp();
    let path = fake_tools(dir.path(), names);
    let mut cmd = Command::new("/bin/bash");
    cmd.arg("-c").arg(format!("source '{}'; PATH='{path}'; host_runtime_missing_tool {suite} || true", script()));
    run_cmd(cmd, None).stdout
}

fn leaked(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .expect("tmpdir")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("nv-host-runtimes."))
        .collect()
}

#[test]
fn unknown_suite_fails_cleanly_and_removes_its_temp_dir() {
    let dir = tmp();
    let out = run(&["cxx", "bogus"], dir.path(), None);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(out.stderr.contains("unknown suite 'bogus'"), "{}", out.stderr);
    assert!(leaked(dir.path()).is_empty(), "temp dir leaked");
}

#[test]
fn suite_names_match_exactly() {
    let dir = tmp();
    for arg in ["cxx swift", "c", "xx", " ts", "all "] {
        let out = run(&[arg], dir.path(), None);
        assert_eq!(out.code, 2, "{arg:?}: {}", out.stderr);
        assert!(out.stderr.contains(&format!("unknown suite '{arg}'")), "{}", out.stderr);
    }
}

#[test]
fn reports_the_actual_missing_binary() {
    assert_eq!(missing("java", &[]), "javac");
    assert_eq!(missing("java", &["javac"]), "java");
    assert_eq!(missing("java", &["javac", "java"]), "");
    assert_eq!(missing("dart", &["dart"]), "node");
    assert_eq!(missing("cxx", &["cmake"]), "ctest");
    assert_eq!(missing("ts", &["node"]), "tsc or npx");
    assert_eq!(missing("ts", &["node", "npx"]), "");
    assert_eq!(missing("nope", &[]), "unknown suite nope");
}

#[test]
fn missing_toolchain_fails_before_running_anything() {
    let dir = tmp();
    // PATH holds only a fake `javac` plus the coreutils the script itself needs.
    let bin = fake_tools(dir.path(), &["javac"]);
    for util in ["mktemp", "rm"] {
        let real = Command::new("/bin/sh").arg("-c").arg(format!("command -v {util}")).output().expect("which");
        let real = String::from_utf8_lossy(&real.stdout).trim().to_string();
        std::os::unix::fs::symlink(real, Path::new(&bin).join(util)).expect("symlink");
    }
    let tmpdir = dir.path().join("t");
    std::fs::create_dir_all(&tmpdir).expect("tmpdir");
    let out = run(&["java"], &tmpdir, Some(&bin));
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(out.stderr.contains("needs 'java'"), "{}", out.stderr);
    assert!(leaked(&tmpdir).is_empty(), "temp dir leaked");
}

#[test]
fn java_sources_survive_spaces_in_paths() {
    let dir = tmp();
    let root = dir.path().join("src dir");
    for name in ["dev nv/A.java", "dev nv/B C.java", "dev nv/notes.txt"] {
        put(&root, name, "class X {}\n");
    }
    let mut cmd = Command::new("/bin/bash");
    cmd.arg("-c").arg(format!("source '{}'; host_runtime_java_sources '{}'", script(), root.display()));
    let out = run_cmd(cmd, None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let mut found: Vec<String> = out
        .stdout
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(|p| Path::new(p).file_name().expect("name").to_string_lossy().into_owned())
        .collect();
    found.sort();
    assert_eq!(found, ["A.java", "B C.java"]);
}

#[test]
fn swift_sources_recurse_subdirectories_and_survive_spaces() {
    let dir = tmp();
    let root = dir.path().join("src dir");
    for name in ["Root.swift", "runtime/Concurrency.swift", "sub dir/My File.swift", "runtime/README.md"] {
        put(&root, name, "public enum X {}\n");
    }
    let mut cmd = Command::new("/bin/bash");
    cmd.arg("-c").arg(format!("source '{}'; host_runtime_swift_sources '{}'", script(), root.display()));
    let out = run_cmd(cmd, None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let mut found: Vec<String> = out
        .stdout
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(|p| Path::new(p).file_name().expect("name").to_string_lossy().into_owned())
        .collect();
    found.sort();
    assert_eq!(found, ["Concurrency.swift", "My File.swift", "Root.swift"]);
}
