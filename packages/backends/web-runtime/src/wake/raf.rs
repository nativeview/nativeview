//! Browser `requestAnimationFrame` + one-shot `setTimeout` pacing ([`RafVsyncPacer`]) implementing
//! [`nativeview_engine::VsyncPacer`] (`[INV:extension-point-has-consumers]`).
//!
//! Compiles on both `wasm32-unknown-unknown` (backed by `web_sys::Window::{request_animation_frame,
//! cancel_animation_frame, set_timeout_with_callback_and_timeout_and_arguments_0,
//! clear_timeout_with_handle}`) and native targets (portable state machine + injectable test hooks).

#[cfg(target_arch = "wasm32")]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_engine::{TickDemand, VsyncPacer};

#[cfg(target_arch = "wasm32")]
static NEXT_PACER_ID: AtomicU64 = AtomicU64::new(1);

/// Optional portable test driver hooks observing rAF and `setTimeout` transitions on any target.
pub struct RafDriverHooks {
    /// Invoked with `true` when rAF pacing starts and `false` when paused/cancelled.
    pub on_raf: Box<dyn FnMut(bool) + Send>,
    /// Invoked with `Some(delay_ms)` when armed and `None` when cancelled.
    pub on_timeout: Box<dyn FnMut(Option<u32>) + Send>,
}

/// Browser `requestAnimationFrame` vsync pacer with cancellable `AfterMs(ms)` one-shot timer
/// support and 0% idle CPU when paused.
pub struct RafVsyncPacer {
    #[cfg(target_arch = "wasm32")]
    id: u64,
    active: bool,
    tick_pending: Arc<AtomicBool>,
    pending_timeout_ms: Option<u32>,
    #[cfg(target_arch = "wasm32")]
    browser_target: Option<(nativeview_abi::SurfaceId, u64)>,
    hooks: Option<RafDriverHooks>,
}

impl Default for RafVsyncPacer {
    fn default() -> Self {
        Self::new()
    }
}

impl RafVsyncPacer {
    /// Creates a detached [`RafVsyncPacer`] tracking state without browser timers (useful for
    /// headless/mirror-DOM sessions and unit tests).
    pub fn new() -> Self {
        Self {
            #[cfg(target_arch = "wasm32")]
            id: NEXT_PACER_ID.fetch_add(1, Ordering::Relaxed),
            active: false,
            tick_pending: Arc::new(AtomicBool::new(false)),
            pending_timeout_ms: None,
            #[cfg(target_arch = "wasm32")]
            browser_target: None,
            hooks: None,
        }
    }

    /// Creates a [`RafVsyncPacer`] wired to injectable driver callbacks for deterministic native tests.
    pub fn with_hooks(hooks: RafDriverHooks) -> Self {
        let mut pacer = Self::new();
        pacer.hooks = Some(hooks);
        pacer
    }

    /// Creates a browser-backed [`RafVsyncPacer`] driving `window.requestAnimationFrame` and
    /// `window.setTimeout` for `(surface_id, generation)`.
    #[cfg(target_arch = "wasm32")]
    pub fn for_browser_surface(surface_id: nativeview_abi::SurfaceId, generation: u64) -> Self {
        let mut pacer = Self::new();
        pacer.browser_target = Some((surface_id, generation));
        pacer
    }

    /// Returns the pending `AfterMs` timeout duration, if any.
    #[inline]
    pub fn pending_timeout_ms(&self) -> Option<u32> {
        self.pending_timeout_ms
    }

    /// Returns `true` when an rAF callback is currently in flight / not yet acknowledged.
    #[inline]
    pub fn is_tick_pending(&self) -> bool {
        self.tick_pending.load(Ordering::Acquire)
    }

    /// Applies unified [`TickDemand`] to this pacer:
    /// - [`TickDemand::NextFrame`]: cancels any timeout and arms `requestAnimationFrame`.
    /// - [`TickDemand::AfterMs`]: cancels `requestAnimationFrame` and arms a one-shot `setTimeout`.
    /// - [`TickDemand::Idle`]: cancels both `requestAnimationFrame` and `setTimeout` (0% CPU).
    pub fn apply_demand(&mut self, demand: TickDemand) {
        match demand.normalize() {
            TickDemand::NextFrame => {
                self.cancel_timeout();
                self.set_active(true);
                #[cfg(target_arch = "wasm32")]
                self.ensure_browser_raf();
            }
            TickDemand::AfterMs(ms) => {
                self.set_active(false);
                self.schedule_timeout(ms.max(1));
            }
            TickDemand::Idle => {
                self.set_active(false);
                self.cancel_timeout();
            }
        }
    }

