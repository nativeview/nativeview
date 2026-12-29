//! Cross-platform atomic file replacement utilities shared across `nativeview-web-pack` and
//! downstream tooling (`nativeview-cli`).

use std::fs;
use std::io;
use std::path::Path;

#[cfg(windows)]
fn retry_replace_existing(src: &Path, dst: &Path) -> bool {
    dst.exists() && fs::remove_file(dst).is_ok() && fs::rename(src, dst).is_ok()
}

/// Atomically moves `src` into `dst` (replacing an existing file on both Unix and Windows).
///
/// On failure, removes `src` (unless `src == dst`) so temporary sibling files never leak on disk.
pub fn atomic_replace_file_io(src: &Path, dst: &Path) -> io::Result<()> {
    if src == dst {
        return Ok(());
    }
    let Err(first_err) = fs::rename(src, dst) else {
        return Ok(());
    };
    #[cfg(windows)]
    if retry_replace_existing(src, dst) {
        return Ok(());
    }
    let _ = fs::remove_file(src);
    Err(first_err)
}

/// Atomically moves `src` into `dst` (replacing an existing file on both Unix and Windows),
/// returning a formatted error message and removing `src` on failure so temporary files never leak.
pub fn atomic_replace_file(src: &Path, dst: &Path) -> Result<(), String> {
    atomic_replace_file_io(src, dst).map_err(|err| {
        format!(
            "failed to replace '{}' with '{}': {err}",
            dst.display(),
            src.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_new_and_existing_targets_atomically() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dst = dir.path().join("target.bin");

        let src1 = dir.path().join(".tmp-1");
        fs::write(&src1, b"first").expect("write src1");
        atomic_replace_file(&src1, &dst).expect("replace new dst");
        assert!(!src1.exists(), "temp source must be moved away");
        assert_eq!(fs::read(&dst).expect("read first"), b"first");

        let src2 = dir.path().join(".tmp-2");
        fs::write(&src2, b"second").expect("write src2");
        atomic_replace_file(&src2, &dst).expect("overwrite existing dst");
        assert!(!src2.exists(), "temp source must be moved away");
        assert_eq!(fs::read(&dst).expect("read second"), b"second");
    }

    #[test]
    fn identical_src_and_dst_is_noop_without_deleting_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("same.bin");
        fs::write(&path, b"keep-me").expect("write");
        atomic_replace_file(&path, &path).expect("same path noop");
        assert_eq!(fs::read(&path).expect("still intact"), b"keep-me");
    }

    #[test]
    fn failure_cleans_up_temp_source_without_leaking() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join(".tmp-fail");
        fs::write(&src, b"ephemeral").expect("write src");
        let missing_parent_dst = dir.path().join("nonexistent-dir").join("out.bin");

        let err = atomic_replace_file(&src, &missing_parent_dst)
            .expect_err("rename into missing directory must fail");
        assert!(err.contains("failed to replace"), "unexpected error: {err}");
        assert!(!src.exists(), "temp source must be cleaned up on rename error");
    }
}
