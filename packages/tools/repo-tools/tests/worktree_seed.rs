//! `nv-repo seed`: a restored seed keeps the seed's mtime only on byte-identical files.

#![cfg(unix)]

mod common;

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{put, run_cmd, tmp, Run, NV_REPO};

const OLD_NS: i64 = 1_700_000_000_123_456_789;

fn git(repo: &Path, args: &[&str]) {
    let r = run_cmd(
        {
            let mut c = Command::new("git");
            c.arg("-C").arg(repo).args(args);
            c
        },
        None,
    );
    assert_eq!(r.code, 0, "git {args:?}: {}", r.stderr);
}

fn mtime(p: &Path) -> i64 {
    let m = std::fs::symlink_metadata(p).expect("lstat");
    m.mtime() * 1_000_000_000 + m.mtime_nsec()
}

fn set_old(p: &Path) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(OLD_NS as u64);
    let f = std::fs::File::options().read(true).open(p).expect("open");
    f.set_times(std::fs::FileTimes::new().set_accessed(t).set_modified(t)).expect("set_times");
}

struct Fixture {
    _dir: tempfile::TempDir,
    seed: PathBuf,
    a: PathBuf,
    b: PathBuf,
}

impl Fixture {
    /// Repo `a` with a fake debug build, and its detached worktree `b` where `changed.rs` differs.
    fn new() -> Self {
        let dir = tmp();
        let root = dir.path().canonicalize().expect("canon");
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).expect("mkdir");
        git(&a, &["init", "-q", "-b", "main"]);
        git(&a, &["config", "user.email", "t@t"]);
        git(&a, &["config", "user.name", "t"]);
        for n in ["same.rs", "changed.rs"] {
            put(&a, n, "v1\n");
            set_old(&a.join(n));
        }
        git(&a, &["add", "-A"]);
        git(&a, &["commit", "-q", "-m", "init"]);
        for part in [".fingerprint", "build", "deps"] {
            std::fs::create_dir_all(a.join("target/debug").join(part)).expect("mkdir");
        }
        put(&a, "target/debug/build/x-1/output", format!("cargo:rustc-link-search={}/target/debug/build/x-1/out\n", a.display()));
        put(&a, "target/debug/deps/libx.rlib", "rlib");
        put(&a, ".git/info/exclude", "target/\n");
        git(&a, &["worktree", "add", "-q", "--detach", b.to_str().expect("utf8")]);
        put(&b, "changed.rs", "v2\n");
        Fixture { seed: root.join("seed"), _dir: dir, a, b }
    }

    fn run(&self, repo: &Path, args: &[&str]) -> Run {
        let mut c = Command::new(NV_REPO);
        c.arg("seed").args(args).current_dir(repo).env("NV_TARGET_SEED_DIR", &self.seed).env("CARGO_TARGET_DIR", repo.join("target"));
        run_cmd(c, None)
    }
}

#[test]
fn save_restore_syncs_only_identical_files_and_retargets_outputs() {
    let f = Fixture::new();
    let r = f.run(&f.a, &["save"]);
    assert_eq!(r.code, 0, "{}", r.all());
    let before = mtime(&f.b.join("changed.rs"));
    assert_ne!(mtime(&f.b.join("same.rs")), OLD_NS);
    let out_mtime = mtime(&f.a.join("target/debug/build/x-1/output"));
    let r = f.run(&f.b, &["restore"]);
    assert_eq!(r.code, 0, "{}", r.all());
    assert_eq!(mtime(&f.b.join("target/debug/build/x-1/output")), out_mtime);
    assert_eq!(mtime(&f.b.join("same.rs")), OLD_NS);
    assert_eq!(mtime(&f.b.join("changed.rs")), before);
    let out = std::fs::read_to_string(f.b.join("target/debug/build/x-1/output")).expect("output");
    assert!(out.contains(&format!("{}/target/debug/build/x-1/out", f.b.display())), "{out}");
    assert!(!out.contains(f.a.to_str().expect("utf8")));
    assert_eq!(std::fs::read_to_string(f.b.join("target/debug/deps/libx.rlib")).expect("rlib"), "rlib");
}

#[test]
fn directory_mtime_follows_its_whole_subtree() {
    let f = Fixture::new();
    put(&f.a, "d/x.rs", "x\n");
    put(&f.a, "e/y.rs", "y\n");
    git(&f.a, &["add", "-A"]);
    git(&f.a, &["commit", "-q", "-m", "dirs"]);
    for d in ["d", "e"] {
        set_old(&f.a.join(d));
    }
    git(&f.b, &["checkout", "-q", "--detach", "main"]);
    put(&f.b, "e/y.rs", "changed\n");
    assert_eq!(f.run(&f.a, &["save"]).code, 0);
    assert_eq!(f.run(&f.b, &["restore"]).code, 0);
    assert_eq!(mtime(&f.b.join("d")), OLD_NS);
    assert_ne!(mtime(&f.b.join("e")), OLD_NS);
}

#[test]
fn restore_leaves_an_existing_build_alone() {
    let f = Fixture::new();
    assert_eq!(f.run(&f.a, &["save"]).code, 0);
    std::fs::create_dir_all(f.b.join("target/debug/.fingerprint")).expect("mkdir");
    put(&f.b, "target/debug/marker", "keep");
    let r = f.run(&f.b, &["restore"]);
    assert_eq!(r.code, 0, "{}", r.all());
    assert!(r.stdout.contains("already has a build"));
    assert!(f.b.join("target/debug/marker").exists());
    assert!(!f.b.join("target/debug/deps").exists());
    // --force replaces it.
    assert_eq!(f.run(&f.b, &["restore", "--force"]).code, 0);
    assert!(f.b.join("target/debug/deps/libx.rlib").exists());
}

#[test]
fn save_refuses_a_dirty_worktree() {
    let f = Fixture::new();
    put(&f.a, "same.rs", "dirty\n");
    let r = f.run(&f.a, &["save"]);
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("dirty"));
    assert!(!f.seed.exists());
}

#[test]
fn restore_and_sync_without_seed_are_noops() {
    let f = Fixture::new();
    assert_eq!(f.run(&f.b, &["restore"]).code, 0);
    assert!(!f.b.join("target").exists());
    assert_eq!(f.run(&f.b, &["sync"]).code, 0);
}

#[test]
fn sync_gives_identical_generated_files_the_seed_mtime() {
    let f = Fixture::new();
    put(&f.a, ".git/info/exclude", "target/\n*.generated.*\n");
    put(&f.a, "gen/x.generated.h", "g\n");
    set_old(&f.a.join("gen/x.generated.h"));
    assert_eq!(f.run(&f.a, &["save"]).code, 0);
    put(&f.b, "gen/x.generated.h", "g\n");
    put(&f.b, "gen/y.generated.h", "new\n");
    assert_eq!(f.run(&f.b, &["sync"]).code, 0);
    assert_eq!(mtime(&f.b.join("gen/x.generated.h")), OLD_NS);
    assert_ne!(mtime(&f.b.join("gen/y.generated.h")), OLD_NS);
}
