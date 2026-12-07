//! Linux X11 (`x11rb`) ICCCM + `INCR` clipboard driver (zero `libxcb` dependency).
//!
//! Opens a dedicated pure-Rust `RustConnection`, owns a hidden 1×1 selection window on a
//! background thread, serves `SelectionRequest` (including `TARGETS` and `INCR` chunked writes),
//! and handles `CLIPBOARD` reads (with `UTF8_STRING` -> `STRING` fallback and `INCR` assembly).

use std::collections::HashMap;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nativeview_host_services::ServiceError;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, PropMode, PropertyNotifyEvent,
    SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass, SELECTION_NOTIFY_EVENT,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::uri_list::decode_uri_list;
use super::x11_io::{
    get_clipboard_owner, read_deleted_property, wait_x11_event_until, x11_io, Atoms,
};

use crate::contract::{
    validate_clipboard_files, validate_clipboard_png, validate_rich_payload,
};
use crate::linux::{
    complete_reply, create_nonblocking_pipe, drain_pipe, wait_reply, ReplySlot,
};
use crate::linux_proto::{
    decode_remote_text, x11_incr_chunks, x11_max_direct_property_bytes, IncrAssembler,
    LinuxClipboardData, MAX_REMOTE_CLIPBOARD_BYTES,
};
use crate::spec::{ClipboardFormat, RichClipboardPayload};

const X11_IO_TIMEOUT: Duration = Duration::from_secs(2);
const X11_MASK_NO_EVENT: u32 = 0;
const X11_MASK_PROPERTY_CHANGE: u32 = 1 << 22;

enum X11Reply {
    Read(Result<Option<String>, ServiceError>),
    ReadRich(Result<Option<RichClipboardPayload>, ServiceError>),
    ReadBytes(Result<Option<Vec<u8>>, ServiceError>),
    ReadFiles(Result<Option<Vec<String>>, ServiceError>),
    Unit(Result<(), ServiceError>),
    Bool(Result<bool, ServiceError>),
}

enum X11Command {
    Read(ReplySlot<X11Reply>),
    ReadRich(ReplySlot<X11Reply>),
    ReadImagePng(ReplySlot<X11Reply>),
    ReadFiles(ReplySlot<X11Reply>),
    Write(LinuxClipboardData, ReplySlot<X11Reply>),
    HasFormat(ClipboardFormat, ReplySlot<X11Reply>),
    Clear(ReplySlot<X11Reply>),
    Shutdown,
}

type SharedX11Queue = super::WakeQueue<X11Command>;

struct OutgoingIncr {
    property: Atom,
    target: Atom,
    chunks: Vec<Vec<u8>>,
    next_idx: usize,
    deadline: Instant,
}

struct X11WorkerState {
    window: Window,
    atoms: Atoms,
    max_direct: usize,
    owned_data: Option<LinuxClipboardData>,
    outgoing_incr: HashMap<(Window, Atom), OutgoingIncr>,
}

/// Live X11 ICCCM clipboard worker.
pub(crate) struct X11Clipboard {
    queue: Arc<SharedX11Queue>,
    _wake_write: OwnedFd,
    thread: Option<JoinHandle<()>>,
}

impl core::fmt::Debug for X11Clipboard {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("X11Clipboard").finish_non_exhaustive()
    }
}

impl X11Clipboard {
    pub(crate) fn connect() -> Result<Self, ServiceError> {
        let (conn, screen_num) =
            RustConnection::connect(None).map_err(|_| ServiceError::Unsupported)?;
        let screen = conn
            .setup()
            .roots
            .get(screen_num)
            .ok_or(ServiceError::Unsupported)?;
        let window = conn
            .generate_id()
            .map_err(|e| ServiceError::IoError(format!("X11 generate_id: {e}")))?;
        let aux = CreateWindowAux::new().event_mask(Some(X11_MASK_PROPERTY_CHANGE.into()));
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            screen.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &aux,
        )
        .map_err(|e| ServiceError::IoError(format!("X11 create_window: {e}")))?;
        conn.flush()
            .map_err(|e| ServiceError::IoError(format!("X11 flush: {e}")))?;

        let atoms = Atoms::intern(&conn)?;
        let max_direct = x11_max_direct_property_bytes(conn.maximum_request_bytes());
        let (wake_read, wake_write) = create_nonblocking_pipe()?;
        let wake_write_fd = wake_write.as_raw_fd();
        let queue = Arc::new(SharedX11Queue::new(wake_write_fd));
        let worker_queue = Arc::clone(&queue);

