//! Dev-only browser WebSocket client for binary `NV_HOT_PATCH` hot-reload patches (`feature = "dev"`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use nativeview_engine::HotPatchMsg;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use crate::session::WebAppSession;
use crate::session_hot_reload::HotReloadAction;
use crate::wasm_api::{nv_extract_binary_message, set_hud_status};

/// Detaches every WebSocket callback and closes `socket` quietly during RAII teardown.
pub(crate) fn close_socket_quiet(socket: &web_sys::WebSocket) {
    socket.set_onopen(None);
    socket.set_onmessage(None);
    socket.set_onerror(None);
    socket.set_onclose(None);
    let _ = socket.close();
}

pub(crate) struct HotReloadSocket {
    socket: web_sys::WebSocket,
    _on_open: Closure<dyn FnMut(web_sys::Event)>,
    _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _on_error: Closure<dyn FnMut(web_sys::ErrorEvent)>,
    _on_close: Closure<dyn FnMut(web_sys::CloseEvent)>,
}

impl Drop for HotReloadSocket {
    fn drop(&mut self) {
        close_socket_quiet(&self.socket);
    }
}

fn send_msg(ws: &web_sys::WebSocket, msg: &HotPatchMsg) {
    if ws.ready_state() == web_sys::WebSocket::OPEN
        && let Ok(b) = msg.to_bytes()
    {
        let _ = ws.send_with_u8_array(&b);
    }
}

/// Gets the bytes of a `DevToolsResponse`.
type Reply = Box<dyn FnOnce(Vec<u8>)>;

/// Questions of this page to `nv dev`.
#[derive(Default)]
struct Asked {
    socket: Option<web_sys::WebSocket>,
    last_id: u64,
    waiting: HashMap<u64, Reply>,
}

/// Listener invoked when `HotPatchMsg::DevStatus` arrives over the page's hot-reload socket.
pub type DevStatusListener = Rc<dyn Fn(&str)>;

thread_local! {
    static ASKED: RefCell<Asked> = RefCell::default();
    static DEV_STATUS_LISTENER: RefCell<Option<DevStatusListener>> = const { RefCell::new(None) };
}

/// Registers (or clears) a listener receiving live `HotPatchMsg::DevStatus` messages for the
/// mounted in-page DevTools dock.
pub fn set_dev_status_listener(listener: Option<DevStatusListener>) {
    DEV_STATUS_LISTENER.with_borrow_mut(|slot| *slot = listener);
}

fn notify_dev_status(message: &str) {
    let listener = DEV_STATUS_LISTENER.with_borrow(Clone::clone);
    if let Some(cb) = listener {
        cb(message);
    }
}

/// Sends the bytes of a `DevToolsRequest` to `nv dev`, for the DevTools inside of the page. `reply`
/// gets the answer later, or nothing at all when the connection ends before. `false`: there is no
/// connection.
pub fn ask_nv_dev(payload: Vec<u8>, reply: impl FnOnce(Vec<u8>) + 'static) -> bool {
    ASKED.with_borrow_mut(|asked| {
        let Some(socket) = asked
            .socket
            .clone()
            .filter(|s| s.ready_state() == web_sys::WebSocket::OPEN)
        else {
            return false;
        };
        asked.last_id += 1;
        asked.waiting.insert(asked.last_id, Box::new(reply));
        send_msg(
            &socket,
            &HotPatchMsg::DebugRequest {
                req_id: asked.last_id,
                payload,
            },
        );
        true
    })
}

/// Passes an answer of `nv dev` on.
fn answered(req_id: u64, payload: Vec<u8>) {
    // The reply may ask again.
    let reply = ASKED.with_borrow_mut(|asked| asked.waiting.remove(&req_id));
    if let Some(reply) = reply {
        reply(payload);
    }
}

