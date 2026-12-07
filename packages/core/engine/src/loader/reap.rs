//! Automatic crash-orphan reaping for private staged dynamic libraries (`$TMPDIR/nv-hotswap-*`).
//!
//! Each staged copy embeds its owning process id (`{stem}_{label}_{pid}_{seq}.{ext}`). On normal
//! shutdown [`super::StagedDylib::drop`] unloads and removes its copy; if a host process crashes
//! (`SIGKILL`, abort, power loss), its orphaned copies remain on disk. This module reaps staged
//! files belonging to dead processes once per staging directory per process (and exposes
//! [`reap_stale_staged_copies`] for explicit cleanup).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::staging::staging_dir;

static REAPED_DIRS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Extracts the owning process id from a staged dylib filename `{stem}_{label}_{pid}_{seq}.{ext}`.
/// Returns `None` for any unrelated filename, malformed suffix, or `pid == 0`.
pub(crate) fn parse_staged_pid(file_name: &str) -> Option<u32> {
    if file_name.is_empty() || file_name.contains('/') || file_name.contains('\\') {
        return None;
    }
    let (base, ext) = file_name.rsplit_once('.')?;
    if ext.is_empty() {
        return None;
    }
    let (before_seq, seq_str) = base.rsplit_once('_')?;
    if seq_str.is_empty() || seq_str.parse::<u64>().is_err() {
        return None;
    }
    let (stem_and_label, pid_str) = before_seq.rsplit_once('_')?;
    let (stem, label) = stem_and_label.rsplit_once('_')?;
    if stem.is_empty() || label.is_empty() || pid_str.is_empty() {
        return None;
    }
    let pid = pid_str.parse::<u32>().ok()?;
    (pid > 0).then_some(pid)
}

fn is_process_alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    #[cfg(unix)]
    {
        let Ok(raw_pid) = libc::pid_t::try_from(pid) else {
            return true;
        };
        // SAFETY: `kill(pid, 0)` performs a signal-0 existence check without sending a signal.
        let rc = unsafe { libc::kill(raw_pid, 0) };
        if rc == 0 {
            return true;
        }
        // Only `ESRCH` proves no process with `pid` exists (`EPERM` means it exists under another uid).
        std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }
    #[cfg(not(unix))]
    {
        // On Windows, a DLL mapped by a live process holds an exclusive kernel image lock so
        // `remove_file` fails atomically; unmapped orphans from crashed processes succeed.
        false
    }
}

/// Reaps orphaned staged copies in `dir` at most once per process for each distinct `dir` path.
pub(super) fn reap_stale_once_in_dir(dir: &Path) {
    {
        let mut reaped = REAPED_DIRS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if reaped.iter().any(|p| p == dir) {
            return;
        }
        reaped.push(dir.to_path_buf());
    }
    let _ = reap_stale_in_dir(dir);
}

/// Best-effort cleanup of orphaned staged dylibs left under `staging_dir(subdir)` by processes
/// that exited abnormally. Returns the number of stale files removed.
pub fn reap_stale_staged_copies(subdir: &str) -> usize {
    staging_dir(subdir).map_or(0, |dir| reap_stale_in_dir(&dir))
}

/// Best-effort cleanup of orphaned staged dylibs inside `dir` (never creates `dir`, never follows
/// symlinks, never removes files owned by a live process or unrelated filenames).
pub(crate) fn reap_stale_in_dir(dir: &Path) -> usize {
    #[cfg(unix)]
    {
        reap_stale_in_dir_unix(dir)
    }
    #[cfg(not(unix))]
    {
        reap_stale_in_dir_non_unix(dir)
    }
}

