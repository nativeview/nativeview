//! `scripts/cmake-configure.sh`: a build dir another source tree configured is discarded before
//! configuring, never reused (a shared `$BUILD_ROOT` across worktrees once built and tested the
//! other worktree's host-cxx headers).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::{put, repo_root, run_cmd, tmp, Run};

const LISTS: &str = "cmake_minimum_required(VERSION 3.20)\nproject(probe NONE)\n";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    build: PathBuf,
}

/// `None` (recorded via `nativeview_test_support::skip`) without cmake on PATH.
fn fixture() -> Option<Fixture> {
    if Command::new("cmake").arg("--version").output().is_err() {
        nativeview_test_support::skip("cmake", "cmake not on PATH");
        return None;
    }
    let dir = tmp();
    let root = dir.path().canonicalize().expect("canonical tmp");
    for name in ["worktree-a", "worktree-b"] {
        put(&root, &format!("{name}/CMakeLists.txt"), LISTS);
    }
    let build = root.join("build-root/host-cxx");
    Some(Fixture { _dir: dir, root, build })
}

impl Fixture {
    fn configure(&self, src: &Path) -> Run {
        let helper = repo_root().join("scripts/cmake-configure.sh");
        let mut cmd = Command::new("/bin/bash");
        cmd.arg("-c")
            .arg(format!("set -euo pipefail; source '{}'; cmake_configure \"$1\" \"$2\"", helper.display()))
            .arg("cmake_configure")
            .arg(src)
            .arg(&self.build);
        run_cmd(cmd, None)
    }

    fn home(&self) -> PathBuf {
        let cache = std::fs::read_to_string(self.build.join("CMakeCache.txt")).expect("CMakeCache.txt");
        let home = cache
            .lines()
            .find_map(|l| l.strip_prefix("CMAKE_HOME_DIRECTORY:INTERNAL="))
            .expect("CMAKE_HOME_DIRECTORY");
        Path::new(home).canonicalize().expect("home dir")
    }

    fn marker(&self) -> PathBuf {
        let marker = self.build.join("kept.marker");
        std::fs::write(&marker, "").expect("marker");
        marker
    }

    fn ok(&self, src: &Path) -> Run {
        let out = self.configure(src);
        assert_eq!(out.code, 0, "{}", out.stderr);
        out
    }
}

#[test]
fn fresh_build_dir_is_configured() {
    let Some(f) = fixture() else { return };
    let out = f.ok(&f.root.join("worktree-a"));
    assert_eq!(f.home(), f.root.join("worktree-a"));
    assert!(!out.stderr.contains("discarding"));
}

#[test]
fn same_source_keeps_the_build_dir_also_through_a_symlink() {
    let Some(f) = fixture() else { return };
    f.ok(&f.root.join("worktree-a"));
    let marker = f.marker();
    f.ok(&f.root.join("worktree-a"));
    assert!(marker.exists(), "a build dir of the same source must be reused");
    let link = f.root.join("link-to-a");
    std::os::unix::fs::symlink(f.root.join("worktree-a"), &link).expect("symlink");
    f.ok(&link);
    assert!(marker.exists(), "a symlinked path to the same source is the same tree");
}

#[test]
fn build_dir_of_another_or_a_deleted_worktree_is_discarded() {
    let Some(f) = fixture() else { return };
    f.ok(&f.root.join("worktree-a"));
    let marker = f.marker();
    let out = f.ok(&f.root.join("worktree-b"));
    assert!(out.stderr.contains("discarding it"), "{}", out.stderr);
    assert!(!marker.exists(), "the other worktree's build dir must not be reused");
    assert_eq!(f.home(), f.root.join("worktree-b"));
    std::fs::remove_dir_all(f.root.join("worktree-b")).expect("rm");
    f.ok(&f.root.join("worktree-a"));
    assert_eq!(f.home(), f.root.join("worktree-a"));
}

#[test]
fn cache_without_a_source_dir_is_discarded() {
    let Some(f) = fixture() else { return };
    put(&f.build, "CMakeCache.txt", "# truncated cache\n");
    let out = f.ok(&f.root.join("worktree-b"));
    assert!(out.stderr.contains("<unknown source>"), "{}", out.stderr);
    assert_eq!(f.home(), f.root.join("worktree-b"));
}

#[test]
fn configure_failure_is_returned() {
    let Some(f) = fixture() else { return };
    assert_ne!(f.configure(&f.root.join("missing-source")).code, 0);
}

#[test]
fn no_script_calls_cmake_configure_directly() {
    let re = regex::Regex::new(r"\bcmake\s+-S\b").expect("regex");
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(repo_root().join("scripts")).expect("scripts").flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".sh") || name == "cmake-configure.sh" {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("script");
        for (n, line) in text.lines().enumerate() {
            if re.is_match(line) {
                offenders.push(format!("{name}:{}", n + 1));
            }
        }
    }
    assert!(offenders.is_empty(), "configure through cmake_configure (scripts/cmake-configure.sh): {offenders:?}");
}
