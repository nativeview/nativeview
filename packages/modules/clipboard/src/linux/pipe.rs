//! Bounded non-blocking pipe reader for Wayland data-offer transfers.

use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, OwnedFd};
use std::time::{Duration, Instant};

use nativeview_host_services::ServiceError;

use crate::linux_proto::MAX_REMOTE_CLIPBOARD_BYTES;

pub(crate) fn read_offer_pipe_bounded(
    read_fd: OwnedFd,
    timeout: Duration,
) -> Result<Vec<u8>, ServiceError> {
    let raw = read_fd.as_raw_fd();
    let mut file = File::from(read_fd);
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    let deadline = Instant::now() + timeout;

    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(ServiceError::IoError(
                "Wayland clipboard read timed out".to_owned(),
            ));
        }
        let rem_ms = deadline
            .saturating_duration_since(now)
            .as_millis()
            .min(i32::MAX as u128) as libc::c_int;
        let mut pfd = libc::pollfd {
            fd: raw,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `pfd` points to a valid stack `pollfd`.
        let rc = unsafe { libc::poll(&raw mut pfd, 1, rem_ms) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(ServiceError::IoError(format!(
                "Wayland clipboard poll failed: {err}"
            )));
        }
        if rc == 0 {
            return Err(ServiceError::IoError(
                "Wayland clipboard read timed out".to_owned(),
            ));
        }
        match file.read(&mut chunk) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                if out.len().saturating_add(n) > MAX_REMOTE_CLIPBOARD_BYTES {
                    return Err(ServiceError::IoError(
                        "Wayland clipboard payload exceeded 64 MiB".to_owned(),
                    ));
                }
                out.extend_from_slice(&chunk[..n]);
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::Interrupted =>
            {
                continue;
            }
            Err(e) => {
                return Err(ServiceError::IoError(format!(
                    "Wayland clipboard pipe read failed: {e}"
                )));
            }
        }
    }
}
