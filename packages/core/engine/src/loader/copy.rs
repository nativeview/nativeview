//! Private-copy dynamic library staging with APFS copy-on-write `fclonefileat` on macOS.
//!
//! On Unix, the per-user staging directory is opened once with `O_DIRECTORY | O_NOFOLLOW |
//! O_CLOEXEC`, verified (`S_ISDIR`, `st_uid == geteuid()`), and tightened via `fchmod(0o700)`.
//! On macOS, regular files on the same APFS volume are cloned copy-on-write via `fclonefileat`
//! (`CLONE_NOFOLLOW | CLONE_NOOWNERCOPY`) and tightened via `fchmodat(0o600, AT_SYMLINK_NOFOLLOW)`;
//! cross-volume / non-APFS filesystems (and non-macOS Unix) fall back to `openat(O_WRONLY |
//! O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0o600)` + `std::io::copy`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::LoaderError;

static STAGED_COPY_SEQ: AtomicU64 = AtomicU64::new(1);

/// Fresh names tried when a stale copy (a crashed process with a recycled pid) holds one.
const MAX_NAME_ATTEMPTS: u32 = 16;

pub(super) fn staging_dir_in(root: &Path, subdir: &str) -> PathBuf {
    #[cfg(unix)]
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    return root.join(format!("{subdir}-{}", unsafe { libc::geteuid() }));
    #[cfg(not(unix))]
    return root.join(subdir);
}

fn split_dylib_name(dylib_path: &Path) -> (&str, &str) {
    let ext = dylib_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or(std::env::consts::DLL_EXTENSION);
    let stem = dylib_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("nv_app");
    (stem, ext)
}

#[cfg(unix)]
fn build_staged_c_name(
    stem: &str,
    label: &str,
    ext: &str,
    seq: u64,
) -> Result<(String, std::ffi::CString), LoaderError> {
    let file_name = format!("{stem}_{label}_{}_{seq}.{ext}", std::process::id());
    if file_name.contains('/') {
        return Err(LoaderError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("staged library filename contains path separator: {file_name}"),
        )));
    }
    let c_name = std::ffi::CString::new(file_name.as_str()).map_err(|_| {
        LoaderError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "staged library filename contains interior NUL",
        ))
    })?;
    Ok((file_name, c_name))
}

#[cfg(target_os = "macos")]
#[derive(Debug)]
pub(super) enum CloneOutcome {
    Cloned(PathBuf),
    Fallback,
}

/// Attempts an APFS copy-on-write clone of an already-opened regular file `src` into verified
/// private `dir_fd`, tightening the cloned entry to `0o600` without following symlinks. Returns
/// [`CloneOutcome::Fallback`] on cross-volume / unsupported filesystems (`EXDEV`, `ENOTSUP`, etc.)
/// or when copied file flags prevent `fchmodat(0o600)`.
#[cfg(target_os = "macos")]
pub(super) fn try_clonefile_into_dir_with_seq(
    src: &std::fs::File,
    dir_fd: &std::os::fd::OwnedFd,
    dir: &Path,
    stem: &str,
    label: &str,
    ext: &str,
    mut next_seq: impl FnMut() -> u64,
) -> Result<CloneOutcome, LoaderError> {
    use std::os::fd::AsRawFd;

    // `<sys/clonefile.h>` option flags (not re-exported by `libc`).
    const CLONE_NOFOLLOW: u32 = 0x0001;
    const CLONE_NOOWNERCOPY: u32 = 0x0002;

    if !src.metadata().map_err(LoaderError::Io)?.is_file() {
        return Ok(CloneOutcome::Fallback);
    }

    let mut attempt = 0u32;
    loop {
        let (file_name, c_name) = build_staged_c_name(stem, label, ext, next_seq())?;
        // SAFETY: `src` is a verified regular-file fd, `dir_fd` is a verified `0o700` directory
        // fd owned by `euid`, and `c_name` is a single NUL-terminated entry name with no `/`.
        let rc = unsafe {
            libc::fclonefileat(
                src.as_raw_fd(),
                dir_fd.as_raw_fd(),
                c_name.as_ptr(),
                CLONE_NOFOLLOW | CLONE_NOOWNERCOPY,
            )
        };
        if rc == 0 {
            // SAFETY: `dir_fd` is our verified private directory fd and `c_name` was just
            // atomically created inside it by `fclonefileat`.
            let chmod_rc = unsafe {
                libc::fchmodat(
                    dir_fd.as_raw_fd(),
                    c_name.as_ptr(),
                    0o600,
                    libc::AT_SYMLINK_NOFOLLOW,
                )
            };
            if chmod_rc == 0 {
                return Ok(CloneOutcome::Cloned(dir.join(file_name)));
            }
            let chmod_err = std::io::Error::last_os_error();
            // SAFETY: `dir_fd` and `c_name` refer to the cloned entry just created above.
            let _ = unsafe { libc::unlinkat(dir_fd.as_raw_fd(), c_name.as_ptr(), 0) };
            if matches!(
                chmod_err.raw_os_error(),
                Some(libc::EPERM | libc::EACCES | libc::ENOTSUP)
            ) {
                return Ok(CloneOutcome::Fallback);
            }
            return Err(LoaderError::Io(chmod_err));
        }

        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::AlreadyExists {
            if attempt + 1 < MAX_NAME_ATTEMPTS {
                attempt += 1;
                continue;
            }
            return Err(LoaderError::Io(err));
        }
        if matches!(
            err.raw_os_error(),
            Some(
                libc::EXDEV
                    | libc::ENOTSUP
                    | libc::EOPNOTSUPP
                    | libc::EINVAL
                    | libc::EPERM
                    | libc::EACCES
                    | libc::EDEADLK
            )
        ) {
            return Ok(CloneOutcome::Fallback);
        }
        return Err(LoaderError::Io(err));
    }
}

