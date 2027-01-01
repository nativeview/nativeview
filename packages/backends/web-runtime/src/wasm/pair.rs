//! Browser `wasm32` [`PairedWebHost`] live binary WebSocket pairing client (`NvWireFrame`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_engine::Viewport;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::pairing::PairedWebSession;
use crate::session::DEFAULT_SURFACE_ID;
use crate::wasm::window_env::{
    deliver_env_changes_to_paired, EnvSignals, EnvSyncHandler, WindowEnv, WindowEnvGuard,
    WindowEnvTarget,
};
use crate::wasm_api::{nv_extract_binary_message, set_hud_status};
use crate::wasm_hotreload::close_socket_quiet;
use crate::wasm_wake::{browser_viewport, install_resize_listener, WindowResizeListener};

/// Adds the table plugins of the host to the backend of a paired page.
pub type PairSystemsRegistrar = fn(&mut WebBackend);
/// Registers the tables that the dev server may send.
pub type PairTablesRegistrar = fn();

thread_local! {
    static ACTIVE_PAIRED_HOST: RefCell<Option<ActivePairedHost>> = const { RefCell::new(None) };
    static NEXT_PAIRED_GENERATION: Cell<u64> = const { Cell::new(1) };
}

struct PairSocketHandle {
    socket: web_sys::WebSocket,
    _on_open: Closure<dyn FnMut(web_sys::Event)>,
    _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _on_error: Closure<dyn FnMut(web_sys::ErrorEvent)>,
    _on_close: Closure<dyn FnMut(web_sys::CloseEvent)>,
}

impl Drop for PairSocketHandle {
    fn drop(&mut self) {
        close_socket_quiet(&self.socket);
    }
}

struct ActivePairedHost {
    generation: u64,
    _session: Rc<RefCell<PairedWebSession>>,
    _owned_socket: Option<PairSocketHandle>,
    _resize_listener: Option<WindowResizeListener>,
    _window_env: WindowEnvGuard,
}

struct PairedSyncHandler<'a> {
    window: &'a web_sys::Window,
    session: &'a mut PairedWebSession,
    socket: &'a RefCell<Option<web_sys::WebSocket>>,
}

impl EnvSyncHandler for PairedSyncHandler<'_> {
    fn refresh_media(&mut self, pump_if_changed: bool) {
        if self.session.backend_mut().sync_browser_media_env(self.window)
            && pump_if_changed
            && self.session.refresh_visibility_and_queue_events()
        {
            flush_all_outbound(self.session, self.socket.borrow().as_ref());
        }
    }

    fn deliver_env(&mut self, prev: &WindowEnv, next: &WindowEnv) {
        if deliver_env_changes_to_paired(self.session, prev, next) {
            flush_all_outbound(self.session, self.socket.borrow().as_ref());
        }
    }
}

struct PairedEnvTarget {
    window: web_sys::Window,
    session: std::rc::Weak<RefCell<PairedWebSession>>,
    socket: Rc<RefCell<Option<web_sys::WebSocket>>>,
}

impl WindowEnvTarget for PairedEnvTarget {
    fn try_sync(&self, run: &mut dyn FnMut(&mut dyn EnvSyncHandler)) -> bool {
        let Some(session) = self.session.upgrade() else {
            return true;
        };
        let Ok(mut guard) = session.try_borrow_mut() else {
            return false;
        };
        let mut handler = PairedSyncHandler {
            window: &self.window,
            session: &mut guard,
            socket: &self.socket,
        };
        run(&mut handler);
        true
    }

    fn schedule_retry(
        &self,
        state: &Rc<crate::wasm::window_env::EnvState>,
        target: &Rc<dyn WindowEnvTarget>,
    ) {
        crate::wasm::window_env::schedule_target_microtask_retry(state, target);
    }
}

fn send_binary_if_open(socket: &web_sys::WebSocket, bytes: &[u8]) {
    if bytes.is_empty() || socket.ready_state() != web_sys::WebSocket::OPEN {
        return;
    }
    let _ = socket.send_with_u8_array(bytes);
}

fn flush_all_outbound(session: &mut PairedWebSession, socket: Option<&web_sys::WebSocket>) {
    let Some(ws) = socket else {
        return;
    };
    while let Some(extra) = session.take_outbound_message() {
        send_binary_if_open(ws, &extra);
    }
}

