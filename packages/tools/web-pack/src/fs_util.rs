//! Cross-platform atomic file replacement utilities shared across `nativeview-web-pack` and
//! downstream tooling (`nativeview-cli`).

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static XDEV_SEQ: AtomicU64 = AtomicU64::new(1);

/// Returns `true` when `src` and `dst` already refer to the exact same existing file (whether
/// lexically equal, aliases such as `dir/../file`, symlinks to the same file, or Unix hardlinks).
fn is_same_existing_file(src: &Path, dst: &Path) -> bool {
    if src == dst {
        return fs::symlink_metadata(src).is_ok();
    }
    if let (Ok(c_src), Ok(c_dst)) = (fs::canonicalize(src), fs::canonicalize(dst))
        && c_src == c_dst
    {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if let (Ok(m_src), Ok(m_dst)) = (fs::metadata(src), fs::metadata(dst))
            && m_src.dev() == m_dst.dev()
            && m_src.ino() == m_dst.ino()
        {
            return true;
        }
    }
    false
}

#[cfg(any(windows, test))]
fn is_replaceable_dst(dst: &Path) -> bool {
    fs::symlink_metadata(dst).is_ok_and(|m| m.is_file() || m.is_symlink())
}

/// Windows-only fallback for `fs::rename` failures where `dst` already exists and cannot be
/// overwritten in place. Strictly verifies `src` is a real file, `dst` is a distinct existing
/// file or symlink (including dangling symlinks), and the error is `PermissionDenied` or
/// `AlreadyExists` — never unlinks `dst` on `NotFound`, directories, or `CrossesDevices`.
#[cfg(windows)]
fn retry_replace_existing(src: &Path, dst: &Path, first_err: &io::Error) -> bool {
    if !matches!(
        first_err.kind(),
        ErrorKind::PermissionDenied | ErrorKind::AlreadyExists
    ) {
        return false;
    }
    if !src.is_file() || !is_replaceable_dst(dst) || is_same_existing_file(src, dst) {
        return false;
    }
    fs::remove_file(dst).is_ok() && fs::rename(src, dst).is_ok()
}

fn xdev_sibling_temp(dst: &Path) -> Option<PathBuf> {
    let name = dst.file_name()?.to_string_lossy();
    let seq = XDEV_SEQ.fetch_add(1, Ordering::Relaxed);
    Some(dst.with_file_name(format!(".{name}.nv-xdev-{}-{seq}.tmp", std::process::id())))
}

/// Cross-device (`EXDEV`) fallback: copies `src` into a unique sibling temp file next to `dst`,
/// atomically renames the sibling into `dst`, and removes `src` only after `dst` is in place.
fn replace_cross_device(src: &Path, dst: &Path) -> io::Result<()> {
    let Some(tmp) = xdev_sibling_temp(dst) else {
        if !is_same_existing_file(src, dst) {
            let _ = fs::remove_file(src);
        }
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            format!("destination '{}' has no file name", dst.display()),
        ));
    };
    if let Err(copy_err) = fs::copy(src, &tmp) {
        let _ = fs::remove_file(&tmp);
        if !is_same_existing_file(src, dst) {
            let _ = fs::remove_file(src);
        }
        return Err(copy_err);
    }
    if let Err(rename_err) = fs::rename(&tmp, dst) {
        #[cfg(windows)]
        if retry_replace_existing(&tmp, dst, &rename_err) {
            let _ = fs::remove_file(src);
            return Ok(());
        }
        let _ = fs::remove_file(&tmp);
        if !is_same_existing_file(src, dst) {
            let _ = fs::remove_file(src);
        }
        return Err(rename_err);
    }
    let _ = fs::remove_file(src);
    Ok(())
}

/// Atomically moves `src` into `dst` (replacing an existing file on both Unix and Windows),
/// falling back to a sibling copy + atomic rename on `ErrorKind::CrossesDevices`.
///
/// Guarantees:
/// - Never unlinks `dst` when `src` is missing or on cross-device errors.
/// - Preserves the file when `src` and `dst` alias the same underlying file (including non-lexical
///   paths such as `dir/../file`).
/// - Cleans up distinct temporary `src` files on failure so scratch files do not leak.
pub fn atomic_replace_file_io(src: &Path, dst: &Path) -> io::Result<()> {
    if is_same_existing_file(src, dst) {
        return Ok(());
    }
    let Err(first_err) = fs::rename(src, dst) else {
        return Ok(());
    };
    if first_err.kind() == ErrorKind::CrossesDevices && src.is_file() {
        return replace_cross_device(src, dst);
    }
    #[cfg(windows)]
    if retry_replace_existing(src, dst, &first_err) {
        return Ok(());
    }
    if !is_same_existing_file(src, dst) {
        let _ = fs::remove_file(src);
    }
    Err(first_err)
}