    /// Cancels both `requestAnimationFrame` and any pending `setTimeout`.
    pub fn cancel_all(&mut self) {
        self.set_active(false);
        self.cancel_timeout();
    }

    fn schedule_timeout(&mut self, ms: u32) {
        let delay = ms.max(1);
        self.cancel_timeout();
        self.pending_timeout_ms = Some(delay);
        if let Some(hooks) = self.hooks.as_mut() {
            (hooks.on_timeout)(Some(delay));
        }
        #[cfg(target_arch = "wasm32")]
        if let Some((surface_id, generation)) = self.browser_target {
            wasm_impl::arm_timeout(self.id, surface_id, generation, delay);
        }
    }

    /// Cancels any pending one-shot `setTimeout` timer if armed.
    pub fn cancel_timeout(&mut self) {
        if self.pending_timeout_ms.take().is_some() {
            if let Some(hooks) = self.hooks.as_mut() {
                (hooks.on_timeout)(None);
            }
            #[cfg(target_arch = "wasm32")]
            wasm_impl::cancel_timeout(self.id);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn ensure_browser_raf(&mut self) {
        if let Some((surface_id, generation)) = self.browser_target
            && self
                .tick_pending
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            wasm_impl::arm_raf(
                self.id,
                surface_id,
                generation,
                Arc::clone(&self.tick_pending),
            );
        }
    }
}

impl VsyncPacer for RafVsyncPacer {
    fn set_active(&mut self, active: bool) {
        if active == self.active {
            return;
        }
        self.active = active;
        if active {
            self.cancel_timeout();
            if let Some(hooks) = self.hooks.as_mut() {
                (hooks.on_raf)(true);
            }
            #[cfg(target_arch = "wasm32")]
            self.ensure_browser_raf();
        } else {
            self.tick_pending.store(false, Ordering::Release);
            if let Some(hooks) = self.hooks.as_mut() {
                (hooks.on_raf)(false);
            }
            #[cfg(target_arch = "wasm32")]
            wasm_impl::cancel_raf(self.id);
        }
    }

    #[inline]
    fn is_active(&self) -> bool {
        self.active
    }

    #[inline]
    fn on_tick_received(&self) {
        self.tick_pending.store(false, Ordering::Release);
    }

