//! Linux Wayland (`wl_data_device_manager`) clipboard driver bound to a `winit` `wl_display*`.
//!
//! Runs a dedicated background thread with its own `wayland_client::EventQueue`, sharing the
//! host's `wl_display` connection via `Backend::from_foreign_display` so focus serials and
//! selection offers work across Mutter, KWin, Sway, Hyprland, and Weston without contending with
//! `winit`'s own event loop.

use core::ffi::c_void;
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nativeview_host_services::ServiceError;
use wayland_client::protocol::{
    wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_keyboard, wl_pointer,
    wl_registry, wl_seat,
};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

use super::pipe::read_offer_pipe_bounded;
use crate::contract::{payload_has_format, validate_clipboard_text, validate_rich_payload};
use crate::linux::{
    complete_reply, create_nonblocking_pipe, drain_pipe, wait_reply, ReplySlot,
};
use crate::linux_proto::{
    decode_remote_text, offered_mimes_for_payload, payload_for_mime, select_preferred_mime,
    WaylandSerialTracker,
};
use crate::spec::{ClipboardFormat, RichClipboardPayload};

const WAYLAND_IO_TIMEOUT: Duration = Duration::from_secs(2);

enum WlReply {
    Read(Result<Option<String>, ServiceError>),
    ReadRich(Result<Option<RichClipboardPayload>, ServiceError>),
    Unit(Result<(), ServiceError>),
    Bool(Result<bool, ServiceError>),
}

enum WlCommand {
    Read(ReplySlot<WlReply>),
    ReadRich(ReplySlot<WlReply>),
    WriteRich(RichClipboardPayload, ReplySlot<WlReply>),
    HasFormat(ClipboardFormat, ReplySlot<WlReply>),
    Clear(ReplySlot<WlReply>),
    Shutdown,
}

type SharedQueue = super::WakeQueue<WlCommand>;

struct WaylandState {
    seat: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    data_device_manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    data_device: Option<wl_data_device::WlDataDevice>,
    serials: WaylandSerialTracker,
    pending_offers: HashMap<wayland_client::backend::ObjectId, Vec<String>>,
    selection_offer: Option<(wl_data_offer::WlDataOffer, Vec<String>)>,
    owned_source: Option<wl_data_source::WlDataSource>,
    owned_payload: Option<RichClipboardPayload>,
}

impl WaylandState {
    fn new() -> Self {
        Self {
            seat: None,
            keyboard: None,
            pointer: None,
            data_device_manager: None,
            data_device: None,
            serials: WaylandSerialTracker::default(),
            pending_offers: HashMap::new(),
            selection_offer: None,
            owned_source: None,
            owned_payload: None,
        }
    }

