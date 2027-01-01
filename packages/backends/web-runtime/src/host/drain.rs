//! Generic microtask/macrotask drain guard for browser host services (`wasm32`).
//!
//! Decouples the re-entrant-safe microtask/macrotask borrow-retry drain loop and reusable scratch
//! buffers from specific browser OS capability modules.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use nativeview_abi::{HostServiceId, NvHostEventBatchBuilder};
#[cfg(feature = "dev")]
use nativeview_backend_web::microtask::debug_microtask_counts;
use nativeview_backend_web::microtask::{cancel_owner_microtasks, enqueue_macrotask, enqueue_microtask};

use crate::host_direct::{
    WebDirectCompletion, WebDirectDispatcher, WebDirectDrainScratch, WebDirectEvent, WebDirectState,
};
use crate::session::WebAppSession;

const MICROTASK_BORROW_RETRY_LIMIT: u8 = 4;
const MAX_BORROW_RETRIES: u8 = 16;

type WakeTrampoline = Box<dyn Fn(bool)>;
type SyncSessionEntry = (usize, Weak<RefCell<WebAppSession>>, Rc<Cell<bool>>);

thread_local! {
    static WAKE_TRAMPOLINES: RefCell<Vec<(usize, WakeTrampoline)>> =
        const { RefCell::new(Vec::new()) };
    static SYNC_SESSIONS: RefCell<Vec<SyncSessionEntry>> =
        const { RefCell::new(Vec::new()) };
}

struct SessionSyncDispatcher {
    owner_key: usize,
}

impl SessionSyncDispatcher {
    fn with_active_session(&self, dispatch: impl FnOnce(&mut WebAppSession)) -> bool {
        let session = SYNC_SESSIONS.with(|list| {
            list.borrow().iter().find_map(|(k, s, active)| {
                (*k == self.owner_key && active.get()).then(|| s.upgrade()).flatten()
            })
        });
        let Some(session_rc) = session else { return false };
        let Ok(mut guard) = session_rc.try_borrow_mut() else { return false };
        dispatch(&mut guard);
        true
    }
}

impl WebDirectDispatcher for SessionSyncDispatcher {
    fn try_dispatch_completion(&self, local_req_id: u64, status: i32, payload: &[u8]) -> bool {
        self.with_active_session(|guard| {
            let _ = guard.dispatch_direct_completion(local_req_id, status, payload);
        })
    }

    fn try_dispatch_event(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        self.with_active_session(|guard| {
            let _ = guard.dispatch_direct_event(service_id, event_id, flags, payload);
        })
    }
}

/// Queued Rust tasks, installed wakes and queued JS tasks, for leak checks.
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

    /// Optional synchronous zero-copy direct dispatcher hook installed while the guard is active.
    fn install_sync_dispatcher(&self, _owner_key: usize) {}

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
        _completions: &mut Vec<WebDirectCompletion>,
        _events: &mut Vec<WebDirectEvent>,
    ) -> bool {
        thread_local! {
            static DRAIN_SCRATCH: RefCell<WebDirectDrainScratch> =
                RefCell::new(WebDirectDrainScratch::with_capacity(16, 1024));
        }
        DRAIN_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            if self.drain_into_scratch(&mut scratch) > 0 {
                let _ = session.dispatch_direct_scratch(&scratch);
            }
        });
        self.has_queued()
    }

    fn install_wakes(&self, schedule: Arc<dyn Fn() + Send + Sync>) {
        self.set_on_ready(Some(Arc::clone(&schedule)));
        if self.has_queued() {
            schedule();
        }
    }

    fn install_sync_dispatcher(&self, owner_key: usize) {
        self.set_dispatcher(Some(Arc::new(SessionSyncDispatcher { owner_key })));
    }

    fn clear_wakes_and_cancel(&self) {
        self.teardown();
    }
}

struct DrainLoopState<B> {
    backend: Rc<B>,
    active: Rc<Cell<bool>>,
    scheduled: Cell<bool>,
    borrow_retries: Cell<u8>,
    batch_builder: RefCell<NvHostEventBatchBuilder>,
    direct_completions: RefCell<Vec<WebDirectCompletion>>,
    direct_events: RefCell<Vec<WebDirectEvent>>,
    session: Weak<RefCell<WebAppSession>>,
}

