//! Linux Wayland (`wl_data_device_manager`) clipboard driver bound to a `winit` `wl_display*`.
//!
//! Runs a dedicated background thread with its own `wayland_client::EventQueue`, sharing the
//! host's `wl_display` connection via `Backend::from_foreign_display` so focus serials and
//! selection offers work across Mutter, KWin, Sway, Hyprland, and Weston without contending with
//! `winit`'s own event loop.

use core::ffi::c_void;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nativeview_host_services::ServiceError;
use wayland_client::protocol::wl_data_offer;
use wayland_client::{Connection, QueueHandle};

use super::pipe::read_offer_pipe_bounded;
use super::uri_list::decode_uri_list;
use super::wayland_state::WaylandState;
use crate::contract::{
    validate_clipboard_files, validate_clipboard_png, validate_rich_payload,
};
use crate::linux::{
    complete_reply, create_nonblocking_pipe, drain_pipe, wait_reply, ReplySlot,
};
use crate::linux_proto::{
    decode_remote_text, select_preferred_mime, LinuxClipboardData,
};
use crate::spec::{ClipboardFormat, RichClipboardPayload};

const WAYLAND_IO_TIMEOUT: Duration = Duration::from_secs(2);

enum WlReply {
    Read(Result<Option<String>, ServiceError>),
    ReadRich(Result<Option<RichClipboardPayload>, ServiceError>),
    ReadBytes(Result<Option<Vec<u8>>, ServiceError>),
    ReadFiles(Result<Option<Vec<String>>, ServiceError>),
    Unit(Result<(), ServiceError>),
    Bool(Result<bool, ServiceError>),
}

enum WlCommand {
    Read(ReplySlot<WlReply>),
    ReadRich(ReplySlot<WlReply>),
    ReadImagePng(ReplySlot<WlReply>),
    ReadFiles(ReplySlot<WlReply>),
    Write(LinuxClipboardData, ReplySlot<WlReply>),
    HasFormat(ClipboardFormat, ReplySlot<WlReply>),
    Clear(ReplySlot<WlReply>),
    Shutdown,
}

type SharedQueue = super::WakeQueue<WlCommand>;

/// Live Wayland clipboard worker bound to a foreign `wl_display*`.
pub(crate) struct WaylandClipboard {
    queue: Arc<SharedQueue>,
    _wake_write: OwnedFd,
    thread: Option<JoinHandle<()>>,
}

impl core::fmt::Debug for WaylandClipboard {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("WaylandClipboard").finish_non_exhaustive()
    }
}

impl WaylandClipboard {
    /// Connects to a live `winit` `wl_display*` pointer.
    ///
    /// # Safety
    /// `display_ptr` must be a valid `wl_display*` that remains alive until `WaylandClipboard` is
    /// dropped.
    pub(crate) unsafe fn connect(display_ptr: *mut c_void) -> Result<Self, ServiceError> {
        if display_ptr.is_null() {
            return Err(ServiceError::Unsupported);
        }
        // SAFETY: Caller guarantees `display_ptr` is a live `wl_display*`.
        let backend = unsafe {
            wayland_client::backend::Backend::from_foreign_display(display_ptr.cast())
        };
        let conn = Connection::from_backend(backend);
        let (wake_read, wake_write) = create_nonblocking_pipe()?;
        let wake_write_fd = wake_write.as_raw_fd();
        let queue = Arc::new(SharedQueue::new(wake_write_fd));
        let worker_queue = Arc::clone(&queue);
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), ServiceError>>(1);

        let handle = thread::Builder::new()
            .name("nv-wl-clipboard".into())
            .spawn(move || {
                run_wayland_worker(conn, wake_read, worker_queue, ready_tx);
            })
            .map_err(|e| ServiceError::IoError(format!("spawn Wayland clipboard thread: {e}")))?;

