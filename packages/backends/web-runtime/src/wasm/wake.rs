//! Coalesced async frame wakeup (`queueMicrotask` + `setTimeout(0)` macrotask yield on pump cap)
//! and `ResizeObserver` listener for browser `wasm32` hosts.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::{Wake, Waker};

use nativeview_abi::SurfaceId;
use nativeview_engine::Viewport;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

pub use crate::wake_sched::{DirectPumpBlocked, PumpNext, ScheduleKind, WakeScheduler};

#[wasm_bindgen(inline_js = "export function nv_queue_microtask(cb) { queueMicrotask(cb); }
export function nv_schedule_macrotask(cb) { setTimeout(cb, 0); }")]
extern "C" {
    fn nv_queue_microtask(cb: &JsValue);
    fn nv_schedule_macrotask(cb: &JsValue);
}

/// Schedules a one-shot browser microtask (`queueMicrotask`).
#[cfg(feature = "dev")]
pub(crate) fn queue_microtask(f: impl FnOnce() + 'static) {
    let cb = Closure::once_into_js(f);
    nv_queue_microtask(&cb);
}

struct WebFrameWaker {
    surface_id: SurfaceId,
    generation: u64,
    sched: Mutex<WakeScheduler>,
}

struct PumpGuard<'a>(&'a Arc<WebFrameWaker>, bool);
impl<'a> PumpGuard<'a> {
    fn finish(mut self, next: PumpNext) { self.1 = false; self.0.exit_pump(next); }
}
impl Drop for PumpGuard<'_> {
    fn drop(&mut self) { if self.1 { self.0.exit_pump(PumpNext::KeepPending); } }
}

impl WebFrameWaker {
    #[inline] fn clear_mid_pump_wake(&self) { self.sched.lock().unwrap_or_else(|e| e.into_inner()).clear_mid_pump_wake(); }
    fn exit_pump(self: &Arc<Self>, next: PumpNext) {
        let follow = self.sched.lock().unwrap_or_else(|e| e.into_inner()).on_pump_exit(next);
        self.dispatch(follow);
    }
    fn dispatch(self: &Arc<Self>, item: Option<(ScheduleKind, u64)>) {
        let Some((kind, token)) = item else { return; };
        let waker_arc = Arc::clone(self);
        let cb = Closure::once_into_js(move || {
            if !waker_arc.sched.lock().unwrap_or_else(|e| e.into_inner()).on_scheduled_tick_enter(token) { return; }
            let guard = PumpGuard(&waker_arc, true);
            let waker = Waker::from(Arc::clone(&waker_arc));
            let next = crate::wasm_api::pump_surface_async_work(waker_arc.surface_id, waker_arc.generation, &waker, || waker_arc.clear_mid_pump_wake());
            guard.finish(next);
        });
        match kind { ScheduleKind::Microtask => nv_queue_microtask(&cb), ScheduleKind::Macrotask => nv_schedule_macrotask(&cb) }
    }
    fn run_direct_pump<R>(self: &Arc<Self>, waker: &Waker, f: impl FnOnce(&Waker) -> (PumpNext, R)) -> Result<R, DirectPumpBlocked> {
        self.sched.lock().unwrap_or_else(|e| e.into_inner()).on_direct_pump_enter()?;
        let guard = PumpGuard(self, true);
        let (next, res) = f(waker);
        guard.finish(next);
        Ok(res)
    }
}

impl Wake for WebFrameWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let item = self.sched.lock().unwrap_or_else(|e| e.into_inner()).on_wake();
        self.dispatch(item);
    }
}

/// Owned lifecycle guard keeping a surface's async `Waker` active until unmount.
pub(crate) struct WebAsyncWakeGuard {
    inner: Arc<WebFrameWaker>,
    waker: Waker,
}

impl WebAsyncWakeGuard {
    pub(crate) fn new(surface_id: SurfaceId, generation: u64) -> Self {
        let inner = Arc::new(WebFrameWaker {
            surface_id,
            generation,
            sched: Mutex::new(WakeScheduler::new()),
        });
        let waker = Waker::from(Arc::clone(&inner));
        Self { inner, waker }
    }

    pub(crate) fn run_boot_pump(
        &self,
        guard: &mut crate::session::WebAppSession,
    ) -> Result<bool, JsValue> {
        match self.inner.run_direct_pump(&self.waker, |waker| {
            let replayed = match crate::wasm_api::run_initial_frame_and_events(guard) {
                Ok(v) => v,
                Err(err) => return (PumpNext::KeepPending, Err(err)),
            };
            let hit_event_cap = guard.has_pending_events();
            match guard.pump_async_work_with(waker, || self.inner.clear_mid_pump_wake()) {
                Ok(out) => (
                    crate::wake::next_pump_after(
                        out.hit_cap,
                        hit_event_cap,
                        guard.has_pending_events(),
                    ),
                    Ok(replayed || out.timing.is_some()),
                ),
                Err(e) => (
                    if guard.has_pending_events() {
                        crate::wake::next_pump_after(false, hit_event_cap, true)
                    } else {
                        PumpNext::KeepPending
                    },
                    Err(JsValue::from_str(&format!("initial async pump failed: {e}"))),
                ),
            }
        }) {
            Ok(res) => res,
            Err(_) => Err(JsValue::from_str("async wake scheduler unavailable at boot")),
        }
    }

