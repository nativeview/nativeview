//! The browser owns the HTTP upgrade and assembles fragments into MessageEvents.
use nativeview_abi::NvModStatus as Status;
use nativeview_websocket::{spec::*, valid_close};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::{Rc, Weak},
};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{BinaryType, CloseEvent, Event, MessageEvent, WebSocket};

type Registry = Rc<RefCell<HashMap<u64, Connection>>>;
type WeakRegistry = Weak<RefCell<HashMap<u64, Connection>>>;

#[derive(Default)]
struct Browser {
    next: u64,
    sockets: Registry,
}

struct Connection {
    options: SocketOptions,
    attempt: u32,
    active: Option<Active>,
    timer: Option<(i32, Closure<dyn FnMut()>)>,
    closing: bool,
}

struct Active {
    socket: WebSocket,
    _open: Closure<dyn FnMut(Event)>,
    _message: Closure<dyn FnMut(MessageEvent)>,
    _close: Closure<dyn FnMut(CloseEvent)>,
}

impl Drop for Active {
    fn drop(&mut self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
        let _ = self.socket.close();
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some((timer, _)) = self.timer.take()
            && let Some(window) = web_sys::window()
        {
            window.clear_timeout_with_handle(timer);
        }
    }
}

fn open(registry: &Registry, id: u64) -> Result<(), Status> {
    let mut sockets = registry.borrow_mut();
    let state = sockets.get_mut(&id).ok_or(Status::NotFound)?;
    state.timer = None;
    let socket = WebSocket::new(&state.options.url).map_err(|_| Status::InvalidArg)?;
    socket.set_binary_type(BinaryType::Arraybuffer);
    let onopen = Closure::new(move |_: Event| {
        let _ = push_web_socket_opened(id);
    });
    let onmessage = Closure::new(move |event: MessageEvent| {
        let data = event.data();
        if let Some(text) = data.as_string() {
            let _ = push_web_socket_text(id, &text);
        } else if data.is_instance_of::<js_sys::ArrayBuffer>() {
            // The browser's ArrayBuffer is outside the WASM linear memory.
            let bytes = js_sys::Uint8Array::new(&data).to_vec();
            let _ = push_web_socket_binary(id, &bytes);
        }
    });
    let weak = Rc::downgrade(registry);
    let onclose = Closure::new(move |event: CloseEvent| {
        let Some(registry) = weak.upgrade() else {
            return;
        };
        let retry = if event.code() == 1006 {
            schedule(&registry, id)
        } else {
            None
        };
        if let Some((attempt, delay)) = retry {
            let _ = push_web_socket_reconnecting(id, attempt, delay);
        } else {
            registry.borrow_mut().remove(&id);
            let _ = push_web_socket_closed(id, event.code(), &event.reason());
        }
    });
    socket.set_onopen(Some(onopen.as_ref().unchecked_ref()));
    socket.set_onmessage(Some(onmessage.as_ref().unchecked_ref()));
    socket.set_onclose(Some(onclose.as_ref().unchecked_ref()));
    state.active = Some(Active {
        socket,
        _open: onopen,
        _message: onmessage,
        _close: onclose,
    });
    Ok(())
}

fn schedule(registry: &Registry, id: u64) -> Option<(u32, u32)> {
    let mut sockets = registry.borrow_mut();
    let state = sockets.get_mut(&id)?;
    if state.closing {
        return None;
    }
    let entropy = (js_sys::Math::random() * f64::from(u32::MAX)) as u32;
    let delay = state
        .options
        .retry
        .as_ref()?
        .delay(state.attempt, entropy)?;
    let weak: WeakRegistry = Rc::downgrade(registry);
    let callback = Closure::new(move || {
        if let Some(registry) = weak.upgrade()
            && open(&registry, id).is_err()
        {
            registry.borrow_mut().remove(&id);
            let _ = push_web_socket_closed(id, 1006, "reconnect failed");
        }
    });
    let timer = web_sys::window()?
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            callback.as_ref().unchecked_ref(),
            delay as i32,
        )
        .ok()?;
    state.active = None;
    state.timer = Some((timer, callback));
    state.attempt += 1;
    Some((state.attempt, delay))
}