fn update_paired_hud(session: &PairedWebSession) {
    if session.is_connected() {
        set_hud_status(
            "connected",
            &format!(
                "Paired WS · seq #{} ({} frames)",
                session.last_applied_seq(),
                session.frames_received()
            ),
        );
    }
}

/// Pure-Rust live `NvWireFrame` binary WebSocket thin-client host for browser WASM, wrapped by
/// host `#[wasm_bindgen]` entrypoints that supply explicit table/system registrars.
pub struct PairedWebHost {
    mount_id: String,
    generation: u64,
    session: Rc<RefCell<PairedWebSession>>,
    socket: Rc<RefCell<Option<web_sys::WebSocket>>>,
}

impl PairedWebHost {
    /// Mounts into `mount_id` without a connection; the caller passes the messages on.
    pub fn create_paired(
        mount_id: &str,
        token: &str,
        register_systems: PairSystemsRegistrar,
        register_tables: PairTablesRegistrar,
    ) -> Result<PairedWebHost, JsValue> {
        Self::mount_internal(mount_id, token, None, register_systems, register_tables)
    }

    /// Mounts into `mount_id` and connects to the dev server at `url`.
    pub fn connect_pair_ws(
        mount_id: &str,
        url: &str,
        token: &str,
        register_systems: PairSystemsRegistrar,
        register_tables: PairTablesRegistrar,
    ) -> Result<PairedWebHost, JsValue> {
        Self::mount_internal(mount_id, token, Some(url), register_systems, register_tables)
    }

    /// Sends events of the page over `socket` from now on.
    pub fn attach_pair_socket(&self, socket: web_sys::WebSocket) {
        socket.set_binary_type(web_sys::BinaryType::Arraybuffer);
        *self.socket.borrow_mut() = Some(socket);
    }

    /// The first message to the dev server.
    pub fn build_pair_hello(&self) -> Vec<u8> {
        self.session.borrow_mut().build_hello()
    }

    /// Applies a message of the dev server and returns the answer.
    pub fn on_pair_binary_message(&self, raw: &[u8]) -> Result<Vec<u8>, JsValue> {
        let mut guard = self.session.borrow_mut();
        let reply = guard
            .on_pair_binary_message(raw)
            .map_err(|e| JsValue::from_str(&e))?;
        update_paired_hud(&guard);
        Ok(reply)
    }

    /// The next message for the dev server that no event caused.
    pub fn take_outbound_message(&self) -> Option<Vec<u8>> {
        self.session.borrow_mut().take_outbound_message()
    }

    /// The events of the page since the last call, as one message.
    pub fn flush_dom_events(&self) -> Result<Option<Vec<u8>>, JsValue> {
        self.session
            .borrow_mut()
            .drain_dom_events_as_wire_frame()
            .map_err(|e| JsValue::from_str(&e))
    }

    /// Tells the dev server another size. Returns the message that was sent.
    pub fn dispatch_viewport_resize(
        &self,
        width: f32,
        height: f32,
    ) -> Result<Option<Vec<u8>>, JsValue> {
        let scale_factor = web_sys::window()
            .map(|w| w.device_pixel_ratio() as f32)
            .filter(|d| d.is_finite() && *d > 0.0)
            .unwrap_or(1.0);
        let pkt = self
            .session
            .borrow_mut()
            .encode_viewport_resize(Viewport {
                width,
                height,
                scale_factor,
            })
            .map_err(|e| JsValue::from_str(&e))?;
        if let (Some(bytes), Some(ws)) = (pkt.as_deref(), self.socket.borrow().as_ref()) {
            send_binary_if_open(ws, bytes);
        }
        Ok(pkt)
    }

    /// Tells the dev server about a key. Returns the message that was sent.
    pub fn dispatch_keydown(
        &self,
        key: &str,
        meta: bool,
        ctrl: bool,
    ) -> Result<Option<Vec<u8>>, JsValue> {
        let pkt = self
            .session
            .borrow_mut()
            .encode_keydown(key, meta, ctrl)
            .map_err(|e| JsValue::from_str(&e))?;
        if let (Some(bytes), Some(ws)) = (pkt.as_deref(), self.socket.borrow().as_ref()) {
            send_binary_if_open(ws, bytes);
        }
        Ok(pkt)
    }

    /// Whether the dev server has answered the first message.
    pub fn is_connected(&self) -> bool {
        self.session.borrow().is_connected()
    }

    /// The number that the dev server gave this page.
    pub fn session_id(&self) -> u32 {
        self.session.borrow().session_id()
    }

