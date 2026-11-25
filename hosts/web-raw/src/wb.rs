//! Baseline: the same `NveApp` driven through `wasm-bindgen` + `nve-backend-web` (`WebBackend`),
//! following `hosts/web-shell` (`WebAppSession`): frame 0, then a root `Layout` event carrying the
//! container size.

use std::cell::RefCell;
use std::rc::Rc;

use nve_abi::{encode_events, EventPayload, NativeEvent, NativeEventKind, ROOT_NODE_ID};
use nve_backend_web::WebBackend;
use nve_engine::{NveApp, RenderBackend};
use wasm_bindgen::prelude::*;

use crate::App;

struct Host {
    app: App,
    backend: WebBackend,
    frame_id: u64,
}

impl Host {
    fn frame(&mut self) {
        self.frame_id += 1;
        let bytes = self.app.render(self.frame_id);
        let _ = self.backend.submit_frame(bytes);
    }

    fn dispatch(&mut self, events: &[NativeEvent]) {
        if !events.is_empty() && self.app.dispatch_events(&encode_events(events)) {
            self.frame();
        }
    }
}

#[wasm_bindgen(start)]
pub fn start() {
    let container = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("app"))
        .expect("#app");
    let (width, height) = (container.client_width() as f32, container.client_height() as f32);
    let host = Rc::new(RefCell::new(Host {
        app: App::create(1),
        backend: WebBackend::mount_into(container),
        frame_id: 0,
    }));
    let weak = Rc::downgrade(&host);
    host.borrow_mut().backend.set_render_callback(move || {
        // Like hosts/web-shell: a DOM event fired synchronously by a mutation inside
        // `submit_frame` (e.g. blur of a removed input) stays queued until the next pump.
        let Some(host) = weak.upgrade() else { return };
        let Ok(mut host) = host.try_borrow_mut() else { return };
        let events = host.backend.drain_events();
        host.dispatch(&events);
    });
    let mut h = host.borrow_mut();
    h.frame();
    h.dispatch(&[NativeEvent {
        surface_id: 1,
        node_id: ROOT_NODE_ID,
        timestamp_us: 0,
        kind: NativeEventKind::Layout,
        payload: EventPayload::Layout { x: 0.0, y: 0.0, width, height },
    }]);
    drop(h);
    std::mem::forget(host);
}
