//! When the hydrated docs session runs: repaints asked for by host services (theme, search index,
//! inspector) and the async pump that delivers Direct-FFI answers, push events, ready tasks and
//! shared-signal changes.
//!
//! Wakes arrive from anywhere: JS promise callbacks of browser leaves, `SharedSignal` writes inside
//! a running pump, tasks that wake themselves. They never pump re-entrantly: each schedules one
//! coalesced 0 ms timer per JS task, which runs once the current borrow of the session ended.

use std::cell::{Cell, RefCell};
use std::rc::Weak;
use std::sync::Arc;
use std::task::Wake;

use nativeview_engine::TickDemand;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use super::DocsWebSession;

thread_local! {
    pub(super) static REPAINT_SESSION: RefCell<Weak<RefCell<DocsWebSession>>> = const { RefCell::new(Weak::new()) };
    static PUMP_QUEUED: Cell<bool> = const { Cell::new(false) };
    static TICK_QUEUED: Cell<bool> = const { Cell::new(false) };
}

/// Monotonic browser timestamp in milliseconds for `RuntimeApp::tick` / `tick_demand`.
pub(super) fn now_ms() -> u64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map_or(0, |p| p.now().max(0.0) as u64)
}

/// Schedules one coalesced frame tick (`requestAnimationFrame` or `setTimeout`) matching `demand`.
pub(super) fn schedule_frame_tick(demand: TickDemand) {
    if demand == TickDemand::Idle {
        return;
    }
    if TICK_QUEUED.with(|queued| queued.replace(true)) {
        return;
    }
    let Some(window) = web_sys::window() else {
        TICK_QUEUED.with(|queued| queued.set(false));
        return;
    };
    let run = Closure::once_into_js(|| {
        TICK_QUEUED.with(|queued| queued.set(false));
        REPAINT_SESSION.with(|slot| tick_session(&slot.borrow()));
    });
    match demand {
        TickDemand::Idle => {
            TICK_QUEUED.with(|queued| queued.set(false));
        }
        TickDemand::NextFrame => {
            if window.request_animation_frame(run.unchecked_ref()).is_err() {
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                    run.unchecked_ref(),
                    16,
                );
            }
        }
        TickDemand::AfterMs(ms) => {
            let delay = ms.min(i32::MAX as u32) as i32;
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(run.unchecked_ref(), delay);
        }
    }
}

fn tick_session(session: &Weak<RefCell<DocsWebSession>>) {
    let Some(strong) = session.upgrade() else { return };
    let Ok(mut guard) = strong.try_borrow_mut() else {
        schedule_frame_tick(TickDemand::NextFrame);
        return;
    };
    guard.pump_frame_tick();
}

/// Waker of the session's ready tasks.
pub(super) struct DocsSessionWaker;

impl Wake for DocsSessionWaker {
    fn wake(self: Arc<Self>) {
        wake_live_session();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        wake_live_session();
    }
}

/// Pumps the live session soon: at most one timer is queued however many wakes arrive first.
pub(super) fn wake_live_session() {
    if PUMP_QUEUED.with(|queued| queued.replace(true)) {
        return;
    }
    let Some(window) = web_sys::window() else {
        PUMP_QUEUED.with(|queued| queued.set(false));
        return;
    };
    let run = Closure::once_into_js(|| {
        PUMP_QUEUED.with(|queued| queued.set(false));
        REPAINT_SESSION.with(|slot| pump_session(&slot.borrow()));
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(run.unchecked_ref(), 0);
}

/// Delivers async work and repaints if any of it dirtied the surface.
fn pump_session(session: &Weak<RefCell<DocsWebSession>>) {
    let Some(strong) = session.upgrade() else { return };
    let Ok(mut guard) = strong.try_borrow_mut() else {
        wake_live_session();
        return;
    };
    if guard.pump_async_work() {
        if let Err(err) = guard.render_next_frame() {
            web_sys::console::error_1(&JsValue::from_str(&format!("[nativeview-docs-site async pump] {err}")));
        }
        guard.sync_browser_chrome(false);
    }
}

pub(super) fn schedule_session_retry(session: Weak<RefCell<DocsWebSession>>, f: fn(Weak<RefCell<DocsWebSession>>)) {
    if let Some(window) = web_sys::window() {
        let retry = Closure::once_into_js(move || f(session));
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(retry.unchecked_ref(), 0);
    }
}

/// Repaints `session` immediately when free, or schedules a 0ms retry if it is currently borrowed.
pub(super) fn schedule_session_repaint(session: Weak<RefCell<DocsWebSession>>) {
    let Some(strong) = session.upgrade() else { return };
    if let Ok(mut guard) = strong.try_borrow_mut() {
        guard.repaint_external();
        return;
    }
    schedule_session_retry(session, schedule_session_repaint);
}

/// Runs `f` inside the live hydrated docs surface's reactive runtime and repaints the next frame,
/// deferring via a 0ms timer if the session is currently borrowed.
pub(crate) fn schedule_in_session_and_repaint(f: Box<dyn FnOnce()>) {
    REPAINT_SESSION.with(|slot| {
        let Some(strong) = slot.borrow().upgrade() else {
            return;
        };
        match strong.try_borrow_mut() {
            Ok(mut guard) => {
                guard.app.surface().run_in_runtime(f);
                guard.repaint_external();
            }
            Err(_) => {
                if let Some(window) = web_sys::window() {
                    let retry = Closure::once_into_js(move || schedule_in_session_and_repaint(f));
                    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                        retry.unchecked_ref(),
                        0,
                    );
                }
            }
        }
    });
}