#[cfg(unix)]
fn reap_stale_in_dir_unix(dir: &Path) -> usize {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;

    let Ok(c_dir) = CString::new(dir.as_os_str().as_bytes()) else {
        return 0;
    };
    // SAFETY: `c_dir` is NUL-terminated; `O_DIRECTORY | O_NOFOLLOW` refuses symlinks and files.
    let fd = unsafe {
        libc::open(
            c_dir.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return 0;
    }
    // SAFETY: `fd` is a valid newly opened directory descriptor.
    let dir_fd = unsafe { OwnedFd::from_raw_fd(fd) };

    let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `dir_fd` is live and `st` points to writable `libc::stat` storage.
    if unsafe { libc::fstat(dir_fd.as_raw_fd(), st.as_mut_ptr()) } != 0 {
        return 0;
    }
    // SAFETY: `fstat` succeeded and initialized `st`.
    let st = unsafe { st.assume_init() };
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    let euid = unsafe { libc::geteuid() };
    #[allow(clippy::useless_conversion)]
    let is_dir = (u32::from(st.st_mode) & u32::from(libc::S_IFMT)) == u32::from(libc::S_IFDIR);
    if !is_dir || st.st_uid != euid {
        return 0;
    }

    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let os_name = entry.file_name();
        let Some(name) = os_name.to_str() else {
            continue;
        };
        let Some(pid) = parse_staged_pid(name) else {
            continue;
        };
        if is_process_alive(pid) {
            continue;
        }
        let Ok(c_name) = CString::new(os_name.as_bytes()) else {
            continue;
        };
        let mut entry_st = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: `dir_fd` is a verified private directory fd and `c_name` is a single entry name;
        // `AT_SYMLINK_NOFOLLOW` guarantees symlinks are never followed or mistaken for regular files.
        let stat_ok = unsafe {
            libc::fstatat(
                dir_fd.as_raw_fd(),
                c_name.as_ptr(),
                entry_st.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            ) == 0
        };
        if !stat_ok {
            continue;
        }
        // SAFETY: `fstatat` succeeded and initialized `entry_st`.
        let entry_st = unsafe { entry_st.assume_init() };
        #[allow(clippy::useless_conversion)]
        let is_reg =
            (u32::from(entry_st.st_mode) & u32::from(libc::S_IFMT)) == u32::from(libc::S_IFREG);
        if !is_reg {
            continue;
        }
        // SAFETY: `dir_fd` is our verified directory and `c_name` is a verified regular file entry.
        if unsafe { libc::unlinkat(dir_fd.as_raw_fd(), c_name.as_ptr(), 0) } == 0 {
            removed += 1;
        }
    }
    removed
}

