//! Low-level X11 property I/O and bounded event-polling helpers for [`super::x11`].

use std::os::fd::AsRawFd;
use std::time::Instant;

use nativeview_host_services::ServiceError;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, Window};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

use crate::linux_proto::MAX_REMOTE_CLIPBOARD_BYTES;
use crate::spec::ClipboardFormat;

pub(crate) struct Atoms {
    pub(crate) clipboard: Atom,
    pub(crate) utf8_string: Atom,
    pub(crate) text_plain_utf8: Atom,
    pub(crate) text_plain: Atom,
    pub(crate) string: Atom,
    pub(crate) text_html: Atom,
    pub(crate) text_rtf: Atom,
    pub(crate) app_rtf: Atom,
    pub(crate) image_png: Atom,
    pub(crate) text_uri_list: Atom,
    pub(crate) targets: Atom,
    pub(crate) incr: Atom,
    pub(crate) property: Atom,
}

impl Atoms {
    pub(crate) fn intern(conn: &RustConnection) -> Result<Self, ServiceError> {
        let intern_one = |name: &[u8]| -> Result<Atom, ServiceError> {
            Ok(conn
                .intern_atom(false, name)
                .map_err(|e| x11_io("intern_atom", e))?
                .reply()
                .map_err(|e| x11_io("intern_atom reply", e))?
                .atom)
        };
        Ok(Self {
            clipboard: intern_one(b"CLIPBOARD")?,
            utf8_string: intern_one(b"UTF8_STRING")?,
            text_plain_utf8: intern_one(b"text/plain;charset=utf-8")?,
            text_plain: intern_one(b"text/plain")?,
            string: Atom::from(AtomEnum::STRING),
            text_html: intern_one(b"text/html")?,
            text_rtf: intern_one(b"text/rtf")?,
            app_rtf: intern_one(b"application/rtf")?,
            image_png: intern_one(b"image/png")?,
            text_uri_list: intern_one(b"text/uri-list")?,
            targets: intern_one(b"TARGETS")?,
            incr: intern_one(b"INCR")?,
            property: intern_one(b"NV_CLIPBOARD_DATA")?,
        })
    }

    pub(crate) fn format_for_atom(&self, atom: Atom) -> Option<ClipboardFormat> {
        if atom == self.utf8_string
            || atom == self.text_plain_utf8
            || atom == self.text_plain
            || atom == self.string
        {
            Some(ClipboardFormat::PlainText)
        } else if atom == self.text_html {
            Some(ClipboardFormat::Html)
        } else if atom == self.text_rtf || atom == self.app_rtf {
            Some(ClipboardFormat::Rtf)
        } else if atom == self.image_png {
            Some(ClipboardFormat::ImagePng)
        } else if atom == self.text_uri_list {
            Some(ClipboardFormat::FileList)
        } else {
            None
        }
    }
}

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
    let reply = conn
        .get_property(
            true,
            window,
            property,
            AtomEnum::ANY,
            0,
            (MAX_REMOTE_CLIPBOARD_BYTES / 4) as u32,
        )
        .map_err(|e| x11_io("get_property", e))?
        .reply()
        .map_err(|e| x11_io("get_property reply", e))?;
    if reply.bytes_after > 0 {
        return Err(ServiceError::IoError(
            "X11 clipboard property exceeded 64 MiB limit".to_owned(),
        ));
    }
    Ok(reply)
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