impl Browser {
    fn socket(&self, id: u64) -> Result<WebSocket, Status> {
        let sockets = self.sockets.borrow();
        let state = sockets.get(&id).ok_or(Status::NotFound)?;
        let socket = &state.active.as_ref().ok_or(Status::IoError)?.socket;
        if state.closing || socket.ready_state() != WebSocket::OPEN {
            return Err(Status::IoError);
        }
        Ok(socket.clone())
    }
}

impl WebSocketHybrid for Browser {
    fn connect(&mut self, options: SocketOptions) -> Result<u64, Status> {
        crate::validate(&options)?;
        self.next = self.next.checked_add(1).ok_or(Status::InternalError)?;
        let id = self.next;
        self.sockets.borrow_mut().insert(
            id,
            Connection {
                options,
                attempt: 0,
                active: None,
                timer: None,
                closing: false,
            },
        );
        if let Err(e) = open(&self.sockets, id) {
            self.sockets.borrow_mut().remove(&id);
            return Err(e);
        }
        Ok(id)
    }

    fn send_text(&mut self, socket: u64, text: &str) -> Result<(), Status> {
        self.socket(socket)?
            .send_with_str(text)
            .map_err(|_| Status::IoError)
    }

    fn send_binary(&mut self, socket: u64, message: SocketBinary) -> Result<(), Status> {
        self.socket(socket)?
            .send_with_u8_array(&message.data)
            .map_err(|_| Status::IoError)
    }

    fn close(&mut self, socket: u64, code: u16, reason: &str) -> Result<(), Status> {
        if !valid_close(code, reason) {
            return Err(Status::InvalidArg);
        }
        let mut sockets = self.sockets.borrow_mut();
        let state = sockets.get_mut(&socket).ok_or(Status::NotFound)?;
        if state.closing {
            return Ok(());
        }
        if let Some(active) = state.active.as_ref() {
            let browser_socket = active.socket.clone();
            state.closing = true;
            drop(sockets);
            if browser_socket
                .close_with_code_and_reason(code, reason)
                .is_err()
            {
                if let Some(state) = self.sockets.borrow_mut().get_mut(&socket) {
                    state.closing = false;
                }
                return Err(Status::IoError);
            }
        } else {
            sockets.remove(&socket);
            drop(sockets);
            let _ = push_web_socket_closed(socket, code, reason);
        }
        Ok(())
    }
}

// The registry owns DOM objects only on the browser thread. The runtime sees
// a sendable identifier, never a JS reference or a pointer into wasm memory.
thread_local! {
    static REGISTRIES:RefCell<HashMap<u64,Browser>>=RefCell::new(HashMap::new());
}

/// Browser service attached to the Window on the current thread.
pub struct Service(u64);

impl Default for Service {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        REGISTRIES.with(|all| all.borrow_mut().insert(id, Browser::default()));
        Self(id)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        REGISTRIES.with(|all| {
            all.borrow_mut().remove(&self.0);
        });
    }
}

impl Service {
    pub fn runtime_handle(self) -> nativeview_abi::RustServiceHandle {
        nativeview_websocket::runtime_handle(self)
    }
    fn with<T>(&self, action: impl FnOnce(&mut Browser) -> Result<T, Status>) -> Result<T, Status> {
        REGISTRIES.with(|all| {
            let mut registry = all.try_borrow_mut().map_err(|_| Status::IoError)?;
            action(registry.get_mut(&self.0).ok_or(Status::NotFound)?)
        })
    }
}
impl WebSocketHybrid for Service {
    fn connect(&mut self, options: SocketOptions) -> Result<u64, Status> {
        self.with(|s| s.connect(options))
    }
    fn send_text(&mut self, id: u64, text: &str) -> Result<(), Status> {
        self.with(|s| s.send_text(id, text))
    }
    fn send_binary(&mut self, id: u64, data: SocketBinary) -> Result<(), Status> {
        self.with(|s| s.send_binary(id, data))
    }
    fn close(&mut self, id: u64, code: u16, reason: &str) -> Result<(), Status> {
        self.with(|s| s.close(id, code, reason))
    }
}