#[cfg(not(unix))]
fn reap_stale_in_dir_non_unix(dir: &Path) -> usize {
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return 0;
    };
    if !meta.file_type().is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_file() {
            continue;
        }
        let os_name = entry.file_name();
        let Some(name) = os_name.to_str() else {
            continue;
        };
        let Some(pid) = parse_staged_pid(name) else {
            continue;
        };
        if !is_process_alive(pid) && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_staged_pid_accepts_valid_and_rejects_malformed_names() {
        assert_eq!(parse_staged_pid("libapp_gen1_12345_1.dylib"), Some(12345));
        assert_eq!(parse_staged_pid("lib_my_app_g2_99_7.so"), Some(99));
        assert_eq!(parse_staged_pid("demo_gen12_42_0.dll"), Some(42));

        assert_eq!(parse_staged_pid(""), None);
        assert_eq!(parse_staged_pid("notes.txt"), None);
        assert_eq!(parse_staged_pid("libapp_gen1_0_1.dylib"), None);
        assert_eq!(parse_staged_pid("libapp_12345_1.dylib"), None);
        assert_eq!(parse_staged_pid("libapp_gen1_abc_1.dylib"), None);
        assert_eq!(parse_staged_pid("libapp_gen1_123_abc.dylib"), None);
        assert_eq!(parse_staged_pid("libapp_gen1_123_1."), None);
        assert_eq!(parse_staged_pid("libapp_gen1_123_1"), None);
        assert_eq!(parse_staged_pid("sub/libapp_gen1_123_1.dylib"), None);
    }

    #[cfg(unix)]
    #[test]
    fn reaps_dead_pid_orphans_while_preserving_live_unrelated_and_symlinks() {
        // Obtain a guaranteed-dead PID by spawning and reaping a trivial child process.
        let mut child = std::process::Command::new("/usr/bin/true")
            .spawn()
            .or_else(|_| std::process::Command::new("sh").args(["-c", ""]).spawn())
            .expect("spawn short-lived child");
        let dead_pid = child.id();
        let _ = child.wait();

        let live_pid = std::process::id();
        let root = std::env::temp_dir().join(format!("nv-reap-test-{live_pid}-{dead_pid}"));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("nv-hotswap");
        std::fs::create_dir_all(&dir).expect("mkdir");

        let orphan = dir.join(format!("libapp_gen1_{dead_pid}_1.dylib"));
        let live = dir.join(format!("libapp_gen1_{live_pid}_2.dylib"));
        let unrelated = dir.join("keep_me.txt");
        let subdir = dir.join(format!("libapp_gen1_{dead_pid}_3.dylib"));
        let outside = root.join("outside.dylib");
        let link = dir.join(format!("libapp_gen1_{dead_pid}_4.dylib"));

        std::fs::write(&orphan, b"stale").expect("write orphan");
        std::fs::write(&live, b"live").expect("write live");
        std::fs::write(&unrelated, b"keep").expect("write unrelated");
        std::fs::create_dir(&subdir).expect("mkdir subdir");
        std::fs::write(&outside, b"outside").expect("write outside");
        std::os::unix::fs::symlink(&outside, &link).expect("symlink");

        let count = reap_stale_in_dir(&dir);
        assert_eq!(count, 1, "only the regular dead-PID staged file should be reaped");
        assert!(!orphan.exists(), "dead-PID orphan must be removed");
        assert!(live.exists(), "live-PID copy must be preserved");
        assert!(unrelated.exists(), "unrelated file must be preserved");
        assert!(subdir.is_dir(), "directory with staged-like name must not be unlinked");
        assert!(link.symlink_metadata().is_ok(), "symlink must never be unlinked or followed");
        assert!(outside.exists(), "symlink target outside dir must stay untouched");

        // Second pass finds nothing left to reap.
        assert_eq!(reap_stale_in_dir(&dir), 0);
        // Non-existent directory returns 0 without creating it.
        let missing = root.join("missing");
        assert_eq!(reap_stale_in_dir(&missing), 0);
        assert!(!missing.exists());

        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[cfg(unix)]
    #[test]
    fn stage_private_copy_auto_reaps_dead_pid_orphan_once() {
        let mut child = std::process::Command::new("/usr/bin/true")
            .spawn()
            .or_else(|_| std::process::Command::new("sh").args(["-c", ""]).spawn())
            .expect("spawn short-lived child");
        let dead_pid = child.id();
        let _ = child.wait();

        let root = std::env::temp_dir().join(format!(
            "nv-auto-reap-test-{}-{dead_pid}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("mkdir root");

        let subdir = "auto-reap";
        // SAFETY: `geteuid` has no preconditions.
        let stage_dir = root.join(format!("{subdir}-{}", unsafe { libc::geteuid() }));
        std::fs::create_dir_all(&stage_dir).expect("mkdir stage_dir");
        let orphan = stage_dir.join(format!("libapp_gen1_{dead_pid}_1.dylib"));
        std::fs::write(&orphan, b"stale").expect("write orphan");

        let src = root.join("libapp.dylib");
        std::fs::write(&src, b"fresh").expect("write src");

        let staged = super::super::staging::stage_private_copy(&root, &src, subdir, "gen1")
            .expect("stage copy");
        assert!(!orphan.exists(), "first stage in dir must auto-reap dead-PID orphan");
        assert!(staged.exists(), "newly staged copy must exist");

        std::fs::remove_dir_all(&root).expect("cleanup");
    }
}