    #[inline]
    fn next_deadline_us(&self, _last_frame_us: Option<u64>, _now_us: u64) -> Option<u64> {
        None
    }
}

impl Drop for RafVsyncPacer {
    fn drop(&mut self) {
        self.cancel_all();
        #[cfg(target_arch = "wasm32")]
        wasm_impl::remove_entry(self.id);
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_impl {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use nativeview_abi::SurfaceId;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::JsCast;

    struct BrowserHandles {
        raf_id: Option<i32>,
        raf_cb: Option<Closure<dyn FnMut(f64)>>,
        timeout_id: Option<i32>,
        timeout_cb: Option<Closure<dyn FnMut()>>,
    }

    impl BrowserHandles {
        fn cancel_raf(&mut self) {
            if let Some(id) = self.raf_id.take()
                && let Some(win) = web_sys::window()
            {
                let _ = win.cancel_animation_frame(id);
            }
            self.raf_cb = None;
        }

        fn cancel_timeout(&mut self) {
            if let Some(id) = self.timeout_id.take()
                && let Some(win) = web_sys::window()
            {
                win.clear_timeout_with_handle(id);
            }
            self.timeout_cb = None;
        }
    }

    thread_local! {
        static HANDLES: RefCell<HashMap<u64, BrowserHandles>> = RefCell::new(HashMap::new());
    }

    pub(super) fn arm_raf(
        pacer_id: u64,
        surface_id: SurfaceId,
        generation: u64,
        tick_pending: Arc<AtomicBool>,
    ) {
        let Some(win) = web_sys::window() else {
            tick_pending.store(false, Ordering::Release);
            return;
        };
        let tick_pending_cb = Arc::clone(&tick_pending);
        let cb = Closure::<dyn FnMut(f64)>::new(move |ts_ms: f64| {
            HANDLES.with(|map| {
                if let Some(h) = map.borrow_mut().get_mut(&pacer_id) {
                    h.raf_id = None;
                    h.raf_cb = None;
                }
            });
            tick_pending_cb.store(false, Ordering::Release);
            let now_ms = if ts_ms.is_finite() && ts_ms >= 0.0 {
                ts_ms as u64
            } else {
                browser_now_ms()
            };
            crate::wasm_api::tick_surface_frame(surface_id, generation, now_ms);
        });
        match win.request_animation_frame(cb.as_ref().unchecked_ref()) {
            Ok(raf_id) => {
                HANDLES.with(|map| {
                    let mut guard = map.borrow_mut();
                    let entry = guard.entry(pacer_id).or_insert(BrowserHandles {
                        raf_id: None,
                        raf_cb: None,
                        timeout_id: None,
                        timeout_cb: None,
                    });
                    entry.cancel_raf();
                    entry.raf_id = Some(raf_id);
                    entry.raf_cb = Some(cb);
                });
            }
            Err(_) => {
                tick_pending.store(false, Ordering::Release);
            }
        }
    }

    pub(super) fn cancel_raf(pacer_id: u64) {
        HANDLES.with(|map| {
            if let Some(entry) = map.borrow_mut().get_mut(&pacer_id) {
                entry.cancel_raf();
            }
        });
    }

    pub(super) fn arm_timeout(pacer_id: u64, surface_id: SurfaceId, generation: u64, delay_ms: u32) {
        let Some(win) = web_sys::window() else {
            return;
        };
        let clamped = i32::try_from(delay_ms.max(1)).unwrap_or(i32::MAX);
        let cb = Closure::<dyn FnMut()>::new(move || {
            HANDLES.with(|map| {
                if let Some(h) = map.borrow_mut().get_mut(&pacer_id) {
                    h.timeout_id = None;
                    h.timeout_cb = None;
                }
            });
            crate::wasm_api::tick_surface_frame(surface_id, generation, browser_now_ms());
        });
        if let Ok(tid) = win.set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            clamped,
        ) {
            HANDLES.with(|map| {
                let mut guard = map.borrow_mut();
                let entry = guard.entry(pacer_id).or_insert(BrowserHandles {
                    raf_id: None,
                    raf_cb: None,
                    timeout_id: None,
                    timeout_cb: None,
                });
                entry.cancel_timeout();
                entry.timeout_id = Some(tid);
                entry.timeout_cb = Some(cb);
            });
        }
    }

    pub(super) fn cancel_timeout(pacer_id: u64) {
        HANDLES.with(|map| {
            if let Some(entry) = map.borrow_mut().get_mut(&pacer_id) {
                entry.cancel_timeout();
            }
        });
    }

    pub(super) fn remove_entry(pacer_id: u64) {
        HANDLES.with(|map| {
            if let Some(mut entry) = map.borrow_mut().remove(&pacer_id) {
                entry.cancel_raf();
                entry.cancel_timeout();
            }
        });
    }

    pub(crate) fn browser_now_ms() -> u64 {
        web_sys::window()
            .and_then(|w| w.performance())
            .map(|p| p.now())
            .filter(|ms| ms.is_finite() && *ms >= 0.0)
            .map_or(0, |ms| ms as u64)
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use wasm_impl::browser_now_ms;

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn raf_vsync_pacer_transitions_next_frame_after_ms_and_idle() {
        let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let raf_log = Arc::clone(&log);
        let timeout_log = Arc::clone(&log);

        let mut pacer = RafVsyncPacer::with_hooks(RafDriverHooks {
            on_raf: Box::new(move |active| {
                raf_log.lock().unwrap().push(format!("raf:{active}"));
            }),
            on_timeout: Box::new(move |ms| {
                timeout_log.lock().unwrap().push(format!("timeout:{ms:?}"));
            }),
        });

        assert!(!pacer.is_active());
        assert_eq!(pacer.next_deadline_us(None, 0), None);
        assert_eq!(pacer.pending_timeout_ms(), None);

        pacer.apply_demand(TickDemand::NextFrame);
        assert!(pacer.is_active());
        assert_eq!(pacer.pending_timeout_ms(), None);

        pacer.apply_demand(TickDemand::AfterMs(400));
        assert!(!pacer.is_active());
        assert_eq!(pacer.pending_timeout_ms(), Some(400));

        // Transitioning back to NextFrame cancels pending timeout before arming rAF.
        pacer.apply_demand(TickDemand::NextFrame);
        assert!(pacer.is_active());
        assert_eq!(pacer.pending_timeout_ms(), None);

        // Idle disarms everything (0% idle CPU).
        pacer.apply_demand(TickDemand::Idle);
        assert!(!pacer.is_active());
        assert_eq!(pacer.pending_timeout_ms(), None);

        assert_eq!(
            *log.lock().unwrap(),
            vec![
                "raf:true",
                "raf:false",
                "timeout:Some(400)",
                "timeout:None",
                "raf:true",
                "raf:false",
            ]
        );
    }
}
