//! Generic microtask/macrotask drain guard for browser host services (`wasm32`).
//!
//! Decouples the re-entrant-safe microtask/macrotask borrow-retry drain loop and reusable scratch
//! buffers from specific browser OS capability modules.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use nativeview_abi::NvHostEventBatchBuilder;
#[cfg(feature = "dev")]
use nativeview_backend_web::microtask::debug_microtask_counts;
use nativeview_backend_web::microtask::{cancel_owner_microtasks, enqueue_macrotask, enqueue_microtask};

use crate::host_direct::{WebDirectCompletion, WebDirectEvent, WebDirectState};
use crate::session::WebAppSession;

const MICROTASK_BORROW_RETRY_LIMIT: u8 = 4;
const MAX_BORROW_RETRIES: u8 = 16;

type WakeTrampoline = Box<dyn Fn(bool)>;

thread_local! {
    static WAKE_TRAMPOLINES: RefCell<Vec<(usize, WakeTrampoline)>> =
        const { RefCell::new(Vec::new()) };
}

#[cfg(feature = "dev")]
pub fn debug_drain_counts() -> (usize, usize, usize) {
    let (rust_tasks, js_tasks) = debug_microtask_counts();
    (
        rust_tasks,
        WAKE_TRAMPOLINES.with(|l| l.borrow().len()),
        js_tasks,
    )
}

fn invoke_wake_trampoline(owner_key: usize, use_macrotask: bool) {
    WAKE_TRAMPOLINES.with(|list| {
        if let Some((_, f)) = list.borrow().iter().find(|(k, _)| *k == owner_key) {
            f(use_macrotask);
        }
    });
}

/// Host-injected drain adapter driven by [`WebHostDrainGuard`].
pub trait WebHostDrainBackend: 'static {
    /// Unique owner key for microtask cancellation and trampoline lookup.
    fn owner_key(&self) -> usize;

    /// Drains any pending host batches / direct completions / direct push events into `session`
    /// using the pre-allocated scratch buffers. Returns `true` if additional work remains queued.
    fn drain_into_session(
        &self,
        session: &mut WebAppSession,
        batch_builder: &mut NvHostEventBatchBuilder,
        completions: &mut Vec<WebDirectCompletion>,
        events: &mut Vec<WebDirectEvent>,
    ) -> bool;

    /// Registers `schedule` as the wake callback on every underlying host event queue.
    fn install_wakes(&self, schedule: Arc<dyn Fn() + Send + Sync>);

    /// Clears wake callbacks, cancels pending async calls, and notifies surface teardown.
    fn clear_wakes_and_cancel(&self);
}

impl WebHostDrainBackend for Arc<WebDirectState> {
    fn owner_key(&self) -> usize {
        Arc::as_ptr(self) as usize
    }

    fn drain_into_session(
        &self,
        session: &mut WebAppSession,
        _batch_builder: &mut NvHostEventBatchBuilder,
        completions: &mut Vec<WebDirectCompletion>,
        events: &mut Vec<WebDirectEvent>,
    ) -> bool {
        if self.drain_into(completions, events) > 0 {
            let _ = session.dispatch_direct_items(completions, events);
        }
        self.has_queued()
    }

    fn install_wakes(&self, schedule: Arc<dyn Fn() + Send + Sync>) {
        self.set_on_ready(Some(schedule));
    }

    fn clear_wakes_and_cancel(&self) {
        self.set_on_ready(None);
        let _ = self.cancel_pending();
        self.notify_surface_teardown();
    }
}

/// Owns the microtask/macrotask drain loop, reusable scratch buffers, and wake trampoline for
/// a mounted web surface.
pub struct WebHostDrainGuard<B: WebHostDrainBackend> {
    backend: Rc<B>,
    active: Rc<Cell<bool>>,
}

