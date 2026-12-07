//! Linux clipboard coordinator dispatching to Wayland (`wl_data_device_manager`) or X11 (`x11rb`).

use core::ffi::c_void;
use std::os::fd::{FromRawFd, OwnedFd, RawFd};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use nativeview_host_services::ServiceError;

use super::wayland::WaylandClipboard;
use super::x11::X11Clipboard;
use crate::native::NativeDisplayHandle;
use crate::spec::{ClipboardFormat, RichClipboardPayload};

pub(crate) type ReplySlot<T> = Arc<(Mutex<Option<T>>, Condvar)>;

pub(crate) fn create_nonblocking_pipe() -> Result<(OwnedFd, OwnedFd), ServiceError> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: `fds` is a valid 2-int array for `pipe2`.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
        return Err(ServiceError::IoError("Linux clipboard pipe2 failed".to_owned()));
    }
    // SAFETY: `pipe2` returned 0, so both descriptors are newly opened and uniquely owned.
    unsafe { Ok((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))) }
}

pub(crate) fn drain_pipe(fd: RawFd) {
    let mut buf = [0u8; 64];
    loop {
        // SAFETY: `fd` is a valid non-blocking pipe read end.
        if unsafe { libc::read(fd, buf.as_mut_ptr().cast::<c_void>(), buf.len()) } <= 0 {
            break;
        }
    }
}

pub(crate) fn notify_wake_pipe(fd: RawFd) {
    let byte = [1u8];
    // SAFETY: `fd` is a valid non-blocking pipe write end kept alive by the caller.
    unsafe {
        let _ = libc::write(fd, byte.as_ptr().cast::<c_void>(), 1);
    }
}

/// Thread-safe command queue paired with a non-blocking wake pipe descriptor.
pub(crate) struct WakeQueue<T> {
    pub(crate) cmds: Mutex<std::collections::VecDeque<T>>,
    wake_write_fd: RawFd,
}

impl<T> WakeQueue<T> {
    pub(crate) fn new(wake_write_fd: RawFd) -> Self {
        Self {
            cmds: Mutex::new(std::collections::VecDeque::new()),
            wake_write_fd,
        }
    }

    pub(crate) fn push(&self, cmd: T) {
        self.cmds.lock().unwrap_or_else(|e| e.into_inner()).push_back(cmd);
        notify_wake_pipe(self.wake_write_fd);
    }
}

pub(crate) fn complete_reply<T>(slot: ReplySlot<T>, val: T) {
    let (lock, cv) = &*slot;
    *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(val);
    cv.notify_one();
}

pub(crate) fn wait_reply<T>(
    slot: &ReplySlot<T>,
    timeout: Duration,
    label: &str,
) -> Result<T, ServiceError> {
    let (lock, cv) = &**slot;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let deadline = Instant::now() + timeout;
    while guard.is_none() {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err(ServiceError::IoError(format!("{label} request timed out")));
        }
        let (g, _) = cv.wait_timeout(guard, rem).unwrap_or_else(|e| e.into_inner());
        guard = g;
    }
    guard
        .take()
        .ok_or_else(|| ServiceError::IoError(format!("{label} worker exited")))
}

#[derive(Debug)]
enum LinuxBackend {
    Unbound,
    Wayland(WaylandClipboard),
    X11(X11Clipboard),
    Unavailable,
}

/// Thread-safe Linux clipboard manager owned by [`crate::NativeClipboard`].
#[derive(Debug)]
pub(crate) struct LinuxClipboard {
    backend: Mutex<LinuxBackend>,
}

impl LinuxClipboard {
    pub(crate) fn new() -> Self {
        Self {
            backend: Mutex::new(LinuxBackend::Unbound),
        }
    }

    /// Binds a live windowing display handle (Wayland `wl_display*` or X11).
    ///
    /// # Safety
    /// For [`NativeDisplayHandle::Wayland(ptr)`], `ptr` must remain valid until
    /// [`Self::detach_display`] or drop.
    pub(crate) unsafe fn bind_display_handle(&self, handle: NativeDisplayHandle) {
        let next = match handle {
            NativeDisplayHandle::Wayland(ptr) => {
                // SAFETY: Caller guarantees Wayland display lifetime until detach/drop.
                match unsafe { WaylandClipboard::connect(ptr) } {
                    Ok(wl) => LinuxBackend::Wayland(wl),
                    Err(_) => X11Clipboard::connect()
                        .map(LinuxBackend::X11)
                        .unwrap_or(LinuxBackend::Unavailable),
                }
            }
            NativeDisplayHandle::X11 => X11Clipboard::connect()
                .map(LinuxBackend::X11)
                .unwrap_or(LinuxBackend::Unavailable),
        };
        let mut guard = self.backend.lock().unwrap_or_else(|e| e.into_inner());
        *guard = next;
    }

    /// Shuts down any bound Wayland/X11 clipboard worker cleanly before display teardown.
    pub(crate) fn detach_display(&self) {
        let mut guard = self.backend.lock().unwrap_or_else(|e| e.into_inner());
        *guard = LinuxBackend::Unbound;
    }

