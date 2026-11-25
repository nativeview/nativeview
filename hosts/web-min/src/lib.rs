//! Minimal browser host: mount one NVE app into `#<mount_id>`, render frame 0, and re-render on
//! DOM events. Everything else the full `nve-web-shell` does is deliberately absent so the size
//! delta of those features can be measured (see docs/research/wasm-size/architecture.md).
#![cfg(target_arch = "wasm32")]

#[cfg(not(feature = "js-apply"))]
use std::cell::RefCell;
#[cfg(not(feature = "js-apply"))]
use std::rc::Rc;

use nve_abi::{FrameId, NativeEvent};
use wasm_bindgen::prelude::*;

#[cfg(feature = "js-apply")]
mod js_apply {
    use super::*;
    use std::cell::RefCell;
    // `RefCell` is imported at the crate root only without `js-apply`.

    #[wasm_bindgen]
    extern "C" {
        /// JS interpreter applies one whole `CommandBuffer` (view into linear memory).
        fn nve_apply(frame: &[u8]);
    }

    thread_local! {
        static APP: RefCell<Option<(Box<dyn App>, FrameId)>> = const { RefCell::new(None) };
    }

    fn render(slot: &mut (Box<dyn App>, FrameId)) {
        let bytes = slot.0.frame(slot.1);
        slot.1 += 1;
        nve_apply(&bytes);
    }

    pub(crate) fn mount(app: Box<dyn App>) {
        APP.with(|c| {
            let mut c = c.borrow_mut();
            render(c.insert((app, 1)));
        });
    }

    /// JS hands back one encoded `EventRing` batch per DOM event burst.
    #[wasm_bindgen]
    pub fn nve_events(batch: &[u8]) {
        let Ok(events) = nve_abi::decode_events(batch) else { return };
        APP.with(|c| {
            if let Some(slot) = c.borrow_mut().as_mut()
                && slot.0.dispatch(&events)
            {
                render(slot);
            }
        });
    }
}

trait App {
    fn frame(&mut self, id: FrameId) -> Vec<u8>;
    fn dispatch(&mut self, events: &[NativeEvent]) -> bool;
}

#[cfg(any(feature = "counter", feature = "probe"))]
impl App for nve_dioxus::DioxusSurface {
    fn frame(&mut self, id: FrameId) -> Vec<u8> {
        self.render_frame(id).2
    }
    fn dispatch(&mut self, events: &[NativeEvent]) -> bool {
        self.dispatch_events(events)
    }
}

#[cfg(feature = "studio")]
impl App for nve_studio_workspace::StudioWorkspaceModule {
    fn frame(&mut self, id: FrameId) -> Vec<u8> {
        nve_engine::NveApp::render(self, id).to_vec()
    }
    fn dispatch(&mut self, events: &[NativeEvent]) -> bool {
        nve_engine::NveApp::dispatch_events(self, &nve_abi::encode_events(events))
    }
}

#[cfg(not(feature = "js-apply"))]
use nve_backend_web::WebBackend;
#[cfg(not(feature = "js-apply"))]
use nve_engine::{RenderBackend, Viewport};

#[cfg(not(feature = "js-apply"))]
struct Session {
    app: Box<dyn App>,
    backend: WebBackend,
    next: FrameId,
}

#[cfg(not(feature = "js-apply"))]
impl Session {
    fn render(&mut self) {
        let bytes = self.app.frame(self.next);
        self.next += 1;
        if let Err(e) = self.backend.submit_frame(&bytes) {
            web_sys::console::error_1(&JsValue::from_str(&e.to_string()));
        }
    }
}

#[cfg(not(feature = "js-apply"))]
thread_local! {
    static SESSION: RefCell<Option<Rc<RefCell<Session>>>> = const { RefCell::new(None) };
}

#[cfg(feature = "js-apply")]
fn mount(_mount_id: &str, app: Box<dyn App>) -> Result<(), JsValue> {
    js_apply::mount(app);
    Ok(())
}

#[cfg(not(feature = "js-apply"))]
fn mount(mount_id: &str, app: Box<dyn App>) -> Result<(), JsValue> {
    let el = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(mount_id))
        .ok_or_else(|| JsValue::from_str("mount element not found"))?;
    let rect = el.get_bounding_client_rect();
    let mut backend = WebBackend::mount_into(el);
    backend.set_viewport(
        1,
        Viewport { width: rect.width() as f32, height: rect.height() as f32, scale_factor: 1.0 },
    );
    let session = Rc::new(RefCell::new(Session { app, backend, next: 1 }));
    let weak = Rc::downgrade(&session);
    session.borrow_mut().backend.set_render_callback(move || {
        if let Some(s) = weak.upgrade()
            && let Ok(mut s) = s.try_borrow_mut()
        {
            let events = s.backend.drain_events();
            if !events.is_empty() && s.app.dispatch(&events) {
                s.render();
            }
        }
    });
    session.borrow_mut().render();
    SESSION.with(|cell| *cell.borrow_mut() = Some(session));
    Ok(())
}

#[cfg(feature = "counter")]
#[wasm_bindgen]
pub fn start_counter(mount_id: &str) -> Result<(), JsValue> {
    mount(mount_id, Box::new(nve_example_counter::create_surface(1)))
}

#[cfg(feature = "probe")]
mod probe {
    use nve_dioxus::prelude::*;
    include!(env!("NVE_PROBE"));
}

#[cfg(feature = "probe")]
#[wasm_bindgen]
pub fn start_probe(mount_id: &str) -> Result<(), JsValue> {
    mount(mount_id, Box::new(nve_dioxus::DioxusSurface::new(1, probe::Probe)))
}

#[cfg(feature = "studio")]
#[wasm_bindgen]
pub fn start_studio(mount_id: &str) -> Result<(), JsValue> {
    mount(mount_id, Box::new(<nve_studio_workspace::StudioWorkspaceModule as nve_engine::NveApp>::create(1)))
}
