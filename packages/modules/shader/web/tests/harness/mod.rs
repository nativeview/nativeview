//! Shared browser DOM, WebGL2/Canvas2D pixel readback, and async event/microtask helpers
//! for `tests/wasm_webgl2.rs`.

#![allow(clippy::panic)]

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_shader_web::ShaderWebSystem;
use nativeview_store::NodeId;
use nativeview_tables::tables::register_core_tables;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    CanvasRenderingContext2d, Document, Element, Event, EventTarget, HtmlCanvasElement,
    HtmlElement, WebGl2RenderingContext as Gl,
};

#[wasm_bindgen(inline_js = "
export function nv_shader_test_set_timeout(cb, ms) {
  return setTimeout(() => { try { cb(); } catch (_) {} }, ms);
}
export function nv_shader_test_clear_timeout(id) {
  clearTimeout(id);
}
export function nv_shader_test_queue_microtask(cb) {
  const run = () => { try { cb(); } catch (_) {} };
  if (typeof queueMicrotask === 'function') {
    queueMicrotask(run);
  } else {
    Promise.resolve().then(run);
  }
}
")]
extern "C" {
    fn nv_shader_test_set_timeout(cb: &JsValue, ms: i32) -> i32;
    fn nv_shader_test_clear_timeout(id: i32);
    fn nv_shader_test_queue_microtask(cb: &JsValue);
}

struct TimeoutFuture {
    ms: i32,
    done: Rc<Cell<bool>>,
    waker: Rc<RefCell<Option<Waker>>>,
    timer_id: Option<i32>,
    callback: Option<Closure<dyn FnMut()>>,
}

impl TimeoutFuture {
    fn new(ms: i32) -> Self {
        Self {
            ms,
            done: Rc::new(Cell::new(false)),
            waker: Rc::new(RefCell::new(None)),
            timer_id: None,
            callback: None,
        }
    }
}

impl Future for TimeoutFuture {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.done.get() {
            return Poll::Ready(());
        }
        *self.waker.borrow_mut() = Some(cx.waker().clone());
        if self.callback.is_none() {
            let done = Rc::clone(&self.done);
            let waker = Rc::clone(&self.waker);
            let cb = Closure::<dyn FnMut()>::new(move || {
                done.set(true);
                if let Some(w) = waker.borrow_mut().take() {
                    w.wake();
                }
            });
            let id = nv_shader_test_set_timeout(cb.as_ref(), self.ms);
            self.timer_id = Some(id);
            self.callback = Some(cb);
        }
        Poll::Pending
    }
}

impl Drop for TimeoutFuture {
    fn drop(&mut self) {
        if let Some(id) = self.timer_id.take()
            && !self.done.get()
        {
            nv_shader_test_clear_timeout(id);
        }
    }
}

pub(crate) async fn yield_macrotask() {
    yield_for(0).await;
}

pub(crate) async fn yield_for(ms: i32) {
    TimeoutFuture::new(ms).await;
}

pub(crate) async fn flush_microtasks() {
    struct MicrotaskFuture {
        done: Rc<Cell<bool>>,
        waker: Rc<RefCell<Option<Waker>>>,
        callback: Option<Closure<dyn FnMut()>>,
    }
    impl Future for MicrotaskFuture {
        type Output = ();
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            if self.done.get() {
                return Poll::Ready(());
            }
            *self.waker.borrow_mut() = Some(cx.waker().clone());
            if self.callback.is_none() {
                let done = Rc::clone(&self.done);
                let waker = Rc::clone(&self.waker);
                let cb = Closure::<dyn FnMut()>::new(move || {
                    done.set(true);
                    if let Some(w) = waker.borrow_mut().take() {
                        w.wake();
                    }
                });
                nv_shader_test_queue_microtask(cb.as_ref());
                self.callback = Some(cb);
            }
            Poll::Pending
        }
    }
    for _ in 0..2 {
        MicrotaskFuture {
            done: Rc::new(Cell::new(false)),
            waker: Rc::new(RefCell::new(None)),
            callback: None,
        }
        .await;
    }
}

pub(crate) struct EventWaiter {
    target: EventTarget,
    event_name: &'static str,
    fired: Rc<Cell<bool>>,
    waker: Rc<RefCell<Option<Waker>>>,
    closure: Closure<dyn FnMut(Event)>,
}

impl EventWaiter {
    pub(crate) fn listen(target: &EventTarget, event_name: &'static str) -> Self {
        let fired = Rc::new(Cell::new(false));
        let waker: Rc<RefCell<Option<Waker>>> = Rc::new(RefCell::new(None));
        let fired_c = Rc::clone(&fired);
        let waker_c = Rc::clone(&waker);
        let closure = Closure::<dyn FnMut(Event)>::new(move |_ev: Event| {
            fired_c.set(true);
            if let Some(w) = waker_c.borrow_mut().take() {
                w.wake();
            }
        });
        target
            .add_event_listener_with_callback(event_name, closure.as_ref().unchecked_ref())
            .expect("add_event_listener");
        Self {
            target: target.clone(),
            event_name,
            fired,
            waker,
            closure,
        }
    }

