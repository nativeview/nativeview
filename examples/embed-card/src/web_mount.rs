//! Browser `wasm32` mount entrypoint matching `export_web_component`'s generated
//! `mod.mount_nv_component(componentName, mountRoot, propsBytes, onEvent, hotReloadUrl)` contract.
//!
//! Uses interior mutability (`&self` methods + `RefCell` borrow release before invoking JS
//! callbacks) so synchronous JS/React event handlers that update props or dispatch commands never
//! trigger a `wasm-bindgen` aliasing trap or drop updates.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Array, Function, Uint8Array};
use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{NvApp, StoreBackend, Viewport};
use nativeview_svg_web::SvgWebSystem;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::{EmbedCardNvApp, create_embed_card_app};

type PendingEvents = (Function, Vec<(String, Vec<u8>)>);

struct WebCardSession {
    frame_id: FrameId,
    app: EmbedCardNvApp,
    backend: WebBackend,
    on_event: Function,
    last_viewport: Viewport,
}

impl Drop for WebCardSession {
    fn drop(&mut self) {
        self.backend.detach_dom();
    }
}

impl WebCardSession {
    fn commit_and_take_events(&mut self) -> PendingEvents {
        self.frame_id = self.frame_id.next();
        let _ = self.app.commit_to(self.frame_id, &mut self.backend);
        self.take_emitted_events()
    }

    fn take_emitted_events(&mut self) -> PendingEvents {
        let mut out = Vec::new();
        self.app.drain_emitted_custom_events(|name, payload| {
            out.push((name.to_owned(), payload.to_vec()));
        });
        (self.on_event.clone(), out)
    }

    fn pump_dom_events(&mut self) -> PendingEvents {
        const MAX_PASSES: usize = 3;
        let mut batch = EventBatchBuf::new();
        for _ in 0..MAX_PASSES {
            batch.clear();
            self.backend.drain_events(&mut batch);
            if batch.is_empty() {
                self.backend.refresh_visibility(self.app.surface().store());
                self.backend.drain_events(&mut batch);
                if batch.is_empty() {
                    break;
                }
            }
            if self.app.dispatch_events(batch.as_validated()) {
                self.frame_id = self.frame_id.next();
                let _ = self.app.commit_to(self.frame_id, &mut self.backend);
            }
        }
        self.take_emitted_events()
    }

    fn apply_viewport_if_changed(&mut self, next: Viewport) -> Option<PendingEvents> {
        if (next.width - self.last_viewport.width).abs() < 0.5
            && (next.height - self.last_viewport.height).abs() < 0.5
            && (next.scale_factor - self.last_viewport.scale_factor).abs() < 0.01
        {
            return None;
        }
        self.last_viewport = next;
        self.backend.set_viewport(SurfaceId::ROOT, next);
        if let Some(window) = web_sys::window() {
            self.backend.sync_browser_media_env(&window);
        }
        let (cb, mut events) = self.commit_and_take_events();
        let (_, vis_events) = self.pump_dom_events();
        events.extend(vis_events);
        Some((cb, events))
    }
}

/// Invokes JS `onEvent(name, Uint8Array)` strictly AFTER any `RefCell<WebCardSession>` borrow has
/// been dropped, allowing re-entrant `set_props_binary` / `dispatch_command_binary` calls.
fn deliver_events(on_event: &Function, events: Vec<(String, Vec<u8>)>) {
    for (name, payload) in events {
        let bytes = Uint8Array::from(payload.as_slice());
        let _ = on_event.call2(&JsValue::NULL, &JsValue::from_str(&name), &bytes.into());
    }
}

/// Live JS handle returned by [`mount_nv_component`] and owned by `<nativeview-embed-card>`.
#[wasm_bindgen]
pub struct EmbedCardWebHandle {
    session: Rc<RefCell<WebCardSession>>,
    resize_observer: Option<web_sys::ResizeObserver>,
    _resize_callback: Option<Closure<dyn FnMut(Array)>>,
}

impl Drop for EmbedCardWebHandle {
    fn drop(&mut self) {
        if let Some(observer) = self.resize_observer.take() {
            observer.disconnect();
        }
    }
}