        match ready_rx.recv_timeout(WAYLAND_IO_TIMEOUT) {
            Ok(Ok(())) => Ok(Self {
                queue,
                _wake_write: wake_write,
                thread: Some(handle),
            }),
            Ok(Err(e)) => {
                queue.push(WlCommand::Shutdown);
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                queue.push(WlCommand::Shutdown);
                let _ = handle.join();
                Err(ServiceError::Unsupported)
            }
        }
    }

    fn call(
        &self,
        build: impl FnOnce(ReplySlot<WlReply>) -> WlCommand,
    ) -> Result<WlReply, ServiceError> {
        let slot: ReplySlot<WlReply> = Arc::new((Mutex::new(None), Condvar::new()));
        self.queue.push(build(Arc::clone(&slot)));
        wait_reply(&slot, WAYLAND_IO_TIMEOUT, "Wayland clipboard")
    }

    pub(crate) fn read_text(&self) -> Result<Option<String>, ServiceError> {
        match self.call(WlCommand::Read)? {
            WlReply::Read(r) => r,
            _ => Err(ServiceError::IoError("unexpected Wayland reply".to_owned())),
        }
    }

    pub(crate) fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        self.write_rich(super::proto::plain_text_payload(text)?)
    }

    pub(crate) fn has_text(&self) -> Result<bool, ServiceError> {
        self.has_format(ClipboardFormat::PlainText)
    }

    pub(crate) fn read_rich(&self) -> Result<Option<RichClipboardPayload>, ServiceError> {
        match self.call(WlCommand::ReadRich)? {
            WlReply::ReadRich(r) => r,
            _ => Err(ServiceError::IoError("unexpected Wayland reply".to_owned())),
        }
    }

    pub(crate) fn write_rich(&self, payload: RichClipboardPayload) -> Result<(), ServiceError> {
        validate_rich_payload(&payload)?;
        match self.call(|s| WlCommand::Write(LinuxClipboardData::Rich(payload), s))? {
            WlReply::Unit(r) => r,
            _ => Err(ServiceError::IoError("unexpected Wayland reply".to_owned())),
        }
    }

    pub(crate) fn has_format(&self, format: ClipboardFormat) -> Result<bool, ServiceError> {
        match self.call(|s| WlCommand::HasFormat(format, s))? {
            WlReply::Bool(r) => r,
            _ => Err(ServiceError::IoError("unexpected Wayland reply".to_owned())),
        }
    }

    pub(crate) fn read_image_png(&self) -> Result<Option<Vec<u8>>, ServiceError> {
        match self.call(WlCommand::ReadImagePng)? {
            WlReply::ReadBytes(r) => r,
            _ => Err(ServiceError::IoError("unexpected Wayland reply".to_owned())),
        }
    }

    pub(crate) fn write_image_png(&self, png: &[u8]) -> Result<(), ServiceError> {
        validate_clipboard_png(png)?;
        match self.call(|s| WlCommand::Write(LinuxClipboardData::ImagePng(png.to_vec()), s))? {
            WlReply::Unit(r) => r,
            _ => Err(ServiceError::IoError("unexpected Wayland reply".to_owned())),
        }
    }

    pub(crate) fn read_files(&self) -> Result<Option<Vec<String>>, ServiceError> {
        match self.call(WlCommand::ReadFiles)? {
            WlReply::ReadFiles(r) => r,
            _ => Err(ServiceError::IoError("unexpected Wayland reply".to_owned())),
        }
    }

    pub(crate) fn write_files(&self, paths: Vec<String>) -> Result<(), ServiceError> {
        validate_clipboard_files(&paths)?;
        match self.call(|s| WlCommand::Write(LinuxClipboardData::file_list(paths), s))? {
            WlReply::Unit(r) => r,
            _ => Err(ServiceError::IoError("unexpected Wayland reply".to_owned())),
        }
    }

    pub(crate) fn clear(&self) -> Result<(), ServiceError> {
        match self.call(WlCommand::Clear)? {
            WlReply::Unit(r) => r,
            _ => Err(ServiceError::IoError("unexpected Wayland reply".to_owned())),
        }
    }
}

