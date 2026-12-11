//! Dev-only browser WebSocket client for binary `NV_HOT_PATCH` hot-reload patches (`feature = "dev"`).

use std::cell::RefCell;
use std::rc::Weak;

use nativeview_engine::HotPatchMsg;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::session_hot_reload::HotReloadAction;
use crate::session::WebAppSession;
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

pub(crate) fn connect_hot_reload(
    ws_url: &str,
    session: Weak<RefCell<WebAppSession>>,
) -> Result<HotReloadSocket, JsValue> {
    let socket = web_sys::WebSocket::new(ws_url)?;
    socket.set_binary_type(web_sys::BinaryType::Arraybuffer);
    set_hud_status("connecting", &format!("Hot reload: connecting ({ws_url})"));

    let gen_key = format!("nv:dev:pending_gen:{ws_url}");
    let (url_open, ws_open, key_open) = (ws_url.to_string(), socket.clone(), gen_key.clone());
    let on_open = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
        web_sys::console::log_1(&JsValue::from_str(&format!("[NV Web] Connected: {url_open}")));
        set_hud_status("connected", "Hot reload: connected");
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
                Ok(msg) => {
                    let g = match &msg {
                        HotPatchMsg::TemplatePatch { generation, .. }
                        | HotPatchMsg::DylibReload { generation, .. } => *generation,
                        _ => 0,
                    };
                    let debug_req_id = match &msg {
                        HotPatchMsg::DebugRequest { req_id, .. } => Some(*req_id),
                        _ => None,
                    };
                    match session.try_borrow_mut() {
                        Ok(mut s) => (g, s.handle_hot_patch(msg)),
                        Err(_) => {
                            if let Some(req_id) = debug_req_id {
                                let payload = nativeview_engine::devtools::DevToolsResponse::Error {
                                    code: 503,
                                    message: "web session busy (re-entrant debug request)".into(),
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
            let applied_ms = (nativeview_backend_web::performance_now_ms() - t0).max(0.0).round() as u64;
            match res {
                Ok(HotReloadAction::TemplatePatched {
                    generation,
                    mutations,
                    ..
                }) => {
                    let mut ms = String::new();
                    nativeview_abi::num::write_f64(&mut ms, (nativeview_backend_web::performance_now_ms() - t0).max(0.0));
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
                    build_ms,
                    ..
                }) => {
                    set_hud_status(
                        "reloading",
                        &format!("Reloading gen {generation} ({build_ms}ms)..."),
                    );
                    if let Some(w) = web_sys::window() {
                        if let Ok(Some(s)) = w.session_storage() {
                            let _ = s.set_item(&gen_key, &generation.to_string());
                        }
                        let _ = w.location().reload();
                    }
                }
                Ok(HotReloadAction::DevStatus {
                    message,
                    latency_ms,
                }) if !message.is_empty() => {
                    set_hud_status("connected", &format!("{message} ({latency_ms}ms)"));
                }
                Ok(HotReloadAction::DevStatus { .. }) => {}
                Ok(HotReloadAction::DebugResponse { req_id, payload }) => {
                    send_msg(
                        &ws_msg,
                        &HotPatchMsg::DebugResponse { req_id, payload },
                    );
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
