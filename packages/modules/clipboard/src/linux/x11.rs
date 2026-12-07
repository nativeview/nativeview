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

use super::x11_io::{get_clipboard_owner, read_deleted_property, wait_x11_event_until, x11_io};

use crate::contract::{payload_has_format, validate_clipboard_text, validate_rich_payload};
use crate::linux::{
    complete_reply, create_nonblocking_pipe, drain_pipe, wait_reply, ReplySlot,
};
use crate::linux_proto::{
    decode_remote_text, x11_incr_chunks, x11_max_direct_property_bytes, IncrAssembler,
    MAX_REMOTE_CLIPBOARD_BYTES,
};
use crate::spec::{ClipboardFormat, RichClipboardPayload};

const X11_IO_TIMEOUT: Duration = Duration::from_secs(2);
const X11_MASK_NO_EVENT: u32 = 0;
const X11_MASK_PROPERTY_CHANGE: u32 = 1 << 22;

struct Atoms {
    clipboard: Atom,
    utf8_string: Atom,
    text_plain_utf8: Atom,
    text_plain: Atom,
    string: Atom,
    text_html: Atom,
    text_rtf: Atom,
    app_rtf: Atom,
    targets: Atom,
    incr: Atom,
    property: Atom,
}

impl Atoms {
    fn intern(conn: &RustConnection) -> Result<Self, ServiceError> {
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
            targets: intern_one(b"TARGETS")?,
            incr: intern_one(b"INCR")?,
            property: intern_one(b"NV_CLIPBOARD_DATA")?,
        })
    }

    fn format_for_atom(&self, atom: Atom) -> Option<ClipboardFormat> {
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
        } else {
            None
        }
    }
}

enum X11Reply {
    Read(Result<Option<String>, ServiceError>),
    ReadRich(Result<Option<RichClipboardPayload>, ServiceError>),
    Unit(Result<(), ServiceError>),
    Bool(Result<bool, ServiceError>),
}

enum X11Command {
    Read(ReplySlot<X11Reply>),
    ReadRich(ReplySlot<X11Reply>),
    WriteRich(RichClipboardPayload, ReplySlot<X11Reply>),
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
    owned_payload: Option<RichClipboardPayload>,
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
                    owned_payload: None,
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

    pub(crate) fn read_text(&self) -> Result<Option<String>, ServiceError> {
        match self.call(X11Command::Read)? {
            X11Reply::Read(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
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
        match self.call(X11Command::ReadRich)? {
            X11Reply::ReadRich(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
        }
    }

    pub(crate) fn write_rich(&self, payload: RichClipboardPayload) -> Result<(), ServiceError> {
        validate_rich_payload(&payload)?;
        match self.call(|s| X11Command::WriteRich(payload, s))? {
            X11Reply::Unit(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
        }
    }

    pub(crate) fn has_format(&self, format: ClipboardFormat) -> Result<bool, ServiceError> {
        match self.call(|s| X11Command::HasFormat(format, s))? {
            X11Reply::Bool(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
        }
    }

    pub(crate) fn clear(&self) -> Result<(), ServiceError> {
        match self.call(X11Command::Clear)? {
            X11Reply::Unit(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
        }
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
                X11Command::Read(slot) => {
                    let res = x11_read_text(&conn, &mut state);
                    complete_reply(slot, X11Reply::Read(res));
                }
                X11Command::ReadRich(slot) => {
                    let res = x11_read_rich(&conn, &mut state);
                    complete_reply(slot, X11Reply::ReadRich(res));
                }
                X11Command::WriteRich(payload, slot) => {
                    let res = x11_write_rich(&conn, &mut state, payload);
                    complete_reply(slot, X11Reply::Unit(res));
                }
                X11Command::HasFormat(format, slot) => {
                    let res = x11_has_format(&conn, &mut state, format);
                    complete_reply(slot, X11Reply::Bool(res));
                }
                X11Command::Clear(slot) => {
                    let res = x11_clear(&conn, &mut state);
                    complete_reply(slot, X11Reply::Unit(res));
                }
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
                state.owned_payload = None;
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
        && let Some(payload) = state.owned_payload.as_ref()
    {
        if req.target == state.atoms.targets {
            let mut offered = Vec::with_capacity(8);
            offered.push(state.atoms.targets);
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
            if conn
                .change_property32(PropMode::REPLACE, req.requestor, property, AtomEnum::ATOM, &offered)
                .is_ok()
            {
                response_prop = property;
            }
        } else if let Some(text) = state.atoms.format_for_atom(req.target).and_then(|fmt| match fmt {
            ClipboardFormat::PlainText => payload.plain_text.as_deref(),
            ClipboardFormat::Html => payload.html.as_deref(),
            ClipboardFormat::Rtf => payload.rtf.as_deref(),
        }) {
            let bytes = text.as_bytes();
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

fn x11_write_rich(
    conn: &RustConnection,
    state: &mut X11WorkerState,
    payload: RichClipboardPayload,
) -> Result<(), ServiceError> {
    state.owned_payload = Some(payload);
    conn.set_selection_owner(state.window, state.atoms.clipboard, x11rb::CURRENT_TIME)
        .map_err(|e| x11_io("set_selection_owner", e))?;
    conn.flush().map_err(|e| x11_io("flush", e))?;
    if get_clipboard_owner(conn, state.atoms.clipboard)? != state.window {
        state.owned_payload = None;
        return Err(ServiceError::IoError(
            "X11 failed to acquire CLIPBOARD selection ownership".to_owned(),
        ));
    }
    Ok(())
}

fn x11_clear(conn: &RustConnection, state: &mut X11WorkerState) -> Result<(), ServiceError> {
    if state.owned_payload.take().is_some() {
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
    if state.owned_payload.is_some() {
        return Ok(payload_has_format(state.owned_payload.as_ref(), format));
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
    if let Some(owned) = state.owned_payload.as_ref() {
        return Ok(owned.plain_text.clone());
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
    if let Some(owned) = state.owned_payload.clone() {
        return Ok(Some(owned));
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
