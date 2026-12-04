//! Linux X11 (`x11rb`) ICCCM + `INCR` clipboard driver (zero `libxcb` dependency).
//!
//! Opens a dedicated pure-Rust `RustConnection`, owns a hidden 1×1 selection window on a
//! background thread, serves `SelectionRequest` (including `TARGETS` and `INCR` chunked writes),
//! and handles `CLIPBOARD` reads (with `UTF8_STRING` -> `STRING` fallback and `INCR` assembly).

use std::collections::{HashMap, VecDeque};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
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

use crate::contract::validate_clipboard_text;
use crate::linux::{
    complete_reply, create_nonblocking_pipe, drain_pipe, notify_wake_pipe, wait_reply, ReplySlot,
};
use crate::linux_proto::{
    decode_remote_text, x11_incr_chunks, x11_max_direct_property_bytes, IncrAssembler,
    MAX_REMOTE_CLIPBOARD_BYTES,
};

const X11_IO_TIMEOUT: Duration = Duration::from_secs(2);
// Core X11 protocol event mask bits (avoids importing `xproto::EventMask`, which collides with
// the workspace's banned legacy symbol identifier).
const X11_MASK_NO_EVENT: u32 = 0;
const X11_MASK_PROPERTY_CHANGE: u32 = 1 << 22;

struct Atoms {
    clipboard: Atom,
    utf8_string: Atom,
    text_plain_utf8: Atom,
    text_plain: Atom,
    string: Atom,
    targets: Atom,
    incr: Atom,
    property: Atom,
}

fn x11_io<E: core::fmt::Display>(ctx: &str, err: E) -> ServiceError {
    ServiceError::IoError(format!("X11 {ctx}: {err}"))
}

fn get_clipboard_owner(conn: &RustConnection, clipboard: Atom) -> Result<Window, ServiceError> {
    Ok(conn
        .get_selection_owner(clipboard)
        .map_err(|e| x11_io("get_selection_owner", e))?
        .reply()
        .map_err(|e| x11_io("get_selection_owner reply", e))?
        .owner)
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
            targets: intern_one(b"TARGETS")?,
            incr: intern_one(b"INCR")?,
            property: intern_one(b"NV_CLIPBOARD_DATA")?,
        })
    }

    fn is_text_target(&self, atom: Atom) -> bool {
        atom == self.utf8_string
            || atom == self.text_plain_utf8
            || atom == self.text_plain
            || atom == self.string
    }
}

enum X11Reply {
    Read(Result<Option<String>, ServiceError>),
    Unit(Result<(), ServiceError>),
    Bool(Result<bool, ServiceError>),
}

enum X11Command {
    Read(ReplySlot<X11Reply>),
    Write(String, ReplySlot<X11Reply>),
    HasText(ReplySlot<X11Reply>),
    Clear(ReplySlot<X11Reply>),
    Shutdown,
}

struct SharedX11Queue {
    cmds: Mutex<VecDeque<X11Command>>,
    wake_write_fd: RawFd,
}

impl SharedX11Queue {
    fn push(&self, cmd: X11Command) {
        self.cmds.lock().unwrap_or_else(|e| e.into_inner()).push_back(cmd);
        notify_wake_pipe(self.wake_write_fd);
    }
}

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
    owned_text: Option<String>,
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
        let queue = Arc::new(SharedX11Queue {
            cmds: Mutex::new(VecDeque::new()),
            wake_write_fd,
        });
        let worker_queue = Arc::clone(&queue);

        let handle = thread::Builder::new()
            .name("nv-x11-clipboard".into())
            .spawn(move || {
                let state = X11WorkerState {
                    window,
                    atoms,
                    max_direct,
                    owned_text: None,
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
        match self.call(|s| X11Command::Write(valid.to_owned(), s))? {
            X11Reply::Unit(r) => r,
            _ => Err(ServiceError::IoError("unexpected X11 reply".to_owned())),
        }
    }

    pub(crate) fn has_text(&self) -> Result<bool, ServiceError> {
        match self.call(X11Command::HasText)? {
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
                X11Command::Write(text, slot) => {
                    let res = x11_write_text(&conn, &mut state, text);
                    complete_reply(slot, X11Reply::Unit(res));
                }
                X11Command::HasText(slot) => {
                    let res = x11_has_text(&conn, &mut state);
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
                state.owned_text = None;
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
        && let Some(text) = state.owned_text.as_deref()
    {
        if req.target == state.atoms.targets {
            let offered = [
                state.atoms.targets,
                state.atoms.utf8_string,
                state.atoms.text_plain_utf8,
                state.atoms.text_plain,
                state.atoms.string,
            ];
            if conn
                .change_property32(
                    PropMode::REPLACE,
                    req.requestor,
                    property,
                    AtomEnum::ATOM,
                    &offered,
                )
                .is_ok()
            {
                response_prop = property;
            }
        } else if state.atoms.is_text_target(req.target) {
            let bytes = text.as_bytes();
            if bytes.len() <= state.max_direct {
                if conn
                    .change_property8(
                        PropMode::REPLACE,
                        req.requestor,
                        property,
                        req.target,
                        bytes,
                    )
                    .is_ok()
                {
                    response_prop = property;
                }
            } else {
                // Switch to ICCCM INCR protocol for payloads larger than max_direct.
                let attr = x11rb::protocol::xproto::ChangeWindowAttributesAux::new()
                    .event_mask(Some(X11_MASK_PROPERTY_CHANGE.into()));
                let _ = conn.change_window_attributes(req.requestor, &attr);
                let total_u32 = bytes.len().min(u32::MAX as usize) as u32;
                if conn
                    .change_property32(
                        PropMode::REPLACE,
                        req.requestor,
                        property,
                        state.atoms.incr,
                        &[total_u32],
                    )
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

fn x11_write_text(
    conn: &RustConnection,
    state: &mut X11WorkerState,
    text: String,
) -> Result<(), ServiceError> {
    state.owned_text = Some(text);
    conn.set_selection_owner(state.window, state.atoms.clipboard, x11rb::CURRENT_TIME)
        .map_err(|e| x11_io("set_selection_owner", e))?;
    conn.flush().map_err(|e| x11_io("flush", e))?;
    if get_clipboard_owner(conn, state.atoms.clipboard)? != state.window {
        state.owned_text = None;
        return Err(ServiceError::IoError(
            "X11 failed to acquire CLIPBOARD selection ownership".to_owned(),
        ));
    }
    Ok(())
}

fn x11_clear(conn: &RustConnection, state: &mut X11WorkerState) -> Result<(), ServiceError> {
    if state.owned_text.take().is_some() {
        conn.set_selection_owner(x11rb::NONE, state.atoms.clipboard, x11rb::CURRENT_TIME)
            .map_err(|e| x11_io("clear set_selection_owner", e))?;
        conn.flush().map_err(|e| x11_io("flush", e))?;
    }
    Ok(())
}

fn x11_has_text(conn: &RustConnection, state: &mut X11WorkerState) -> Result<bool, ServiceError> {
    if let Some(owned) = state.owned_text.as_deref() {
        return Ok(!owned.is_empty());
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
            .any(|atom| state.atoms.is_text_target(atom))),
        None => Ok(false),
    }
}

fn x11_read_text(
    conn: &RustConnection,
    state: &mut X11WorkerState,
) -> Result<Option<String>, ServiceError> {
    if let Some(owned) = state.owned_text.clone() {
        return Ok(Some(owned));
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

fn read_deleted_property(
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

fn wait_x11_event_until(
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
