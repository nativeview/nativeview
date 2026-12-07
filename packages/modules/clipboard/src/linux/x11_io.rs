//! Low-level X11 property I/O and bounded event-polling helpers for [`super::x11`].

use std::os::fd::AsRawFd;
use std::time::Instant;

use nativeview_host_services::ServiceError;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, Window};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

use crate::linux_proto::MAX_REMOTE_CLIPBOARD_BYTES;

pub(crate) fn x11_io<E: core::fmt::Display>(ctx: &str, err: E) -> ServiceError {
    ServiceError::IoError(format!("X11 {ctx}: {err}"))
}

pub(crate) fn get_clipboard_owner(
    conn: &RustConnection,
    clipboard: Atom,
) -> Result<Window, ServiceError> {
    Ok(conn
        .get_selection_owner(clipboard)
        .map_err(|e| x11_io("get_selection_owner", e))?
        .reply()
        .map_err(|e| x11_io("get_selection_owner reply", e))?
        .owner)
}

pub(crate) fn read_deleted_property(
    conn: &RustConnection,
    window: Window,
    property: Atom,
) -> Result<x11rb::protocol::xproto::GetPropertyReply, ServiceError> {
    conn.get_property(
        true,
        window,
        property,
        AtomEnum::ANY,
        0,
        (MAX_REMOTE_CLIPBOARD_BYTES / 4) as u32,
    )
    .map_err(|e| x11_io("get_property", e))?
    .reply()
    .map_err(|e| x11_io("get_property reply", e))
}

pub(crate) fn wait_x11_event_until(
    conn: &RustConnection,
    deadline: Instant,
) -> Result<Option<Event>, ServiceError> {
    loop {
        if let Some(ev) = conn
            .poll_for_event()
            .map_err(|e| ServiceError::IoError(format!("X11 poll_for_event: {e}")))?
        {
            return Ok(Some(ev));
        }
        let now = Instant::now();
        if now >= deadline {
            return Ok(None);
        }
        let rem_ms = deadline
            .saturating_duration_since(now)
            .as_millis()
            .min(i32::MAX as u128) as libc::c_int;
        let mut pfd = libc::pollfd {
            fd: conn.stream().as_raw_fd(),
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
            return Err(ServiceError::IoError(format!("X11 poll failed: {err}")));
        }
        if rc == 0 {
            return Ok(None);
        }
        if (pfd.revents & (libc::POLLERR | libc::POLLHUP)) != 0 {
            return Err(ServiceError::IoError("X11 connection closed".to_owned()));
        }
    }
}