/// Atomically moves `src` into `dst` (replacing an existing file on both Unix and Windows),
/// returning a formatted error message and cleaning up distinct temporary `src` files on failure.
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
    fn identical_and_non_lexical_same_file_aliases_are_noops_without_deleting_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sub = dir.path().join("sub");
        fs::create_dir_all(&sub).expect("mkdir sub");
        let path = dir.path().join("same.bin");
        fs::write(&path, b"keep-me").expect("write");

        atomic_replace_file(&path, &path).expect("same path noop");
        assert_eq!(fs::read(&path).expect("still intact"), b"keep-me");

        // Non-lexical alias `sub/../same.bin` -> `same.bin` must NOT delete the sole copy!
        let alias = sub.join("..").join("same.bin");
        atomic_replace_file(&alias, &path).expect("non-lexical alias noop");
        assert_eq!(fs::read(&path).expect("still intact after alias"), b"keep-me");

        #[cfg(unix)]
        {
            let link = dir.path().join("same-link.bin");
            std::os::unix::fs::symlink(&path, &link).expect("symlink");
            atomic_replace_file(&link, &path).expect("symlink alias noop");
            assert_eq!(fs::read(&path).expect("still intact after symlink"), b"keep-me");
        }
    }

    #[test]
    fn missing_source_preserves_existing_destination() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dst = dir.path().join("good.bin");
        fs::write(&dst, b"precious-data").expect("write dst");
        let missing_src = dir.path().join(".does-not-exist.tmp");

        let err = atomic_replace_file_io(&missing_src, &dst)
            .expect_err("missing src must return an error");
        assert_eq!(err.kind(), ErrorKind::NotFound);
        assert_eq!(
            fs::read(&dst).expect("existing dst must never be destroyed"),
            b"precious-data"
        );

        let same_missing_err = atomic_replace_file_io(&missing_src, &missing_src)
            .expect_err("identical missing paths must still fail with NotFound");
        assert_eq!(same_missing_err.kind(), ErrorKind::NotFound);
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

    #[test]
    fn cross_device_fallback_replaces_dst_and_cleans_up_on_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dst = dir.path().join("target.bin");
        fs::write(&dst, b"old").expect("write old");
        let src = dir.path().join("other.tmp");
        fs::write(&src, b"new-xdev").expect("write src");

        replace_cross_device(&src, &dst).expect("xdev replace");
        assert!(!src.exists());
        assert_eq!(fs::read(&dst).expect("read replaced"), b"new-xdev");

        // Error path preserves dst and cleans up temp files.
        let src_fail = dir.path().join("fail.tmp");
        fs::write(&src_fail, b"bad").expect("write fail src");
        let bad_dst = dir.path().join("missing-dir").join("target.bin");
        assert!(replace_cross_device(&src_fail, &bad_dst).is_err());
        assert!(!src_fail.exists());
    }

    #[test]
    fn replaceable_dst_accepts_regular_files_and_symlinks_including_dangling_and_rejects_dirs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("regular.bin");
        fs::write(&file, b"ok").expect("write regular");
        let sub = dir.path().join("subdir");
        fs::create_dir(&sub).expect("mkdir sub");
        let missing = dir.path().join("missing.bin");

        assert!(is_replaceable_dst(&file));
        assert!(!is_replaceable_dst(&sub));
        assert!(!is_replaceable_dst(&missing));

        #[cfg(unix)]
        {
            let live_link = dir.path().join("live-link.bin");
            std::os::unix::fs::symlink(&file, &live_link).expect("live symlink");
            assert!(is_replaceable_dst(&live_link));

            let dangling = dir.path().join("dangling-link.bin");
            std::os::unix::fs::symlink(dir.path().join("no-such-target"), &dangling)
                .expect("dangling symlink");
            assert!(is_replaceable_dst(&dangling));

            let src = dir.path().join(".replacement.tmp");
            fs::write(&src, b"fresh-bytes").expect("write src");
            atomic_replace_file(&src, &dangling).expect("replace dangling symlink");
            assert!(!dangling.is_symlink());
            assert_eq!(fs::read(&dangling).expect("read replaced"), b"fresh-bytes");
        }
    }
}