    fn with_backend<T>(
        &self,
        f: impl FnOnce(&LinuxBackend) -> Result<T, ServiceError>,
    ) -> Result<T, ServiceError> {
        let mut guard = self.backend.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*guard, LinuxBackend::Unbound) {
            *guard = if std::env::var_os("DISPLAY").is_some() {
                X11Clipboard::connect()
                    .map(LinuxBackend::X11)
                    .unwrap_or(LinuxBackend::Unavailable)
            } else {
                LinuxBackend::Unavailable
            };
        }
        f(&guard)
    }

    pub(crate) fn read_text(&self) -> Result<Option<String>, ServiceError> {
        self.with_backend(|b| match b {
            LinuxBackend::Wayland(wl) => wl.read_text(),
            LinuxBackend::X11(x11) => x11.read_text(),
            LinuxBackend::Unbound | LinuxBackend::Unavailable => Err(ServiceError::Unsupported),
        })
    }

    pub(crate) fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        self.with_backend(|b| match b {
            LinuxBackend::Wayland(wl) => wl.write_text(text),
            LinuxBackend::X11(x11) => x11.write_text(text),
            LinuxBackend::Unbound | LinuxBackend::Unavailable => Err(ServiceError::Unsupported),
        })
    }

    pub(crate) fn has_text(&self) -> Result<bool, ServiceError> {
        self.with_backend(|b| match b {
            LinuxBackend::Wayland(wl) => wl.has_text(),
            LinuxBackend::X11(x11) => x11.has_text(),
            LinuxBackend::Unbound | LinuxBackend::Unavailable => Err(ServiceError::Unsupported),
        })
    }

    pub(crate) fn clear(&self) -> Result<(), ServiceError> {
        self.with_backend(|b| match b {
            LinuxBackend::Wayland(wl) => wl.clear(),
            LinuxBackend::X11(x11) => x11.clear(),
            LinuxBackend::Unbound | LinuxBackend::Unavailable => Err(ServiceError::Unsupported),
        })
    }

    pub(crate) fn read_rich(&self) -> Result<Option<RichClipboardPayload>, ServiceError> {
        self.with_backend(|b| match b {
            LinuxBackend::Wayland(wl) => wl.read_rich(),
            LinuxBackend::X11(x11) => x11.read_rich(),
            LinuxBackend::Unbound | LinuxBackend::Unavailable => Err(ServiceError::Unsupported),
        })
    }

    pub(crate) fn write_rich(&self, payload: RichClipboardPayload) -> Result<(), ServiceError> {
        self.with_backend(|b| match b {
            LinuxBackend::Wayland(wl) => wl.write_rich(payload),
            LinuxBackend::X11(x11) => x11.write_rich(payload),
            LinuxBackend::Unbound | LinuxBackend::Unavailable => Err(ServiceError::Unsupported),
        })
    }

    pub(crate) fn has_format(&self, format: ClipboardFormat) -> Result<bool, ServiceError> {
        self.with_backend(|b| match b {
            LinuxBackend::Wayland(wl) => wl.has_format(format),
            LinuxBackend::X11(x11) => x11.has_format(format),
            LinuxBackend::Unbound | LinuxBackend::Unavailable => Err(ServiceError::Unsupported),
        })
    }

    pub(crate) fn read_image_png(&self) -> Result<Option<Vec<u8>>, ServiceError> {
        self.with_backend(|b| match b {
            LinuxBackend::Wayland(wl) => wl.read_image_png(),
            LinuxBackend::X11(x11) => x11.read_image_png(),
            LinuxBackend::Unbound | LinuxBackend::Unavailable => Err(ServiceError::Unsupported),
        })
    }

    pub(crate) fn write_image_png(&self, png: &[u8]) -> Result<(), ServiceError> {
        self.with_backend(|b| match b {
            LinuxBackend::Wayland(wl) => wl.write_image_png(png),
            LinuxBackend::X11(x11) => x11.write_image_png(png),
            LinuxBackend::Unbound | LinuxBackend::Unavailable => Err(ServiceError::Unsupported),
        })
    }

    pub(crate) fn read_files(&self) -> Result<Option<Vec<String>>, ServiceError> {
        self.with_backend(|b| match b {
            LinuxBackend::Wayland(wl) => wl.read_files(),
            LinuxBackend::X11(x11) => x11.read_files(),
            LinuxBackend::Unbound | LinuxBackend::Unavailable => Err(ServiceError::Unsupported),
        })
    }

    pub(crate) fn write_files(&self, paths: Vec<String>) -> Result<(), ServiceError> {
        self.with_backend(|b| match b {
            LinuxBackend::Wayland(wl) => wl.write_files(paths),
            LinuxBackend::X11(x11) => x11.write_files(paths),
            LinuxBackend::Unbound | LinuxBackend::Unavailable => Err(ServiceError::Unsupported),
        })
    }
}