/// Copies `dylib_path` into [`staging_dir_in`] under a unique name using the platform fast path
/// (APFS `fclonefileat` on macOS, with automatic fallback to `openat(O_EXCL, 0o600)` + `io::copy`).
pub(super) fn stage_private_copy(
    root: &Path,
    dylib_path: &Path,
    subdir: &str,
    label: &str,
) -> Result<PathBuf, LoaderError> {
    stage_private_copy_impl(root, dylib_path, subdir, label, true)
}

/// Explicit byte-copy fallback path (`openat(O_EXCL, 0o600)` + `io::copy`), shared by both
/// cross-volume/non-APFS fallback and benchmarks/tests comparing `fclonefileat` vs `io::copy`.
pub(super) fn stage_private_copy_io_fallback(
    root: &Path,
    dylib_path: &Path,
    subdir: &str,
    label: &str,
) -> Result<PathBuf, LoaderError> {
    stage_private_copy_impl(root, dylib_path, subdir, label, false)
}

fn stage_private_copy_impl(
    root: &Path,
    dylib_path: &Path,
    subdir: &str,
    label: &str,
    allow_clonefile: bool,
) -> Result<PathBuf, LoaderError> {
    let (stem, ext) = split_dylib_name(dylib_path);
    let dir = staging_dir_in(root, subdir);
    super::reap::reap_stale_once_in_dir(&dir);
    let mut src = std::fs::File::open(dylib_path).map_err(LoaderError::Io)?;

    #[cfg(unix)]
    {
        use std::os::fd::{AsRawFd, FromRawFd};

        let dir_fd = open_private_dir(&dir).map_err(LoaderError::Io)?;
        #[cfg(target_os = "macos")]
        if allow_clonefile
            && let CloneOutcome::Cloned(path) = try_clonefile_into_dir_with_seq(
                &src,
                &dir_fd,
                &dir,
                stem,
                label,
                ext,
                || STAGED_COPY_SEQ.fetch_add(1, Ordering::Relaxed),
            )?
        {
            return Ok(path);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = allow_clonefile;

        let mut attempt = 0u32;
        let (file_name, c_name, mut dst) = loop {
            let seq = STAGED_COPY_SEQ.fetch_add(1, Ordering::Relaxed);
            let (file_name, c_name) = build_staged_c_name(stem, label, ext, seq)?;
            // SAFETY: `dir_fd` is a verified private directory fd and `c_name` is a single
            // NUL-terminated entry name; `mode` is promoted to `c_uint` for C variadic `openat`.
            let fd = unsafe {
                libc::openat(
                    dir_fd.as_raw_fd(),
                    c_name.as_ptr(),
                    libc::O_WRONLY
                        | libc::O_CREAT
                        | libc::O_EXCL
                        | libc::O_NOFOLLOW
                        | libc::O_CLOEXEC,
                    0o600 as libc::c_uint,
                )
            };
            if fd >= 0 {
                // SAFETY: `fd` is a freshly opened, exclusive file descriptor owned by this call.
                let file = unsafe { std::fs::File::from_raw_fd(fd) };
                break (file_name, c_name, file);
            }
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::AlreadyExists && attempt + 1 < MAX_NAME_ATTEMPTS {
                attempt += 1;
            } else {
                return Err(LoaderError::Io(err));
            }
        };
        if let Err(err) = std::io::copy(&mut src, &mut dst).and_then(|_| dst.sync_all()) {
            drop(dst);
            // SAFETY: `dir_fd` and `c_name` refer to the entry just created above.
            let _ = unsafe { libc::unlinkat(dir_fd.as_raw_fd(), c_name.as_ptr(), 0) };
            return Err(LoaderError::Io(err));
        }
        Ok(dir.join(file_name))
    }

    #[cfg(not(unix))]
    {
        let _ = allow_clonefile;
        let dir = ensure_private_dir_non_unix(dir).map_err(LoaderError::Io)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        let mut attempt = 0u32;
        let (copy, mut dst) = loop {
            let seq = STAGED_COPY_SEQ.fetch_add(1, Ordering::Relaxed);
            let copy = dir.join(format!("{stem}_{label}_{}_{seq}.{ext}", std::process::id()));
            match options.open(&copy) {
                Ok(file) => break (copy, file),
                Err(err)
                    if err.kind() == std::io::ErrorKind::AlreadyExists
                        && attempt + 1 < MAX_NAME_ATTEMPTS =>
                {
                    attempt += 1;
                }
                Err(err) => return Err(LoaderError::Io(err)),
            }
        };
        if let Err(err) = std::io::copy(&mut src, &mut dst).and_then(|_| dst.sync_all()) {
            drop(dst);
            let _ = std::fs::remove_file(&copy);
            return Err(LoaderError::Io(err));
        }
        Ok(copy)
    }
}

/// Atomically creates (if absent), opens without following symlinks, verifies (`S_ISDIR` and
/// `st_uid == geteuid()`), and `fchmod(0o700)`s `dir`, returning the pinned directory fd so
/// subsequent `openat` / `fclonefileat` calls cannot race a symlink swap.
#[cfg(unix)]
pub(super) fn open_private_dir(dir: &Path) -> std::io::Result<std::os::fd::OwnedFd> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;

    let c_dir = CString::new(dir.as_os_str().as_bytes()).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "staging dir contains interior NUL")
    })?;
    // SAFETY: `c_dir` is a valid NUL-terminated path; `EEXIST` is handled below via `open`.
    if unsafe { libc::mkdir(c_dir.as_ptr(), 0o700) } != 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(err);
        }
    }
    // SAFETY: `c_dir` is NUL-terminated; `O_DIRECTORY | O_NOFOLLOW` refuses symlinks and files.
    let fd = unsafe {
        libc::open(
            c_dir.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `fd` is a valid newly opened directory descriptor.
    let dir_fd = unsafe { OwnedFd::from_raw_fd(fd) };

    let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `dir_fd` is live and `st` points to writable `libc::stat` storage.
    if unsafe { libc::fstat(dir_fd.as_raw_fd(), st.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `fstat` succeeded and initialized `st`.
    let st = unsafe { st.assume_init() };
    // 32-bit Android (`armv7`, `i686`) types `st_mode` as `u32` and `S_IFMT`/`S_IFDIR` as `u16`.
    #[allow(clippy::useless_conversion)]
    let is_dir = (u32::from(st.st_mode) & u32::from(libc::S_IFMT)) == u32::from(libc::S_IFDIR);
    if !is_dir {
        return Err(std::io::Error::other(format!(
            "staging path {} is not a directory",
            dir.display()
        )));
    }
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    let euid = unsafe { libc::geteuid() };
    if st.st_uid != euid {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("staging dir {} is owned by uid {}, not {euid}", dir.display(), st.st_uid),
        ));
    }
    // SAFETY: `dir_fd` is a verified directory owned by the effective user.
    if unsafe { libc::fchmod(dir_fd.as_raw_fd(), 0o700) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(dir_fd)
}

#[cfg(not(unix))]
fn ensure_private_dir_non_unix(dir: PathBuf) -> std::io::Result<PathBuf> {
    match std::fs::DirBuilder::new().create(&dir) {
        Ok(()) => return Ok(dir),
        Err(err) if err.kind() != std::io::ErrorKind::AlreadyExists => return Err(err),
        Err(_) => {}
    }
    let meta = std::fs::symlink_metadata(&dir)?;
    if !meta.file_type().is_dir() {
        return Err(std::io::Error::other(format!(
            "staging path {} is not a directory",
            dir.display()
        )));
    }
    Ok(dir)
}