    pub(crate) async fn wait(self, timeout_ms: i32) -> bool {
        struct WaitFuture<'a> {
            waiter: &'a EventWaiter,
            timeout: TimeoutFuture,
        }
        impl Future for WaitFuture<'_> {
            type Output = bool;
            fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<bool> {
                if self.waiter.fired.get() {
                    return Poll::Ready(true);
                }
                *self.waiter.waker.borrow_mut() = Some(cx.waker().clone());
                match Pin::new(&mut self.timeout).poll(cx) {
                    Poll::Ready(()) => Poll::Ready(self.waiter.fired.get()),
                    Poll::Pending => Poll::Pending,
                }
            }
        }
        WaitFuture {
            waiter: &self,
            timeout: TimeoutFuture::new(timeout_ms),
        }
        .await
    }
}

impl Drop for EventWaiter {
    fn drop(&mut self) {
        let _ = self.target.remove_event_listener_with_callback(
            self.event_name,
            self.closure.as_ref().unchecked_ref(),
        );
    }
}

pub(crate) struct BrowserMountGuard {
    pub(crate) container: Element,
}

impl BrowserMountGuard {
    pub(crate) fn new(id: &str) -> Self {
        register_core_tables();
        let doc = document();
        if let Some(existing) = doc.get_element_by_id(id) {
            existing.remove();
        }
        let container = doc.create_element("div").expect("create mount div");
        container.set_id(id);
        let html: HtmlElement = container.clone().dyn_into().expect("HtmlElement");
        let _ = html.style().set_property("width", "400px");
        let _ = html.style().set_property("height", "300px");
        doc.body()
            .expect("document.body")
            .append_child(&container)
            .expect("append mount div");
        Self { container }
    }
}

impl Drop for BrowserMountGuard {
    fn drop(&mut self) {
        self.container.remove();
    }
}

pub(crate) fn document() -> Document {
    web_sys::window()
        .expect("window")
        .document()
        .expect("document")
}

pub(crate) struct MountedBackend {
    backend: WebBackend,
}

impl std::ops::Deref for MountedBackend {
    type Target = WebBackend;

    fn deref(&self) -> &Self::Target {
        &self.backend
    }
}

impl std::ops::DerefMut for MountedBackend {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.backend
    }
}

impl Drop for MountedBackend {
    fn drop(&mut self) {
        self.backend.reset();
    }
}

pub(crate) fn mount_backend(container: &Element) -> MountedBackend {
    let mut backend = WebBackend::mount_into(container.clone());
    backend.register_table_system(ShaderWebSystem::new());
    MountedBackend { backend }
}

pub(crate) fn query_node(container: &Element, id: NodeId) -> Option<Element> {
    container
        .query_selector(&format!("[data-nv-id=\"{}\"]", id.raw()))
        .expect("query_selector")
}

pub(crate) fn query_canvas(container: &Element, id: NodeId) -> HtmlCanvasElement {
    query_node(container, id)
        .expect("mounted shader element must exist")
        .dyn_into::<HtmlCanvasElement>()
        .expect("shader node must mount as <canvas>")
}

pub(crate) fn read_canvas_pixel(canvas: &HtmlCanvasElement, fx: f32, fy: f32) -> [u8; 4] {
    let w = canvas.width();
    let h = canvas.height();
    assert!(w >= 16 && h >= 16, "backing store too small: {w}x{h}");
    let px = ((w as f32 * fx) as u32).min(w - 1);
    let py = ((h as f32 * fy) as u32).min(h - 1);
    let ctx: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .expect("get_context(2d)")
        .expect("2d context")
        .dyn_into()
        .expect("CanvasRenderingContext2d");
    let data = ctx
        .get_image_data(f64::from(px), f64::from(py), 1.0, 1.0)
        .expect("get_image_data")
        .data()
        .0;
    [data[0], data[1], data[2], data[3]]
}

pub(crate) fn read_webgl2_pixel(gl: &Gl, x: i32, y: i32) -> [u8; 4] {
    let mut px = [0u8; 4];
    gl.read_pixels_with_opt_u8_array(x, y, 1, 1, Gl::RGBA, Gl::UNSIGNED_BYTE, Some(&mut px))
        .expect("WebGl2RenderingContext::read_pixels");
    px
}

pub(crate) fn assert_rgba_near(actual: [u8; 4], expected: [u8; 4], tol: u8, label: &str) {
    let max_err = (0..4)
        .map(|c| actual[c].abs_diff(expected[c]))
        .max()
        .unwrap_or(0);
    assert!(
        max_err <= tol,
        "{label}: expected RGBA near {expected:?} (tol {tol}), got {actual:?} (max channel diff {max_err})"
    );
}