impl Drop for WaylandClipboard {
    fn drop(&mut self) {
        self.queue.push(WlCommand::Shutdown);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

fn run_wayland_worker(
    conn: Connection,
    wake_read: OwnedFd,
    queue: Arc<SharedQueue>,
    ready_tx: std::sync::mpsc::SyncSender<Result<(), ServiceError>>,
) {
    let mut eq = conn.new_event_queue::<WaylandState>();
    let qh = eq.handle();
    let display = conn.display();
    let _registry = display.get_registry(&qh, ());
    let mut state = WaylandState::new();

    if eq.roundtrip(&mut state).is_err() || eq.roundtrip(&mut state).is_err() {
        let _ = ready_tx.send(Err(ServiceError::Unsupported));
        return;
    }
    if state.data_device.is_none() || state.data_device_manager.is_none() {
        let _ = ready_tx.send(Err(ServiceError::Unsupported));
        return;
    }
    let _ = ready_tx.send(Ok(()));

    let wake_fd = wake_read.as_raw_fd();
    'worker: loop {
        while let Some(cmd) = queue
            .cmds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
        {
            match cmd {
                WlCommand::Shutdown => break 'worker,
                WlCommand::Read(slot) => {
                    let res = handle_wl_read_text(&conn, &mut eq, &mut state);
                    complete_reply(slot, WlReply::Read(res));
                }
                WlCommand::ReadRich(slot) => {
                    let res = handle_wl_read_rich(&conn, &mut eq, &mut state);
                    complete_reply(slot, WlReply::ReadRich(res));
                }
                WlCommand::ReadImagePng(slot) => {
                    let res = handle_wl_read_image_png(&conn, &mut eq, &mut state);
                    complete_reply(slot, WlReply::ReadBytes(res));
                }
                WlCommand::ReadFiles(slot) => {
                    let res = handle_wl_read_files(&conn, &mut eq, &mut state);
                    complete_reply(slot, WlReply::ReadFiles(res));
                }
                WlCommand::Write(data, slot) => {
                    let res = handle_wl_write(&conn, &qh, &mut state, data);
                    complete_reply(slot, WlReply::Unit(res));
                }
                WlCommand::HasFormat(format, slot) => {
                    let _ = eq.dispatch_pending(&mut state);
                    let has = if let Some(owned) = state.owned_data.as_ref() {
                        owned.has_format(format)
                    } else if let Some((_, mimes)) = state.selection_offer.as_ref() {
                        select_preferred_mime(mimes, format).is_some()
                    } else {
                        false
                    };
                    complete_reply(slot, WlReply::Bool(Ok(has)));
                }
                WlCommand::Clear(slot) => {
                    let res = handle_wl_clear(&conn, &mut state);
                    complete_reply(slot, WlReply::Unit(res));
                }
            }
        }

        let _ = eq.dispatch_pending(&mut state);
        let _ = conn.flush();

        if let Some(read_guard) = eq.prepare_read() {
            let wl_fd = read_guard.connection_fd().as_raw_fd();
            let mut fds = [
                libc::pollfd {
                    fd: wl_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: wake_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            // SAFETY: `fds` is a valid 2-element stack array.
            let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
            if rc > 0 && (fds[0].revents & libc::POLLIN) != 0 {
                let _ = read_guard.read();
            } else {
                drop(read_guard);
            }
            if rc > 0 && (fds[1].revents & libc::POLLIN) != 0 {
                drain_pipe(wake_fd);
            }
            if rc > 0 && (fds[0].revents & (libc::POLLERR | libc::POLLHUP)) != 0 {
                break 'worker;
            }
        }
    }

    if let Some((offer, _)) = state.selection_offer.take() {
        offer.destroy();
    }
    if let Some(src) = state.owned_source.take() {
        src.destroy();
    }
}

fn receive_offer_bytes(
    conn: &Connection,
    offer: &wl_data_offer::WlDataOffer,
    mimes: &[String],
    format: ClipboardFormat,
) -> Result<Option<Vec<u8>>, ServiceError> {
    let Some(mime) = select_preferred_mime(mimes, format) else {
        return Ok(None);
    };
    let (read_fd, write_fd) = create_nonblocking_pipe()?;
    offer.receive(mime.to_owned(), write_fd.as_fd());
    drop(write_fd);
    conn.flush()
        .map_err(|e| ServiceError::IoError(format!("Wayland flush failed: {e}")))?;
    read_offer_pipe_bounded(read_fd, WAYLAND_IO_TIMEOUT).map(Some)
}

fn receive_offer_text(
    conn: &Connection,
    offer: &wl_data_offer::WlDataOffer,
    mimes: &[String],
    format: ClipboardFormat,
) -> Result<Option<String>, ServiceError> {
    let Some(bytes) = receive_offer_bytes(conn, offer, mimes, format)? else {
        return Ok(None);
    };
    decode_remote_text(&bytes, false).map(Some)
}

fn handle_wl_read_text(
    conn: &Connection,
    eq: &mut wayland_client::EventQueue<WaylandState>,
    state: &mut WaylandState,
) -> Result<Option<String>, ServiceError> {
    let _ = eq.dispatch_pending(state);
    if let Some(owned) = state.owned_data.as_ref() {
        return Ok(match owned {
            LinuxClipboardData::Rich(p) => p.plain_text.clone(),
            _ => None,
        });
    }
    let Some((offer, mimes)) = state.selection_offer.as_ref() else {
        return Ok(None);
    };
    receive_offer_text(conn, offer, mimes, ClipboardFormat::PlainText)
}

fn handle_wl_read_rich(
    conn: &Connection,
    eq: &mut wayland_client::EventQueue<WaylandState>,
    state: &mut WaylandState,
) -> Result<Option<RichClipboardPayload>, ServiceError> {
    let _ = eq.dispatch_pending(state);
    if let Some(owned) = state.owned_data.as_ref() {
        return Ok(match owned {
            LinuxClipboardData::Rich(p) => Some(p.clone()),
            _ => None,
        });
    }
    let Some((offer, mimes)) = state.selection_offer.as_ref() else {
        return Ok(None);
    };
    let plain_text = receive_offer_text(conn, offer, mimes, ClipboardFormat::PlainText)?;
    let html = receive_offer_text(conn, offer, mimes, ClipboardFormat::Html)?;
    let rtf = receive_offer_text(conn, offer, mimes, ClipboardFormat::Rtf)?;
    if plain_text.is_none() && html.is_none() && rtf.is_none() {
        return Ok(None);
    }
    Ok(Some(RichClipboardPayload { plain_text, html, rtf }))
}

fn handle_wl_read_image_png(
    conn: &Connection,
    eq: &mut wayland_client::EventQueue<WaylandState>,
    state: &mut WaylandState,
) -> Result<Option<Vec<u8>>, ServiceError> {
    let _ = eq.dispatch_pending(state);
    if let Some(owned) = state.owned_data.as_ref() {
        return Ok(match owned {
            LinuxClipboardData::ImagePng(b) => Some(b.clone()),
            _ => None,
        });
    }
    let Some((offer, mimes)) = state.selection_offer.as_ref() else {
        return Ok(None);
    };
    let Some(bytes) = receive_offer_bytes(conn, offer, mimes, ClipboardFormat::ImagePng)? else {
        return Ok(None);
    };
    validate_clipboard_png(&bytes).map_err(|_| ServiceError::Codec("invalid remote PNG".to_owned()))?;
    Ok(Some(bytes))
}

fn handle_wl_read_files(
    conn: &Connection,
    eq: &mut wayland_client::EventQueue<WaylandState>,
    state: &mut WaylandState,
) -> Result<Option<Vec<String>>, ServiceError> {
    let _ = eq.dispatch_pending(state);
    if let Some(owned) = state.owned_data.as_ref() {
        return Ok(match owned {
            LinuxClipboardData::FileList { paths, .. } => Some(paths.clone()),
            _ => None,
        });
    }
    let Some((offer, mimes)) = state.selection_offer.as_ref() else {
        return Ok(None);
    };
    let Some(bytes) = receive_offer_bytes(conn, offer, mimes, ClipboardFormat::FileList)? else {
        return Ok(None);
    };
    let files = decode_uri_list(&bytes)?;
    Ok(if files.is_empty() { None } else { Some(files) })
}

fn handle_wl_write(
    conn: &Connection,
    qh: &QueueHandle<WaylandState>,
    state: &mut WaylandState,
    data: LinuxClipboardData,
) -> Result<(), ServiceError> {
    let (Some(mgr), Some(dev)) = (&state.data_device_manager, &state.data_device) else {
        return Err(ServiceError::Unsupported);
    };
    let source = mgr.create_data_source(qh, ());
    for mime in data.offered_mimes() {
        source.offer(mime.to_owned());
    }
    if let Some(old) = state.owned_source.replace(source.clone()) {
        old.destroy();
    }
    state.owned_data = Some(data);
    dev.set_selection(Some(&source), state.serials.latest());
    conn.flush()
        .map_err(|e| ServiceError::IoError(format!("Wayland flush failed: {e}")))
}

fn handle_wl_clear(conn: &Connection, state: &mut WaylandState) -> Result<(), ServiceError> {
    let Some(dev) = &state.data_device else {
        return Err(ServiceError::Unsupported);
    };
    if let Some(old) = state.owned_source.take() {
        old.destroy();
    }
    state.owned_data = None;
    dev.set_selection(None, state.serials.latest());
    conn.flush()
        .map_err(|e| ServiceError::IoError(format!("Wayland flush failed: {e}")))
}