    /// How many frames the dev server has sent.
    pub fn frames_received(&self) -> u64 {
        self.session.borrow().frames_received()
    }

    /// How many nodes the page has.
    pub fn node_count(&self) -> usize {
        self.session.borrow().node_count()
    }

    /// The markup of the page.
    pub fn render_html(&self) -> String {
        self.session.borrow().render_html()
    }

    /// Says goodbye to the dev server and closes the connection.
    pub fn disconnect(&self) {
        if let (Some(bye), Some(ws)) = (
            self.session.borrow_mut().build_bye(),
            self.socket.borrow().as_ref(),
        ) {
            send_binary_if_open(ws, &bye);
            let _ = ws.close();
        }
        *self.socket.borrow_mut() = None;

        let removed = ACTIVE_PAIRED_HOST.with(|slot| {
            let mut guard = slot.borrow_mut();
            if guard
                .as_ref()
                .is_some_and(|active| active.generation == self.generation)
            {
                guard.take().is_some()
            } else {
                false
            }
        });
        if removed {
            if let Some(el) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(&self.mount_id))
            {
                el.set_text_content(None);
            }
            set_hud_status("offline", "Paired WS: disconnected");
        }
    }
}

impl PairedWebHost {
    fn mount_internal(
        mount_id: &str,
        token: &str,
        ws_url: Option<&str>,
        register_systems: PairSystemsRegistrar,
        register_tables: PairTablesRegistrar,
    ) -> Result<PairedWebHost, JsValue> {
        if token.trim().is_empty() {
            return Err(JsValue::from_str("pairing token cannot be empty"));
        }

        let window =
            web_sys::window().ok_or_else(|| JsValue::from_str("missing global window"))?;
        let document = window
            .document()
            .ok_or_else(|| JsValue::from_str("missing window.document"))?;
        let container = document
            .get_element_by_id(mount_id)
            .ok_or_else(|| JsValue::from_str(&format!("root element '#{mount_id}' not found")))?;

        let viewport = browser_viewport(&container);
        let container_for_resize = container.clone();
        let backend = WebBackend::mount_into(container);
        let surface_id: SurfaceId = DEFAULT_SURFACE_ID;
        let mut session_val = PairedWebSession::new_with_registrar(
            surface_id,
            backend,
            viewport,
            token.trim(),
            register_systems,
            register_tables,
        );
        session_val.backend_mut().sync_browser_media_env(&window);
        let session = Rc::new(RefCell::new(session_val));
        let socket_slot: Rc<RefCell<Option<web_sys::WebSocket>>> = Rc::new(RefCell::new(None));

        let drain_and_send = |session: &Rc<RefCell<PairedWebSession>>,
                              socket: &Rc<RefCell<Option<web_sys::WebSocket>>>| {
            let Ok(mut guard) = session.try_borrow_mut() else {
                return false;
            };
            match guard.drain_dom_events_as_wire_frame() {
                Ok(Some(pkt)) => {
                    if let Some(ws) = socket.borrow().as_ref() {
                        send_binary_if_open(ws, &pkt);
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    web_sys::console::warn_1(&JsValue::from_str(&format!(
                        "[NV Pair] Failed to encode DOM InputEvents: {err}"
                    )));
                }
            }
            true
        };
        let session_for_events = Rc::downgrade(&session);
        let socket_for_events = Rc::clone(&socket_slot);
        let retry_scheduled = Rc::new(Cell::new(false));
        session
            .borrow_mut()
            .backend_mut()
            .set_on_event(move || {
                let Some(sess) = session_for_events.upgrade() else {
                    return;
                };
                if !drain_and_send(&sess, &socket_for_events) && !retry_scheduled.replace(true) {
                    let retry_sess = Rc::downgrade(&sess);
                    let retry_sock = Rc::clone(&socket_for_events);
                    let retry_flag = Rc::clone(&retry_scheduled);
                    crate::wasm_wake::queue_microtask(move || {
                        retry_flag.set(false);
                        if let Some(sess) = retry_sess.upgrade() {
                            let _ = drain_and_send(&sess, &retry_sock);
                        }
                    });
                }
            });

        let session_for_resize = Rc::downgrade(&session);
        let socket_for_resize = Rc::clone(&socket_slot);
        let resize_listener =
            install_resize_listener(&window, container_for_resize, move |next_vp| {
                let Some(session_for_resize) = session_for_resize.upgrade() else {
                    return;
                };
                let Ok(mut guard) = session_for_resize.try_borrow_mut() else {
                    return;
                };
                if let Ok(Some(pkt)) = guard.encode_viewport_resize(next_vp)
                    && let Some(ws) = socket_for_resize.borrow().as_ref()
                {
                    send_binary_if_open(ws, &pkt);
                }
            });

        let window_env = WindowEnvGuard::install_with_target(
            &window,
            Rc::new(PairedEnvTarget {
                window: window.clone(),
                session: Rc::downgrade(&session),
                socket: Rc::clone(&socket_slot),
            }),
            EnvSignals::NONE,
        );

        let owned_socket = if let Some(url) = ws_url {
            Some(open_managed_pair_socket(
                url,
                Rc::downgrade(&session),
                Rc::clone(&socket_slot),
            )?)
        } else {
            set_hud_status("connecting", "Pair: waiting for socket…");
            None
        };

        let generation = NEXT_PAIRED_GENERATION.with(|counter| {
            let next = counter.get();
            counter.set(next.wrapping_add(1));
            next
        });

        ACTIVE_PAIRED_HOST.with(|slot| {
            *slot.borrow_mut() = Some(ActivePairedHost {
                generation,
                _session: Rc::clone(&session),
                _owned_socket: owned_socket,
                _resize_listener: resize_listener,
                _window_env: window_env,
            });
        });

        Ok(PairedWebHost {
            mount_id: mount_id.to_string(),
            generation,
            session,
            socket: socket_slot,
        })
    }
}

fn open_managed_pair_socket(
    ws_url: &str,
    session: std::rc::Weak<RefCell<PairedWebSession>>,
    socket_slot: Rc<RefCell<Option<web_sys::WebSocket>>>,
) -> Result<PairSocketHandle, JsValue> {
    let socket = web_sys::WebSocket::new(ws_url)?;
    socket.set_binary_type(web_sys::BinaryType::Arraybuffer);
    *socket_slot.borrow_mut() = Some(socket.clone());
    set_hud_status("connecting", &format!("Pair: connecting ({ws_url})"));

    let session_open = session.clone();
    let ws_open = socket.clone();
    let url_open = ws_url.to_string();
    let on_open = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
        let Some(session_open) = session_open.upgrade() else {
            return;
        };
        let Ok(mut guard) = session_open.try_borrow_mut() else {
            return;
        };
        let hello = guard.build_hello();
        send_binary_if_open(&ws_open, &hello);
        web_sys::console::log_1(&JsValue::from_str(&format!(
            "[NV Pair] Binary WebSocket opened ({url_open}); sent NvWireFrame Hello ({} bytes)",
            hello.len()
        )));
        set_hud_status("connecting", "Pair: authenticating…");
    });

    let session_msg = session;
    let ws_msg = socket.clone();
    let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
        move |ev: web_sys::MessageEvent| {
            let Some(session_msg) = session_msg.upgrade() else {
                return;
            };
            let bytes = nv_extract_binary_message(&ev.data());
            if bytes.is_empty() {
                return;
            }
            let Ok(mut guard) = session_msg.try_borrow_mut() else {
                return;
            };
            match guard.on_pair_binary_message(&bytes) {
                Ok(reply) => {
                    send_binary_if_open(&ws_msg, &reply);
                    flush_all_outbound(&mut guard, Some(&ws_msg));
                    update_paired_hud(&guard);
                }
                Err(err) => {
                    web_sys::console::warn_1(&JsValue::from_str(&format!(
                        "[NV Pair] Binary message error: {err}"
                    )));
                    set_hud_status("offline", &format!("Pair error: {err}"));
                }
            }
        },
    );

    let url_err = ws_url.to_string();
    let on_error = Closure::<dyn FnMut(web_sys::ErrorEvent)>::new(move |_| {
        web_sys::console::warn_1(&JsValue::from_str(&format!(
            "[NV Pair] WebSocket error on {url_err}"
        )));
        set_hud_status("offline", "Pair: socket error");
    });

    let on_close = Closure::<dyn FnMut(web_sys::CloseEvent)>::new(move |_| {
        web_sys::console::log_1(&JsValue::from_str("[NV Pair] WebSocket closed"));
        set_hud_status("offline", "Pair: disconnected");
    });

    socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    socket.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));

    Ok(PairSocketHandle {
        socket,
        _on_open: on_open,
        _on_message: on_message,
        _on_error: on_error,
        _on_close: on_close,
    })
}