        let handle = thread::Builder::new()
            .name("nv-x11-clipboard".into())
            .spawn(move || {
                let state = X11WorkerState {
                    window,
                    atoms,
                    max_direct,
                    owned_data: None,
                    outgoing_incr: HashMap::new(),
                };
                run_x11_worker(conn, wake_read, worker_queue, state);
            })
            .map_err(|e| ServiceError::IoError(format!("spawn X11 clipboard thread: {e}")))?;

        Ok(Self {
            queue,
            _wake_write: wake_write,
            thread: Some(handle),
        })
    }

    fn call(
        &self,
        build: impl FnOnce(ReplySlot<X11Reply>) -> X11Command,
    ) -> Result<X11Reply, ServiceError> {
        let slot: ReplySlot<X11Reply> = Arc::new((Mutex::new(None), Condvar::new()));
        self.queue.push(build(Arc::clone(&slot)));
        wait_reply(&slot, X11_IO_TIMEOUT, "X11 clipboard")
    }

    fn call_unit(
        &self,
        build: impl FnOnce(ReplySlot<X11Reply>) -> X11Command,
    ) -> Result<(), ServiceError> {
        match self.call(build)? {
            X11Reply::Unit(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
        }
    }

    pub(crate) fn read_text(&self) -> Result<Option<String>, ServiceError> {
        match self.call(X11Command::Read)? {
            X11Reply::Read(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
        }
    }

    pub(crate) fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        self.write_rich(super::proto::plain_text_payload(text)?)
    }

    pub(crate) fn has_text(&self) -> Result<bool, ServiceError> {
        self.has_format(ClipboardFormat::PlainText)
    }

    pub(crate) fn read_rich(&self) -> Result<Option<RichClipboardPayload>, ServiceError> {
        match self.call(X11Command::ReadRich)? {
            X11Reply::ReadRich(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
        }
    }

    pub(crate) fn write_rich(&self, payload: RichClipboardPayload) -> Result<(), ServiceError> {
        validate_rich_payload(&payload)?;
        self.call_unit(|s| X11Command::Write(LinuxClipboardData::Rich(payload), s))
    }

    pub(crate) fn has_format(&self, format: ClipboardFormat) -> Result<bool, ServiceError> {
        match self.call(|s| X11Command::HasFormat(format, s))? {
            X11Reply::Bool(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
        }
    }

    pub(crate) fn read_image_png(&self) -> Result<Option<Vec<u8>>, ServiceError> {
        match self.call(X11Command::ReadImagePng)? {
            X11Reply::ReadBytes(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
        }
    }

    pub(crate) fn write_image_png(&self, png: &[u8]) -> Result<(), ServiceError> {
        validate_clipboard_png(png)?;
        self.call_unit(|s| X11Command::Write(LinuxClipboardData::ImagePng(png.to_vec()), s))
    }

    pub(crate) fn read_files(&self) -> Result<Option<Vec<String>>, ServiceError> {
        match self.call(X11Command::ReadFiles)? {
            X11Reply::ReadFiles(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
        }
    }

    pub(crate) fn write_files(&self, paths: Vec<String>) -> Result<(), ServiceError> {
        validate_clipboard_files(&paths)?;
        self.call_unit(|s| X11Command::Write(LinuxClipboardData::file_list(paths), s))
    }

    pub(crate) fn clear(&self) -> Result<(), ServiceError> {
        self.call_unit(X11Command::Clear)
    }
}

impl Drop for X11Clipboard {
    fn drop(&mut self) {
        self.queue.push(X11Command::Shutdown);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

fn run_x11_worker(
    conn: RustConnection,
    wake_read: OwnedFd,
    queue: Arc<SharedX11Queue>,
    mut state: X11WorkerState,
) {
    let x11_fd = conn.stream().as_raw_fd();
    let wake_fd = wake_read.as_raw_fd();

    'worker: loop {
        // 1. Drain any already-buffered X11 events.
        while let Ok(Some(ev)) = conn.poll_for_event() {
            handle_x11_background_event(&conn, &mut state, ev);
        }

        // 2. Process queued local requests.
        while let Some(cmd) = queue
            .cmds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
        {
            match cmd {
                X11Command::Shutdown => break 'worker,
                X11Command::Read(slot) => complete_reply(slot, X11Reply::Read(x11_read_text(&conn, &mut state))),
                X11Command::ReadRich(slot) => complete_reply(slot, X11Reply::ReadRich(x11_read_rich(&conn, &mut state))),
                X11Command::ReadImagePng(slot) => complete_reply(slot, X11Reply::ReadBytes(x11_read_image_png(&conn, &mut state))),
                X11Command::ReadFiles(slot) => complete_reply(slot, X11Reply::ReadFiles(x11_read_files(&conn, &mut state))),
                X11Command::Write(data, slot) => complete_reply(slot, X11Reply::Unit(x11_write(&conn, &mut state, data))),
                X11Command::HasFormat(fmt, slot) => complete_reply(slot, X11Reply::Bool(x11_has_format(&conn, &mut state, fmt))),
                X11Command::Clear(slot) => complete_reply(slot, X11Reply::Unit(x11_clear(&conn, &mut state))),
            }
        }

        // Prune expired INCR handshakes so unresponsive clients never leak memory.
        let now = Instant::now();
        state.outgoing_incr.retain(|_, v| v.deadline > now);
        let _ = conn.flush();

        let mut fds = [
            libc::pollfd { fd: x11_fd, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: wake_fd, events: libc::POLLIN, revents: 0 },
        ];
        // SAFETY: `fds` is a valid 2-element stack array.
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
        if rc > 0 && (fds[1].revents & libc::POLLIN) != 0 {
            drain_pipe(wake_fd);
        }
        if rc > 0 && (fds[0].revents & (libc::POLLERR | libc::POLLHUP)) != 0 {
            break 'worker;
        }
    }

    let _ = conn.destroy_window(state.window);
    let _ = conn.flush();
}

fn handle_x11_background_event(conn: &RustConnection, state: &mut X11WorkerState, ev: Event) {
    match ev {
        Event::SelectionRequest(req) => serve_selection_request(conn, state, req),
        Event::SelectionClear(clr) => {
            if clr.selection == state.atoms.clipboard {
                state.owned_data = None;
            }
        }
        Event::PropertyNotify(prop) => serve_outgoing_incr_notify(conn, state, prop),
        _ => {}
    }
}

fn serve_selection_request(
    conn: &RustConnection,
    state: &mut X11WorkerState,
    req: SelectionRequestEvent,
) {
    let property = if req.property == x11rb::NONE {
        req.target
    } else {
        req.property
    };
    let mut response_prop = x11rb::NONE;

    if req.selection == state.atoms.clipboard
        && let Some(data) = state.owned_data.as_ref()
    {
        if req.target == state.atoms.targets {
            let mut offered = Vec::with_capacity(8);
            offered.push(state.atoms.targets);
            match data {
                LinuxClipboardData::Rich(payload) => {
                    if payload.plain_text.is_some() {
                        offered.extend_from_slice(&[
                            state.atoms.utf8_string,
                            state.atoms.text_plain_utf8,
                            state.atoms.text_plain,
                            state.atoms.string,
                        ]);
                    }
                    if payload.html.is_some() {
                        offered.push(state.atoms.text_html);
                    }
                    if payload.rtf.is_some() {
                        offered.extend_from_slice(&[state.atoms.text_rtf, state.atoms.app_rtf]);
                    }
                }
                LinuxClipboardData::ImagePng(_) => offered.push(state.atoms.image_png),
                LinuxClipboardData::FileList { .. } => offered.push(state.atoms.text_uri_list),
            }
            if conn
                .change_property32(PropMode::REPLACE, req.requestor, property, AtomEnum::ATOM, &offered)
                .is_ok()
            {
                response_prop = property;
            }
        } else if let Some(bytes) = state
            .atoms
            .format_for_atom(req.target)
            .and_then(|fmt| data.bytes_for_format(fmt))
        {
            if bytes.len() <= state.max_direct {
                if conn
                    .change_property8(PropMode::REPLACE, req.requestor, property, req.target, bytes)
                    .is_ok()
                {
                    response_prop = property;
                }
            } else {
                let attr = x11rb::protocol::xproto::ChangeWindowAttributesAux::new()
                    .event_mask(Some(X11_MASK_PROPERTY_CHANGE.into()));
                let _ = conn.change_window_attributes(req.requestor, &attr);
                let total_u32 = bytes.len().min(u32::MAX as usize) as u32;
                if conn
                    .change_property32(PropMode::REPLACE, req.requestor, property, state.atoms.incr, &[total_u32])
                    .is_ok()
                {
                    let chunks: Vec<Vec<u8>> = x11_incr_chunks(bytes, state.max_direct)
                        .into_iter()
                        .map(|s| s.to_vec())
                        .collect();
                    state.outgoing_incr.insert(
                        (req.requestor, property),
                        OutgoingIncr {
                            property,
                            target: req.target,
                            chunks,
                            next_idx: 0,
                            deadline: Instant::now() + X11_IO_TIMEOUT,
                        },
                    );
                    response_prop = property;
                }
            }
        }
    }

    let notify = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: req.time,
        requestor: req.requestor,
        selection: req.selection,
        target: req.target,
        property: response_prop,
    };
    let _ = conn.send_event(false, req.requestor, X11_MASK_NO_EVENT.into(), notify);
    let _ = conn.flush();
}

fn serve_outgoing_incr_notify(
    conn: &RustConnection,
    state: &mut X11WorkerState,
    prop: PropertyNotifyEvent,
) {
    if prop.state != x11rb::protocol::xproto::Property::DELETE {
        return;
    }
    let key = (prop.window, prop.atom);
    let Some(transfer) = state.outgoing_incr.get_mut(&key) else {
        return;
    };
    if let Some(chunk) = transfer.chunks.get(transfer.next_idx) {
        let _ = conn.change_property8(
            PropMode::REPLACE,
            prop.window,
            transfer.property,
            transfer.target,
            chunk,
        );
        let _ = conn.flush();
        transfer.next_idx += 1;
        transfer.deadline = Instant::now() + X11_IO_TIMEOUT;
    }
    if transfer.next_idx >= transfer.chunks.len() {
        state.outgoing_incr.remove(&key);
    }
}

fn x11_write(
    conn: &RustConnection,
    state: &mut X11WorkerState,
    data: LinuxClipboardData,
) -> Result<(), ServiceError> {
    state.owned_data = Some(data);
    conn.set_selection_owner(state.window, state.atoms.clipboard, x11rb::CURRENT_TIME)
        .map_err(|e| x11_io("set_selection_owner", e))?;
    conn.flush().map_err(|e| x11_io("flush", e))?;
    if get_clipboard_owner(conn, state.atoms.clipboard)? != state.window {
        state.owned_data = None;
        return Err(ServiceError::IoError(
            "X11 failed to acquire CLIPBOARD selection ownership".to_owned(),
        ));
    }
    Ok(())
}

fn x11_clear(conn: &RustConnection, state: &mut X11WorkerState) -> Result<(), ServiceError> {
    if state.owned_data.take().is_some() {
        conn.set_selection_owner(x11rb::NONE, state.atoms.clipboard, x11rb::CURRENT_TIME)
            .map_err(|e| x11_io("clear set_selection_owner", e))?;
        conn.flush().map_err(|e| x11_io("flush", e))?;
    }
    Ok(())
}

fn x11_has_format(
    conn: &RustConnection,
    state: &mut X11WorkerState,
    format: ClipboardFormat,
) -> Result<bool, ServiceError> {
    if let Some(owned) = state.owned_data.as_ref() {
        return Ok(owned.has_format(format));
    }
    if get_clipboard_owner(conn, state.atoms.clipboard)? == x11rb::NONE {
        return Ok(false);
    }
    match request_selection_bytes(conn, state, state.atoms.targets)? {
        Some((bytes, _)) => Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_ne_bytes)
            .any(|atom| state.atoms.format_for_atom(atom) == Some(format))),
        None => Ok(false),
    }
}

fn x11_read_text(
    conn: &RustConnection,
    state: &mut X11WorkerState,
) -> Result<Option<String>, ServiceError> {
    if let Some(owned) = state.owned_data.as_ref() {
        return Ok(match owned {
            LinuxClipboardData::Rich(p) => p.plain_text.clone(),
            _ => None,
        });
    }
    if get_clipboard_owner(conn, state.atoms.clipboard)? == x11rb::NONE {
        return Ok(None);
    }
    if let Some((bytes, _)) = request_selection_bytes(conn, state, state.atoms.utf8_string)? {
        return decode_remote_text(&bytes, false).map(Some);
    }
    if let Some((bytes, _)) = request_selection_bytes(conn, state, state.atoms.string)? {
        return decode_remote_text(&bytes, true).map(Some);
    }
    Ok(None)
}

fn x11_read_rich(
    conn: &RustConnection,
    state: &mut X11WorkerState,
) -> Result<Option<RichClipboardPayload>, ServiceError> {
    if let Some(owned) = state.owned_data.as_ref() {
        return Ok(match owned {
            LinuxClipboardData::Rich(p) => Some(p.clone()),
            _ => None,
        });
    }
    if get_clipboard_owner(conn, state.atoms.clipboard)? == x11rb::NONE {
        return Ok(None);
    }
    let plain_text = x11_read_text(conn, state)?;
    let html = match request_selection_bytes(conn, state, state.atoms.text_html)? {
        Some((bytes, _)) => Some(decode_remote_text(&bytes, false)?),
        None => None,
    };
    let rtf = match request_selection_bytes(conn, state, state.atoms.text_rtf)? {
        Some((bytes, _)) => Some(decode_remote_text(&bytes, false)?),
        None => match request_selection_bytes(conn, state, state.atoms.app_rtf)? {
            Some((bytes, _)) => Some(decode_remote_text(&bytes, false)?),
            None => None,
        },
    };
    if plain_text.is_none() && html.is_none() && rtf.is_none() {
        return Ok(None);
    }
    Ok(Some(RichClipboardPayload { plain_text, html, rtf }))
}

fn x11_read_image_png(
    conn: &RustConnection,
    state: &mut X11WorkerState,
) -> Result<Option<Vec<u8>>, ServiceError> {
    if let Some(owned) = state.owned_data.as_ref() {
        return Ok(match owned {
            LinuxClipboardData::ImagePng(b) => Some(b.clone()),
            _ => None,
        });
    }
    if get_clipboard_owner(conn, state.atoms.clipboard)? == x11rb::NONE {
        return Ok(None);
    }
    let Some((bytes, _)) = request_selection_bytes(conn, state, state.atoms.image_png)? else {
        return Ok(None);
    };
    validate_clipboard_png(&bytes).map_err(|_| ServiceError::Codec("invalid remote PNG".to_owned()))?;
    Ok(Some(bytes))
}

fn x11_read_files(
    conn: &RustConnection,
    state: &mut X11WorkerState,
) -> Result<Option<Vec<String>>, ServiceError> {
    if let Some(owned) = state.owned_data.as_ref() {
        return Ok(match owned {
            LinuxClipboardData::FileList { paths, .. } => Some(paths.clone()),
            _ => None,
        });
    }
    if get_clipboard_owner(conn, state.atoms.clipboard)? == x11rb::NONE {
        return Ok(None);
    }
    let Some((bytes, _)) = request_selection_bytes(conn, state, state.atoms.text_uri_list)? else {
        return Ok(None);
    };
    let files = decode_uri_list(&bytes)?;
    Ok(if files.is_empty() { None } else { Some(files) })
}

fn request_selection_bytes(
    conn: &RustConnection,
    state: &mut X11WorkerState,
    target: Atom,
) -> Result<Option<(Vec<u8>, Atom)>, ServiceError> {
    let _ = conn.delete_property(state.window, state.atoms.property);
    conn.convert_selection(
        state.window,
        state.atoms.clipboard,
        target,
        state.atoms.property,
        x11rb::CURRENT_TIME,
    )
    .map_err(|e| x11_io("convert_selection", e))?;
    conn.flush().map_err(|e| x11_io("flush", e))?;

    let deadline = Instant::now() + X11_IO_TIMEOUT;
    let notify = loop {
        let Some(ev) = wait_x11_event_until(conn, deadline)? else {
            return Err(ServiceError::IoError("X11 selection read timed out".to_owned()));
        };
        match ev {
            Event::SelectionNotify(n)
                if n.selection == state.atoms.clipboard && n.target == target =>
            {
                break n;
            }
            other => handle_x11_background_event(conn, state, other),
        }
    };
    if notify.property == x11rb::NONE {
        return Ok(None);
    }

    let reply = read_deleted_property(conn, state.window, notify.property)?;
    if reply.type_ != state.atoms.incr {
        return Ok(Some((reply.value, reply.type_)));
    }

    // Receive ICCCM INCR chunks until 0-byte terminator property arrives.
    let hint = reply.value32().and_then(|mut it| it.next()).unwrap_or(0) as usize;
    let mut asm = IncrAssembler::with_hint(hint, MAX_REMOTE_CLIPBOARD_BYTES);
    while !asm.is_done() {
        let Some(ev) = wait_x11_event_until(conn, deadline)? else {
            return Err(ServiceError::IoError("X11 INCR selection transfer timed out".to_owned()));
        };
        match ev {
            Event::PropertyNotify(p)
                if p.window == state.window
                    && p.atom == notify.property
                    && p.state == x11rb::protocol::xproto::Property::NEW_VALUE =>
            {
                let chunk = read_deleted_property(conn, state.window, notify.property)?;
                let _ = asm.push_chunk(&chunk.value)?;
            }
            other => handle_x11_background_event(conn, state, other),
        }
    }
    Ok(Some((asm.into_bytes(), target)))
}