    fn ensure_data_device(&mut self, qh: &QueueHandle<Self>) {
        if self.data_device.is_none()
            && let (Some(mgr), Some(seat)) = (&self.data_device_manager, &self.seat)
        {
            self.data_device = Some(mgr.get_data_device(seat, qh, ()));
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for WaylandState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            if interface == "wl_seat" && state.seat.is_none() {
                state.seat = Some(registry.bind::<wl_seat::WlSeat, _, _>(
                    name,
                    version.min(7),
                    qh,
                    (),
                ));
                state.ensure_data_device(qh);
            } else if interface == "wl_data_device_manager" && state.data_device_manager.is_none()
            {
                state.data_device_manager =
                    Some(registry.bind::<wl_data_device_manager::WlDataDeviceManager, _, _>(
                        name,
                        version.min(3),
                        qh,
                        (),
                    ));
                state.ensure_data_device(qh);
            }
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for WaylandState {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { serial, .. }
            | wl_keyboard::Event::Leave { serial, .. }
            | wl_keyboard::Event::Key { serial, .. }
            | wl_keyboard::Event::Modifiers { serial, .. } => state.serials.record(serial),
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { serial, .. }
            | wl_pointer::Event::Leave { serial, .. }
            | wl_pointer::Event::Button { serial, .. } => state.serials.record(serial),
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device_manager::WlDataDeviceManager, ()> for WaylandState {
    fn event(
        _: &mut Self,
        _: &wl_data_device_manager::WlDataDeviceManager,
        _: wl_data_device_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        offer: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            if let Some((active, mimes)) = state.selection_offer.as_mut()
                && active.id() == offer.id()
            {
                mimes.push(mime_type);
            } else {
                state
                    .pending_offers
                    .entry(offer.id())
                    .or_default()
                    .push(mime_type);
            }
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                state.pending_offers.entry(id.id()).or_default();
            }
            wl_data_device::Event::Selection { id } => {
                if let Some((old, _)) = state.selection_offer.take() {
                    old.destroy();
                }
                if let Some(offer) = id {
                    let mimes = state.pending_offers.remove(&offer.id()).unwrap_or_default();
                    state.selection_offer = Some((offer, mimes));
                }
            }
            wl_data_device::Event::Enter { id: Some(offer), .. } => {
                let _ = state.pending_offers.remove(&offer.id());
                offer.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for WaylandState {
    fn event(
        state: &mut Self,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                if let Some(payload) = state.owned_payload.as_ref()
                    && let Some(text) = payload_for_mime(payload, &mime_type)
                {
                    let bytes = text.as_bytes().to_vec();
                    if bytes.len() <= 32 * 1024 {
                        let mut file = File::from(fd);
                        let _ = file.write_all(&bytes);
                    } else {
                        let _ = thread::Builder::new()
                            .name("nv-wl-clip-send".into())
                            .spawn(move || {
                                let mut file = File::from(fd);
                                let _ = file.write_all(&bytes);
                            });
                    }
                }
            }
            wl_data_source::Event::Cancelled => {
                if state
                    .owned_source
                    .as_ref()
                    .is_some_and(|s| s.id() == source.id())
                {
                    state.owned_source = None;
                    state.owned_payload = None;
                }
                source.destroy();
            }
            _ => {}
        }
    }
}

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
        let valid = validate_clipboard_text(text)?;
        self.write_rich(RichClipboardPayload {
            plain_text: Some(valid.to_owned()),
            html: None,
            rtf: None,
        })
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
        match self.call(|s| WlCommand::WriteRich(payload, s))? {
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
                    let res = handle_wl_read_format(&conn, &mut eq, &mut state, ClipboardFormat::PlainText);
                    complete_reply(slot, WlReply::Read(res));
                }
                WlCommand::ReadRich(slot) => {
                    let res = handle_wl_read_rich(&conn, &mut eq, &mut state);
                    complete_reply(slot, WlReply::ReadRich(res));
                }
                WlCommand::WriteRich(payload, slot) => {
                    let res = handle_wl_write_rich(&conn, &qh, &mut state, payload);
                    complete_reply(slot, WlReply::Unit(res));
                }
                WlCommand::HasFormat(format, slot) => {
                    let _ = eq.dispatch_pending(&mut state);
                    let has = if state.owned_payload.is_some() {
                        payload_has_format(state.owned_payload.as_ref(), format)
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

fn receive_offer_format(
    conn: &Connection,
    offer: &wl_data_offer::WlDataOffer,
    mimes: &[String],
    format: ClipboardFormat,
) -> Result<Option<String>, ServiceError> {
    let Some(mime) = select_preferred_mime(mimes, format) else {
        return Ok(None);
    };
    let (read_fd, write_fd) = create_nonblocking_pipe()?;
    offer.receive(mime.to_owned(), write_fd.as_fd());
    drop(write_fd);
    conn.flush()
        .map_err(|e| ServiceError::IoError(format!("Wayland flush failed: {e}")))?;
    let bytes = read_offer_pipe_bounded(read_fd, WAYLAND_IO_TIMEOUT)?;
    decode_remote_text(&bytes, false).map(Some)
}

fn handle_wl_read_format(
    conn: &Connection,
    eq: &mut wayland_client::EventQueue<WaylandState>,
    state: &mut WaylandState,
    format: ClipboardFormat,
) -> Result<Option<String>, ServiceError> {
    let _ = eq.dispatch_pending(state);
    if let Some(owned) = state.owned_payload.as_ref() {
        return Ok(match format {
            ClipboardFormat::PlainText => owned.plain_text.clone(),
            ClipboardFormat::Html => owned.html.clone(),
            ClipboardFormat::Rtf => owned.rtf.clone(),
        });
    }
    let Some((offer, mimes)) = state.selection_offer.as_ref() else {
        return Ok(None);
    };
    receive_offer_format(conn, offer, mimes, format)
}

fn handle_wl_read_rich(
    conn: &Connection,
    eq: &mut wayland_client::EventQueue<WaylandState>,
    state: &mut WaylandState,
) -> Result<Option<RichClipboardPayload>, ServiceError> {
    let _ = eq.dispatch_pending(state);
    if let Some(owned) = state.owned_payload.clone() {
        return Ok(Some(owned));
    }
    let Some((offer, mimes)) = state.selection_offer.as_ref() else {
        return Ok(None);
    };
    let plain_text = receive_offer_format(conn, offer, mimes, ClipboardFormat::PlainText)?;
    let html = receive_offer_format(conn, offer, mimes, ClipboardFormat::Html)?;
    let rtf = receive_offer_format(conn, offer, mimes, ClipboardFormat::Rtf)?;
    if plain_text.is_none() && html.is_none() && rtf.is_none() {
        return Ok(None);
    }
    Ok(Some(RichClipboardPayload { plain_text, html, rtf }))
}

fn handle_wl_write_rich(
    conn: &Connection,
    qh: &QueueHandle<WaylandState>,
    state: &mut WaylandState,
    payload: RichClipboardPayload,
) -> Result<(), ServiceError> {
    let (Some(mgr), Some(dev)) = (&state.data_device_manager, &state.data_device) else {
        return Err(ServiceError::Unsupported);
    };
    let source = mgr.create_data_source(qh, ());
    for mime in offered_mimes_for_payload(&payload) {
        source.offer(mime.to_owned());
    }
    if let Some(old) = state.owned_source.replace(source.clone()) {
        old.destroy();
    }
    state.owned_payload = Some(payload);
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
    state.owned_payload = None;
    dev.set_selection(None, state.serials.latest());
    conn.flush()
        .map_err(|e| ServiceError::IoError(format!("Wayland flush failed: {e}")))
}
