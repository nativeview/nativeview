//! `RepoIndex`'s tracked-file listing during a conflicted merge or rebase.

use std::path::Path;
use std::process::Command;

use nativeview_arch_invariants::repo_index::git_tracked_files;

fn git(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs")
        .status
        .success()
}

/// An unmerged path has one index entry per conflict stage (base, ours, theirs); it is still one
/// tracked file, so its production LOC counts once.
#[test]
fn unmerged_paths_are_listed_once() {
    let dir = std::env::temp_dir().join(format!("nv-tracked-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let write = |content: &str| std::fs::write(dir.join("a.rs"), content).expect("write a.rs");
    assert!(git(&dir, &["init", "-q"]));
    write("fn a() {}\n");
    std::fs::write(dir.join("b.rs"), "fn b() {}\n").expect("write b.rs");
    assert!(git(&dir, &["add", "."]) && git(&dir, &["commit", "-qm", "base"]));
    assert!(git(&dir, &["checkout", "-qb", "theirs"]));
    write("fn theirs() {}\n");
    assert!(git(&dir, &["commit", "-qam", "theirs"]) && git(&dir, &["checkout", "-q", "main"]));
    write("fn ours() {}\n");
    assert!(git(&dir, &["commit", "-qam", "ours"]));
    assert!(!git(&dir, &["merge", "-q", "theirs"]), "the merge conflicts");

    let stages = Command::new("git").args(["ls-files", "-u"]).current_dir(&dir).output().expect("git ls-files -u");
    assert_eq!(String::from_utf8_lossy(&stages.stdout).lines().count(), 3, "a.rs is unmerged in three stages");
    assert_eq!(git_tracked_files(&dir), ["a.rs", "b.rs"]);
    let _ = std::fs::remove_dir_all(&dir);
}
