//! Browser `wasm32` mount entrypoint matching `export_web_component`'s generated
//! `mod.mount_nve_component(componentName, mountRoot, propsBytes, onEvent, hotReloadUrl)` contract.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Function, Uint8Array};
use nve_abi::{EventBatchBuf, FrameId, SurfaceId};
use nve_backend_web::WebBackend;
use nve_engine::{NveApp, StoreBackend, Viewport};
use nve_svg_web::SvgWebSystem;
use wasm_bindgen::prelude::*;

use crate::{create_embed_card_app, EmbedCardNveApp};

struct WebCardSession {
    frame_id: FrameId,
    app: EmbedCardNveApp,
    backend: WebBackend,
    on_event: Function,
}

impl Drop for WebCardSession {
    fn drop(&mut self) {
        self.backend.detach_dom();
    }
}

impl WebCardSession {
    fn commit_and_flush(&mut self) {
        self.frame_id = self.frame_id.next();
        let _ = self.app.commit_to(self.frame_id, &mut self.backend);
        self.flush_emitted_events();
    }

    fn flush_emitted_events(&mut self) {
        let on_event = self.on_event.clone();
        self.app.drain_emitted_custom_events(|name, payload| {
            let bytes = Uint8Array::from(payload);
            let _ = on_event.call2(&JsValue::NULL, &JsValue::from_str(name), &bytes.into());
        });
    }

    fn pump_dom_events(&mut self) {
        let mut batch = EventBatchBuf::new();
        self.backend.drain_events(&mut batch);
        if !batch.is_empty() && self.app.dispatch_events(batch.as_validated()) {
            self.commit_and_flush();
        } else {
            self.flush_emitted_events();
        }
    }
}

/// Live JS handle returned by [`mount_nve_component`] and owned by `<nve-embed-card>`.
#[wasm_bindgen]
pub struct EmbedCardWebHandle {
    session: Rc<RefCell<WebCardSession>>,
}

#[wasm_bindgen]
impl EmbedCardWebHandle {
    /// Applies updated binary `NveBinValue` map props from the Light-DOM Custom Element.
    pub fn set_props_binary(&mut self, props_bin: &[u8]) {
        if let Ok(mut guard) = self.session.try_borrow_mut()
            && guard.app.set_props_binary(props_bin).unwrap_or(false)
        {
            guard.commit_and_flush();
        }
    }

    /// Dispatches a named imperative command with optional `NveBinValue` payload bytes.
    pub fn dispatch_command_binary(&mut self, command_name: &str, payload_bin: &[u8]) {
        if let Ok(mut guard) = self.session.try_borrow_mut()
            && guard.app.dispatch_command_binary(command_name, payload_bin)
        {
            guard.commit_and_flush();
        }
    }
}

fn measure_element_viewport(el: &web_sys::Element) -> Viewport {
    let rect = el.get_bounding_client_rect();
    let dpr = web_sys::window()
        .map(|w| w.device_pixel_ratio() as f32)
        .unwrap_or(1.0)
        .max(1.0);
    Viewport {
        width: (rect.width() as f32).max(320.0),
        height: (rect.height() as f32).max(160.0),
        scale_factor: dpr,
    }
}

/// Standard `export_web_component` WASM mount entrypoint invoked by `<nve-embed-card>`.
#[wasm_bindgen]
pub fn mount_nve_component(
    _component_name: &str,
    mount_root: web_sys::Element,
    initial_props_bin: &[u8],
    on_event: Function,
    _hot_reload_url: Option<String>,
) -> Result<EmbedCardWebHandle, JsValue> {
    let viewport = measure_element_viewport(&mount_root);
    let mut backend = WebBackend::mount_into(mount_root);
    backend.table_registry_mut().register(SvgWebSystem);
    backend.set_viewport(SurfaceId::ROOT, viewport);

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
    }));
    session.borrow_mut().flush_emitted_events();

    let weak = Rc::downgrade(&session);
    session.borrow_mut().backend.set_on_event(move || {
        if let Some(rc) = weak.upgrade()
            && let Ok(mut guard) = rc.try_borrow_mut()
        {
            guard.pump_dom_events();
        }
    });

    Ok(EmbedCardWebHandle { session })
}