    #[inline]
    pub(crate) fn handle(&self) -> AsyncWakeHandle {
        AsyncWakeHandle {
            inner: Arc::clone(&self.inner),
            waker: self.waker.clone(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct AsyncWakeHandle {
    inner: Arc<WebFrameWaker>,
    waker: Waker,
}

impl AsyncWakeHandle {
    #[inline]
    pub(crate) fn wake(&self) {
        self.waker.wake_by_ref();
    }

    pub(crate) fn run_async_pump(&self, guard: &mut crate::session::WebAppSession) -> bool {
        match self.inner.run_direct_pump(&self.waker, |waker| {
            let res = match guard.pump_async_work_with(waker, || self.inner.clear_mid_pump_wake()) {
                Ok(out) => (
                    crate::wake::next_pump_after(out.hit_cap, false, guard.has_pending_events()),
                    out.timing.is_some(),
                ),
                Err(err) => {
                    web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] {err}")));
                    (
                        if guard.has_pending_events() {
                            PumpNext::Microtask
                        } else {
                            PumpNext::KeepPending
                        },
                        false,
                    )
                }
            };
            let _ = guard.sync_tick_demand(crate::wake::raf::browser_now_ms());
            res
        }) {
            Ok(rendered) => rendered,
            Err(DirectPumpBlocked::Shutdown) => false,
            Err(DirectPumpBlocked::AlreadyPumping) => {
                self.wake();
                false
            }
        }
    }

    pub(crate) fn run_event_pump(&self, guard: &mut crate::session::WebAppSession) -> bool {
        match self.inner.run_direct_pump(&self.waker, |waker| {
            let ev = match guard.pump_events() {
                Ok(f) => f.is_some(),
                Err(err) => {
                    web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] {err}")));
                    return (
                        if guard.has_pending_events() {
                            PumpNext::Microtask
                        } else {
                            PumpNext::KeepPending
                        },
                        false,
                    );
                }
            };
            let hit_event_cap = guard.has_pending_events();
            match guard.pump_async_work_with(waker, || self.inner.clear_mid_pump_wake()) {
                Ok(out) => (
                    crate::wake::next_pump_after(
                        out.hit_cap,
                        hit_event_cap,
                        guard.has_pending_events(),
                    ),
                    ev || out.timing.is_some(),
                ),
                Err(err) => {
                    web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] {err}")));
                    (
                        if guard.has_pending_events() {
                            crate::wake::next_pump_after(false, hit_event_cap, true)
                        } else {
                            PumpNext::KeepPending
                        },
                        ev,
                    )
                }
            }
        }) {
            Ok(rendered) => rendered,
            Err(DirectPumpBlocked::Shutdown) => false,
            Err(DirectPumpBlocked::AlreadyPumping) => match guard.pump_events() {
                Ok(f) => {
                    if f.is_some() || guard.has_pending_events() {
                        self.wake();
                    }
                    f.is_some()
                }
                Err(err) => {
                    web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] {err}")));
                    if guard.has_pending_events() {
                        self.wake();
                    }
                    false
                }
            },
        }
    }
}

impl Drop for WebAsyncWakeGuard {
    fn drop(&mut self) {
        self.inner
            .sched
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .shutdown();
    }
}

/// The listeners of [`install_resize_listener`]. They end when it is dropped.
pub struct WindowResizeListener {
    on_resize: Option<Closure<dyn FnMut(web_sys::Event)>>,
    resize_observer: Option<web_sys::ResizeObserver>,
    _on_observe: Option<Closure<dyn FnMut(JsValue)>>,
    flush_scheduled: Rc<Cell<bool>>,
}