#[wasm_bindgen]
impl EmbedCardWebHandle {
    /// Applies updated binary `NvBinValue` map props from the Light-DOM Custom Element.
    pub fn set_props_binary(&self, props_bin: &[u8]) {
        let pending = {
            let Ok(mut guard) = self.session.try_borrow_mut() else {
                return;
            };
            if guard.app.set_props_binary(props_bin).unwrap_or(false) {
                Some(guard.commit_and_take_events())
            } else {
                None
            }
        };
        if let Some((on_event, events)) = pending {
            deliver_events(&on_event, events);
        }
    }

    /// Dispatches a named imperative command with optional `NvBinValue` payload bytes.
    pub fn dispatch_command_binary(&self, command_name: &str, payload_bin: &[u8]) {
        let pending = {
            let Ok(mut guard) = self.session.try_borrow_mut() else {
                return;
            };
            if guard.app.dispatch_command_binary(command_name, payload_bin) {
                Some(guard.commit_and_take_events())
            } else {
                None
            }
        };
        if let Some((on_event, events)) = pending {
            deliver_events(&on_event, events);
        }
    }
}

fn measure_element_viewport(el: &web_sys::Element) -> Viewport {
    let rect = el.get_bounding_client_rect();
    let dpr = web_sys::window()
        .map(|w| w.device_pixel_ratio() as f32)
        .unwrap_or(1.0)
        .max(1.0);
    let raw_w = rect.width() as f32;
    let raw_h = rect.height() as f32;
    Viewport {
        width: if raw_w.is_finite() && raw_w > 0.0 { raw_w } else { 1.0 },
        height: if raw_h.is_finite() && raw_h > 0.0 { raw_h } else { 1.0 },
        scale_factor: dpr,
    }
}

/// Standard `export_web_component` WASM mount entrypoint invoked by `<nativeview-embed-card>`.
#[wasm_bindgen]
pub fn mount_nv_component(
    _component_name: &str,
    mount_root: web_sys::Element,
    initial_props_bin: &[u8],
    on_event: Function,
    _hot_reload_url: Option<String>,
) -> Result<EmbedCardWebHandle, JsValue> {
    let viewport = measure_element_viewport(&mount_root);
    let observe_el = mount_root.clone();
    let mut backend = WebBackend::mount_into(mount_root);
    backend.table_registry_mut().register(SvgWebSystem);
    backend.set_viewport(SurfaceId::ROOT, viewport);
    if let Some(window) = web_sys::window() {
        backend.sync_browser_media_env(&window);
    }

    let mut app = create_embed_card_app(SurfaceId::ROOT);
    let _ = app.set_props_binary(initial_props_bin);
    let frame_id = FrameId(1);
    app.commit_to(frame_id, &mut backend)
        .map_err(|e| JsValue::from_str(&format!("initial EmbedCard frame commit failed: {e}")))?;

    let session = Rc::new(RefCell::new(WebCardSession {
        frame_id,
        app,
        backend,
        on_event,
        last_viewport: viewport,
    }));

    let (init_cb, init_events) = session.borrow_mut().take_emitted_events();
    deliver_events(&init_cb, init_events);

    let weak_events = Rc::downgrade(&session);
    session.borrow_mut().backend.set_on_event(move || {
        let Some(rc) = weak_events.upgrade() else {
            return;
        };
        let pending = {
            let Ok(mut guard) = rc.try_borrow_mut() else {
                return;
            };
            guard.pump_dom_events()
        };
        deliver_events(&pending.0, pending.1);
    });

    let weak_resize = Rc::downgrade(&session);
    let resize_el = observe_el.clone();
    let resize_cb = Closure::<dyn FnMut(Array)>::new(move |_entries: Array| {
        let Some(rc) = weak_resize.upgrade() else {
            return;
        };
        let next_vp = measure_element_viewport(&resize_el);
        let pending = {
            let Ok(mut guard) = rc.try_borrow_mut() else {
                return;
            };
            guard.apply_viewport_if_changed(next_vp)
        };
        if let Some((cb, events)) = pending {
            deliver_events(&cb, events);
        }
    });
    let resize_observer = web_sys::ResizeObserver::new(resize_cb.as_ref().unchecked_ref()).ok();
    if let Some(observer) = resize_observer.as_ref() {
        observer.observe(&observe_el);
    }

    Ok(EmbedCardWebHandle {
        session,
        resize_observer,
        _resize_callback: Some(resize_cb),
    })
}
