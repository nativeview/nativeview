//! Browser `wasm32` mount entrypoint wiring `WebBackend` + `CanvasWebSystem` + `ShowcaseApp`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_canvas_web::CanvasWebSystem;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_view::ReactiveSurface;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::create_showcase_surface;

fn current_viewport(window: &web_sys::Window) -> Viewport {
    let width = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(800.0) as f32;
    let height = window
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(600.0) as f32;
    Viewport {
        width: width.max(320.0),
        height: height.max(320.0),
        scale_factor: (window.device_pixel_ratio() as f32).max(1.0),
    }
}

struct WebShowcaseSession {
    frame_id: FrameId,
    surface: ReactiveSurface,
    backend: WebBackend,
    container: web_sys::Element,
    window: web_sys::Window,
    resize_cb: Option<Closure<dyn FnMut(web_sys::Event)>>,
}

impl Drop for WebShowcaseSession {
    fn drop(&mut self) {
        if let Some(cb) = self.resize_cb.take() {
            let _ = self
                .window
                .remove_event_listener_with_callback("resize", cb.as_ref().unchecked_ref());
        }
        self.backend.reset();
        self.backend.detach_dom();
        self.container.set_inner_html("");
    }
}

impl WebShowcaseSession {
    fn commit(&mut self) {
        self.frame_id = self.frame_id.next();
        let _ = self.surface.commit_to(self.frame_id, &mut self.backend);
    }

    fn flush_dom_events(&mut self) {
        const MAX_DRAIN_ROUNDS: usize = 8;
        let mut batch = EventBatchBuf::new();
        for _ in 0..MAX_DRAIN_ROUNDS {
            batch.clear();
            self.backend.drain_events(&mut batch);
            if batch.is_empty() {
                break;
            }
            if self.surface.dispatch_events(batch.as_validated()) {
                self.commit();
            }
        }
    }
}

/// Live handle returned to `web/index.html` keeping the mounted browser showcase alive.
#[wasm_bindgen]
pub struct WebCanvasShowcaseHandle {
    session: Rc<RefCell<WebShowcaseSession>>,
}

#[wasm_bindgen]
impl WebCanvasShowcaseHandle {
    pub fn flush(&self) {
        if let Ok(mut guard) = self.session.try_borrow_mut() {
            guard.flush_dom_events();
        }
    }
}

/// Mounts [`crate::ShowcaseApp`] into `#<container_id>` using `WebBackend` + `CanvasWebSystem`.
#[wasm_bindgen]
pub fn start_canvas_showcase(container_id: &str) -> Result<WebCanvasShowcaseHandle, JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("window unavailable"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("document unavailable"))?;
    let container = document
        .get_element_by_id(container_id)
        .ok_or_else(|| JsValue::from_str("mount container element not found"))?;

    let mut backend = WebBackend::mount_into(container.clone());
    backend.register_table_system(CanvasWebSystem::new());
    backend.set_viewport(SurfaceId::ROOT, current_viewport(&window));

    let mut surface = create_showcase_surface(SurfaceId::ROOT);
    let frame_id = FrameId(1);
    surface
        .commit_to(frame_id, &mut backend)
        .map_err(|err| JsValue::from_str(&format!("initial frame commit failed: {err}")))?;

    let session = Rc::new(RefCell::new(WebShowcaseSession {
        frame_id,
        surface,
        backend,
        container,
        window: window.clone(),
        resize_cb: None,
    }));

    let weak_events = Rc::downgrade(&session);
    session.borrow_mut().backend.set_on_event(move || {
        if let Some(rc) = weak_events.upgrade()
            && let Ok(mut guard) = rc.try_borrow_mut()
        {
            guard.flush_dom_events();
        }
    });

    let weak_resize = Rc::downgrade(&session);
    let resize_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
        if let Some(rc) = weak_resize.upgrade()
            && let Ok(mut guard) = rc.try_borrow_mut()
        {
            let vp = current_viewport(&guard.window);
            guard.backend.set_viewport(SurfaceId::ROOT, vp);
            guard.commit();
        }
    });
    let _ = window.add_event_listener_with_callback("resize", resize_cb.as_ref().unchecked_ref());
    session.borrow_mut().resize_cb = Some(resize_cb);

    Ok(WebCanvasShowcaseHandle { session })
}