/// Owns the microtask/macrotask drain loop, reusable scratch buffers, and wake trampoline for
/// a mounted web surface.
pub struct WebHostDrainGuard<B: WebHostDrainBackend> {
    backend: Rc<B>,
    active: Rc<Cell<bool>>,
}

impl<B: WebHostDrainBackend> WebHostDrainGuard<B> {
    /// Connects `backend` with `session`: what the backend has queued reaches the session in a
    /// microtask, until the guard is dropped.
    pub fn install(backend: Rc<B>, session: Weak<RefCell<WebAppSession>>) -> Self {
        let active = Rc::new(Cell::new(true));
        let owner_key = backend.owner_key();
        let state = Rc::new(DrainLoopState {
            backend: Rc::clone(&backend),
            active: Rc::clone(&active),
            scheduled: Cell::new(false),
            borrow_retries: Cell::new(0),
            batch_builder: RefCell::new(NvHostEventBatchBuilder::with_capacity(1024)),
            direct_completions: RefCell::new(Vec::with_capacity(16)),
            direct_events: RefCell::new(Vec::with_capacity(16)),
            session: session.clone(),
        });
        let schedule_drain = move |use_macrotask: bool| {
            if !state.active.get() || state.scheduled.replace(true) { return; }
            let st = Rc::clone(&state);
            let run = move || {
                st.scheduled.set(false);
                if !st.active.get() { return; }
                let Some(session_rc) = st.session.upgrade() else { return };
                match session_rc.try_borrow_mut() {
                    Ok(mut guard) => {
                        st.borrow_retries.set(0);
                        let (mut builder, mut comps, mut evs) = (
                            st.batch_builder.borrow_mut(),
                            st.direct_completions.borrow_mut(),
                            st.direct_events.borrow_mut(),
                        );
                        builder.clear();
                        comps.clear();
                        evs.clear();
                        let has_more = st.backend.drain_into_session(&mut guard, &mut builder, &mut comps, &mut evs);
                        drop((evs, comps, builder));
                        if has_more { invoke_wake_trampoline(owner_key, false); }
                    }
                    Err(_) => {
                        let next = st.borrow_retries.get().saturating_add(1);
                        st.borrow_retries.set(next);
                        if next < MAX_BORROW_RETRIES { invoke_wake_trampoline(owner_key, next >= MICROTASK_BORROW_RETRY_LIMIT); }
                    }
                }
            };
            if use_macrotask { enqueue_macrotask(owner_key, run); } else { enqueue_microtask(owner_key, run); }
        };

        SYNC_SESSIONS.with(|list| { let mut g = list.borrow_mut(); g.retain(|(k, _, _)| *k != owner_key); g.push((owner_key, session, Rc::clone(&active))); });
        WAKE_TRAMPOLINES.with(|list| { let mut g = list.borrow_mut(); g.retain(|(k, _)| *k != owner_key); g.push((owner_key, Box::new(schedule_drain))); });
        backend.install_sync_dispatcher(owner_key);
        backend.install_wakes(Arc::new(move || invoke_wake_trampoline(owner_key, false)));

        Self { backend, active }
    }

    /// The backend that this guard drains.
    pub fn backend(&self) -> &B { &self.backend }
    /// Stops or resumes the delivery. What arrives in the meantime stays queued.
    pub fn set_active(&self, enabled: bool) { self.active.set(enabled); }
}

impl<B: WebHostDrainBackend> Drop for WebHostDrainGuard<B> {
    fn drop(&mut self) {
        self.active.set(false);
        let owner_key = self.backend.owner_key();
        SYNC_SESSIONS.with(|list| list.borrow_mut().retain(|(k, _, _)| *k != owner_key));
        WAKE_TRAMPOLINES.with(|list| list.borrow_mut().retain(|(k, _)| *k != owner_key));
        cancel_owner_microtasks(owner_key);
        self.backend.clear_wakes_and_cancel();
    }
}