impl<B: WebHostDrainBackend> WebHostDrainGuard<B> {
    pub fn install(backend: Rc<B>, session: Weak<RefCell<WebAppSession>>) -> Self {
        let active = Rc::new(Cell::new(true));
        let scheduled = Rc::new(Cell::new(false));
        let borrow_retries = Rc::new(Cell::new(0u8));
        let batch_builder = Rc::new(RefCell::new(NvHostEventBatchBuilder::with_capacity(1024)));
        let direct_completions = Rc::new(RefCell::new(Vec::<WebDirectCompletion>::with_capacity(16)));
        let direct_events = Rc::new(RefCell::new(Vec::<WebDirectEvent>::with_capacity(16)));
        let owner_key = backend.owner_key();

        let active_for_wake = Rc::clone(&active);
        let scheduled_for_wake = Rc::clone(&scheduled);
        let retries_for_wake = Rc::clone(&borrow_retries);
        let backend_for_wake = Rc::clone(&backend);
        let builder_for_wake = Rc::clone(&batch_builder);
        let comps_for_wake = Rc::clone(&direct_completions);
        let events_for_wake = Rc::clone(&direct_events);

        let schedule_drain = move |use_macrotask: bool| {
            if !active_for_wake.get() || scheduled_for_wake.replace(true) {
                return;
            }
            let active_inner = Rc::clone(&active_for_wake);
            let scheduled_inner = Rc::clone(&scheduled_for_wake);
            let retries_inner = Rc::clone(&retries_for_wake);
            let backend_inner = Rc::clone(&backend_for_wake);
            let builder_inner = Rc::clone(&builder_for_wake);
            let comps_inner = Rc::clone(&comps_for_wake);
            let events_inner = Rc::clone(&events_for_wake);
            let session_inner = session.clone();
            let run = move || {
                scheduled_inner.set(false);
                if !active_inner.get() {
                    return;
                }
                let Some(session_rc) = session_inner.upgrade() else {
                    return;
                };
                match session_rc.try_borrow_mut() {
                    Ok(mut guard) => {
                        retries_inner.set(0);
                        let mut builder = builder_inner.borrow_mut();
                        let mut comps = comps_inner.borrow_mut();
                        let mut evs = events_inner.borrow_mut();
                        builder.clear();
                        comps.clear();
                        evs.clear();
                        let has_more = backend_inner.drain_into_session(
                            &mut guard,
                            &mut builder,
                            &mut comps,
                            &mut evs,
                        );
                        drop(evs);
                        drop(comps);
                        drop(builder);
                        if has_more {
                            invoke_wake_trampoline(owner_key, false);
                        }
                    }
                    Err(_) => {
                        let next = retries_inner.get().saturating_add(1);
                        retries_inner.set(next);
                        if next < MAX_BORROW_RETRIES {
                            let yield_macro = next >= MICROTASK_BORROW_RETRY_LIMIT;
                            invoke_wake_trampoline(owner_key, yield_macro);
                        }
                    }
                }
            };
            if use_macrotask {
                enqueue_macrotask(owner_key, run);
            } else {
                enqueue_microtask(owner_key, run);
            }
        };

        WAKE_TRAMPOLINES.with(|list| {
            let mut guard = list.borrow_mut();
            guard.retain(|(k, _)| *k != owner_key);
            guard.push((owner_key, Box::new(schedule_drain)));
        });
        backend.install_wakes(Arc::new(move || {
            invoke_wake_trampoline(owner_key, false);
        }));

        Self { backend, active }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn set_active(&self, enabled: bool) {
        self.active.set(enabled);
    }
}

impl<B: WebHostDrainBackend> Drop for WebHostDrainGuard<B> {
    fn drop(&mut self) {
        self.active.set(false);
        let owner_key = self.backend.owner_key();
        WAKE_TRAMPOLINES.with(|list| {
            list.borrow_mut().retain(|(k, _)| *k != owner_key);
        });
        cancel_owner_microtasks(owner_key);
        self.backend.clear_wakes_and_cancel();
    }
}
