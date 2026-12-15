//! Atomic temp-file + `fsync` + `rename` + directory `fsync` and iOS `CLASS_C` file protection.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use super::{next_writer_nonce, OutboxError};

/// Apple XNU `fcntl` command `F_SETPROTECTIONCLASS` (`sys/fcntl.h`).
pub const IOS_F_SETPROTECTIONCLASS: core::ffi::c_int = 64;
/// Apple `NSFileProtectionCompleteUntilFirstUserAuthentication` (`CLASS_C = 3`).
pub const IOS_PROTECTION_CLASS_C: core::ffi::c_int = 3;

pub(crate) fn ensure_dir_protected(dir: &Path) -> Result<(), OutboxError> {
    fs::create_dir_all(dir)?;
    #[cfg(target_os = "ios")]
    {
        use std::os::fd::AsRawFd as _;
        let d = File::open(dir)?;
        set_ios_protection_class_c(d.as_raw_fd())?;
    }
    Ok(())
}

pub(crate) fn write_file_atomic_protected(path: &Path, bytes: &[u8]) -> Result<(), OutboxError> {
    let Some(file_name) = path.file_name() else {
        return Err(OutboxError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path must include a filename",
        )));
    };
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        ensure_dir_protected(parent)?;
    }

    let mut created: Option<(PathBuf, File)> = None;
    for _ in 0..32 {
        let nonce = next_writer_nonce();
        let mut tmp_name = std::ffi::OsString::from(".");
        tmp_name.push(file_name);
        tmp_name.push(format!(".{nonce:08x}.tmp"));
        let tmp = path.with_file_name(tmp_name);
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => {
                created = Some((tmp, f));
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(OutboxError::Io(e)),
        }
    }
    let Some((tmp, file)) = created else {
        return Err(OutboxError::Io(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "failed to allocate unique temp file",
        )));
    };

    let write_res = {
        let mut file = file;
        // On iOS, set `CLASS_C` (`UntilFirstUserAuthentication`) BEFORE writing bytes.
        (|| -> io::Result<()> {
            #[cfg(target_os = "ios")]
            {
                use std::os::fd::AsRawFd as _;
                set_ios_protection_class_c(file.as_raw_fd())?;
            }
            file.write_all(bytes)?;
            file.sync_all()?;
            Ok(())
        })()
    };

    if let Err(e) = write_res.and_then(|()| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(OutboxError::Io(e));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        sync_dir(parent)?;
    }
    Ok(())
}

pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        // Universal POSIX errno codes for filesystems that disallow directory `fsync`.
        const EPERM: i32 = 1;
        const EBADF: i32 = 9;
        const EINVAL: i32 = 22;

        let d = File::open(dir)?;
        match d.sync_all() {
            Ok(()) => Ok(()),
            Err(e) if matches!(e.raw_os_error(), Some(EPERM | EBADF | EINVAL)) => Ok(()),
            Err(e) => Err(e),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

#[cfg(target_os = "ios")]
fn set_ios_protection_class_c(fd: core::ffi::c_int) -> io::Result<()> {
    unsafe extern "C" {
        fn fcntl(fd: core::ffi::c_int, cmd: core::ffi::c_int, ...) -> core::ffi::c_int;
    }
    // SAFETY: `fd` is a valid open file descriptor owned by the caller; `F_SETPROTECTIONCLASS`
    // takes a single `c_int` protection class argument on Apple XNU kernels.
    let rc = unsafe { fcntl(fd, IOS_F_SETPROTECTIONCLASS, IOS_PROTECTION_CLASS_C) };
    if rc == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