pub(crate) fn connect_hot_reload(
    ws_url: &str,
    surface_id: nativeview_abi::SurfaceId,
    mount_id: &str,
    current_build_gen: u64,
    session: Weak<RefCell<WebAppSession>>,
) -> Result<HotReloadSocket, JsValue> {
    let socket = web_sys::WebSocket::new(ws_url)?;
    socket.set_binary_type(web_sys::BinaryType::Arraybuffer);
    set_hud_status("connecting", &format!("Hot reload: connecting ({ws_url})"));

    let gen_key = format!("nv:dev:pending_gen:{ws_url}");
    let state_key = crate::session::hot_reload::reload_state_slot_key(ws_url, surface_id, mount_id);
    let (url_open, ws_open, key_open) = (ws_url.to_string(), socket.clone(), gen_key.clone());
    let on_open = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
        web_sys::console::log_1(&JsValue::from_str(&format!(
            "[NV Web] Connected: {url_open}"
        )));
        set_hud_status("connected", "Hot reload: connected");
        ASKED.with_borrow_mut(|asked| {
            *asked = Asked {
                socket: Some(ws_open.clone()),
                ..Asked::default()
            }
        });
        let win = web_sys::window();
        let reloaded_generation = win
            .as_ref()
            .and_then(|w| w.session_storage().ok().flatten())
            .and_then(|s| {
                let g = s
                    .get_item(&key_open)
                    .ok()
                    .flatten()
                    .and_then(|v| v.parse().ok());
                let _ = s.remove_item(&key_open);
                g
            })
            .unwrap_or(0);
        let bundle_hash = win
            .and_then(|w| js_sys::Reflect::get(&w, &JsValue::from_str("__nvBundleHash")).ok())
            .and_then(|v| v.as_string())
            .unwrap_or_default();
        send_msg(
            &ws_open,
            &HotPatchMsg::ClientHello {
                client_kind: "web".into(),
                bundle_hash,
                reloaded_generation,
            },
        );
    });

    let ws_msg = socket.clone();
    let on_message =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |ev: web_sys::MessageEvent| {
            let t0 = nativeview_backend_web::performance_now_ms();
            let bytes = nv_extract_binary_message(&ev.data());
            let Some(session) = (!bytes.is_empty()).then(|| session.upgrade()).flatten() else {
                return;
            };
            let (msg_gen, res) = match HotPatchMsg::from_bytes(&bytes) {
                Ok(HotPatchMsg::DebugResponse { req_id, payload }) => {
                    return answered(req_id, payload);
                }
                Ok(msg) => {
                    let g = msg.generation_to_acknowledge().unwrap_or(0);
                    let debug_req_id = match &msg {
                        HotPatchMsg::DebugRequest { req_id, .. } => Some(*req_id),
                        _ => None,
                    };
                    match session.try_borrow_mut() {
                        Ok(mut s) => (g, s.handle_hot_patch(msg)),
                        Err(_) => {
                            if let Some(req_id) = debug_req_id {
                                let payload =
                                    nativeview_engine::devtools::DevToolsResponse::Error {
                                        code: 503,
                                        message: "web session busy (re-entrant debug request)"
                                            .into(),
                                    }
                                    .to_bytes()
                                    .unwrap_or_default();
                                (g, Ok(HotReloadAction::DebugResponse { req_id, payload }))
                            } else {
                                (g, Err("web session busy (re-entrant hot patch)".into()))
                            }
                        }
                    }
                }
                Err(e) => (0, Err(format!("invalid NV_HOT_PATCH frame: {e}"))),
            };
            let applied_ms = (nativeview_backend_web::performance_now_ms() - t0)
                .max(0.0)
                .round() as u64;
            match res {
                Ok(HotReloadAction::Patched {
                    generation,
                    mutations,
                }) => {
                    let mut ms = String::new();
                    nativeview_abi::num::write_f64(
                        &mut ms,
                        (nativeview_backend_web::performance_now_ms() - t0).max(0.0),
                    );
                    set_hud_status("patched", &format!("Patched gen {generation} ({ms}ms)"));
                    send_msg(
                        &ws_msg,
                        &HotPatchMsg::ReloadAck {
                            generation,
                            ok: true,
                            applied: mutations > 0,
                            applied_ms,
                            detail: String::new(),
                        },
                    );
                }
                Ok(HotReloadAction::ReloadPage {
                    generation,
                    base_generation,
                    build_ms,
                    place_remap,
                    ..
                }) => {
                    set_hud_status(
                        "reloading",
                        &format!("Reloading gen {generation} ({build_ms}ms)..."),
                    );
                    if let Some(w) = web_sys::window() {
                        if let Ok(Some(s)) = w.session_storage() {
                            if let Err(err) = s.set_item(&gen_key, &generation.to_string()) {
                                web_sys::console::warn_1(&err);
                            }
                            if let Ok(mut guard) = session.try_borrow_mut()
                                && let Some(raw) = guard.snapshot_all_state()
                            {
                                let encoded = crate::session::hot_reload::encode_reload_state(
                                    generation,
                                    &raw,
                                    base_generation,
                                    current_build_gen,
                                    &place_remap,
                                );
                                if let Err(err) = s.set_item(&state_key, &encoded) {
                                    web_sys::console::warn_1(&err);
                                }
                            }
                        }
                        let _ = w.location().reload();
                    }
                }
                Ok(HotReloadAction::DevStatus {
                    message,
                    latency_ms,
                }) => {
                    if !message.is_empty() {
                        set_hud_status("connected", &format!("{message} ({latency_ms}ms)"));
                    }
                    notify_dev_status(&message);
                }
                Ok(HotReloadAction::DebugResponse { req_id, payload }) => {
                    send_msg(&ws_msg, &HotPatchMsg::DebugResponse { req_id, payload });
                }
                Err(detail) => {
                    web_sys::console::warn_1(&JsValue::from_str(&format!(
                        "[NV HotReload] {detail}"
                    )));
                    send_msg(
                        &ws_msg,
                        &HotPatchMsg::ReloadAck {
                            generation: msg_gen,
                            ok: false,
                            applied: false,
                            applied_ms,
                            detail,
                        },
                    );
                }
            }
        });

    let on_error = Closure::<dyn FnMut(web_sys::ErrorEvent)>::new(move |_| {
        set_hud_status("offline", "Hot reload: offline")
    });
    let on_close = Closure::<dyn FnMut(web_sys::CloseEvent)>::new(move |_| {
        set_hud_status("offline", "Hot reload: disconnected")
    });
    socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    socket.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
    Ok(HotReloadSocket {
        socket,
        _on_open: on_open,
        _on_message: on_message,
        _on_error: on_error,
        _on_close: on_close,
    })
}