/// Calls `on_viewport` with the size of `container` whenever the window or the container changes its
/// size. Returns `None` when the browser accepts neither listener.
pub fn install_resize_listener<F>(
    window: &web_sys::Window,
    container: web_sys::Element,
    on_viewport: F,
) -> Option<WindowResizeListener>
where
    F: Fn(Viewport) + 'static,
{
    let callback = Rc::new(on_viewport);
    let cb_win = Rc::clone(&callback);
    let container_win = container.clone();
    let on_resize = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
        cb_win(browser_viewport(&container_win));
    });
    let registered_win_resize = window
        .add_event_listener_with_callback("resize", on_resize.as_ref().unchecked_ref())
        .is_ok()
        .then_some(on_resize);

    // Coalesce `ResizeObserver` notifications into a single owner-cancellable macrotask
    // (`setTimeout(0)`) so viewport-driven layout/DOM commits never mutate observed descendants
    // synchronously inside Blink's delivery loop and `Drop` immediately cancels pending timers.
    let cb_obs = callback;
    let container_obs = container.clone();
    let flush_scheduled = Rc::new(Cell::new(false));
    let flush_for_obs = Rc::clone(&flush_scheduled);
    let owner_key = Rc::as_ptr(&flush_scheduled) as usize;
    let on_observe = Closure::<dyn FnMut(JsValue)>::new(move |_entries: JsValue| {
        if flush_for_obs.replace(true) {
            return;
        }
        let cb = Rc::clone(&cb_obs);
        let container_flush = container_obs.clone();
        let scheduled_flush = Rc::clone(&flush_for_obs);
        nativeview_backend_web::microtask::enqueue_macrotask(owner_key, move || {
            scheduled_flush.set(false);
            cb(browser_viewport(&container_flush));
        });
    });
    let (resize_observer, registered_observe) =
        match web_sys::ResizeObserver::new(on_observe.as_ref().unchecked_ref()) {
            Ok(obs) => {
                obs.observe(&container);
                (Some(obs), Some(on_observe))
            }
            Err(_) => (None, None),
        };

    if registered_win_resize.is_some() || resize_observer.is_some() {
        Some(WindowResizeListener {
            on_resize: registered_win_resize,
            resize_observer,
            _on_observe: registered_observe,
            flush_scheduled,
        })
    } else {
        None
    }
}

impl Drop for WindowResizeListener {
    fn drop(&mut self) {
        let owner_key = Rc::as_ptr(&self.flush_scheduled) as usize;
        nativeview_backend_web::microtask::cancel_owner_microtasks(owner_key);
        self.flush_scheduled.set(false);
        if let Some(on_resize) = self.on_resize.take()
            && let Some(window) = web_sys::window()
        {
            let _ = window.remove_event_listener_with_callback(
                "resize",
                on_resize.as_ref().unchecked_ref(),
            );
        }
        if let Some(observer) = self.resize_observer.take() {
            observer.disconnect();
        }
    }
}

/// The size of `container` with the pixel ratio of the screen.
pub fn browser_viewport(container: &web_sys::Element) -> Viewport {
    let window = web_sys::window();
    let scale = window
        .as_ref()
        .map(|w| w.device_pixel_ratio() as f32)
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(1.0);
    let rect = container.get_bounding_client_rect();
    let win_w = window
        .as_ref()
        .and_then(|w| w.inner_width().ok())
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0);
    let rect_w = (rect.width().is_finite() && rect.width() > 0.0).then_some(rect.width());
    let width = match (win_w, rect_w) {
        (Some(w), Some(r)) => w.min(r) as f32,
        (Some(w), None) => w as f32,
        (None, Some(r)) => r as f32,
        (None, None) => 1280.0,
    };
    let win_h = window
        .as_ref()
        .and_then(|w| w.inner_height().ok())
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0);
    let rect_h = (rect.height().is_finite() && rect.height() > 0.0).then_some(rect.height());
    let height = match (rect_h, win_h) {
        (Some(r), _) => r as f32,
        (None, Some(h)) => h as f32,
        (None, None) => 720.0,
    };
    Viewport {
        width,
        height,
        scale_factor: scale,
    }
}

/// Owns a `document` `visibilitychange` listener that dispatches `MemoryPressureLevel::Background`
/// to `session` whenever the tab becomes hidden, removing the listener cleanly on `Drop`.
pub(crate) struct VisibilityMemoryPressureGuard {
    on_visibility: Option<Closure<dyn FnMut(web_sys::Event)>>,
}

impl VisibilityMemoryPressureGuard {
    pub(crate) fn install(
        window: &web_sys::Window,
        session: &std::rc::Rc<std::cell::RefCell<crate::session::WebAppSession>>,
    ) -> Option<Self> {
        let weak = std::rc::Rc::downgrade(session);
        let on_visibility = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
            let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
                return;
            };
            if (doc.hidden() || doc.visibility_state() == web_sys::VisibilityState::Hidden)
                && let Some(sess) = weak.upgrade()
                && let Ok(guard) = sess.try_borrow()
            {
                let _ = guard.notify_memory_pressure(nativeview_abi::MemoryPressureLevel::Background);
            }
        });
        let doc = window.document()?;
        doc.add_event_listener_with_callback(
            "visibilitychange",
            on_visibility.as_ref().unchecked_ref(),
        )
        .ok()?;
        Some(Self {
            on_visibility: Some(on_visibility),
        })
    }
}

impl Drop for VisibilityMemoryPressureGuard {
    fn drop(&mut self) {
        if let Some(on_vis) = self.on_visibility.take()
            && let Some(doc) = web_sys::window().and_then(|w| w.document())
        {
            let _ = doc.remove_event_listener_with_callback(
                "visibilitychange",
                on_vis.as_ref().unchecked_ref(),
            );
        }
    }
}
