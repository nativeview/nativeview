//! WNS registration for the Windows leaf: one cancellable worker at a time, and a generation
//! counter so a stale completion never overwrites a newer unregister / reconfigure.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use nativeview_abi::NvModStatus;

use super::ffi::{
    Handle, nv_notifications_win_rs_cancel_push, nv_notifications_win_rs_register_push,
    nv_notifications_win_rs_unregister_push, status,
};
use super::collect_string;
use crate::spec::{PushRegistration, PushTransportKind};

type RegisterDone = Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>;

#[derive(Default)]
struct PushState {
    generation: u64,
    registration: Option<PushRegistration>,
}

struct ActivePush {
    request_id: u64,
    cancelled: Arc<AtomicBool>,
    worker: JoinHandle<()>,
}

#[derive(Default)]
pub(super) struct PushRegistrar {
    next_request_id: AtomicU64,
    state: Arc<Mutex<PushState>>,
    active: Mutex<Option<ActivePush>>,
}

fn register_blocking(handle: &Handle, request_id: u64) -> Result<PushRegistration, NvModStatus> {
    let mut uris: Vec<String> = Vec::new();
    // SAFETY: `handle` keeps the host alive; `collect_string` fills `uris` synchronously.
    status(unsafe {
        nv_notifications_win_rs_register_push(
            handle.raw()?,
            request_id,
            collect_string,
            std::ptr::from_mut(&mut uris).cast(),
        )
    })?;
    Ok(PushRegistration {
        transport: PushTransportKind::Wns,
        token: uris.pop().ok_or(NvModStatus::IoError)?,
        web_push_p256dh: None,
        web_push_auth: None,
        sandbox: false,
    })
}

fn cancel_in_core(handle: &Handle, request_id: u64) {
    if let Ok(raw) = handle.raw() {
        // SAFETY: valid host handle; cancelling a finished request is a no-op.
        unsafe { nv_notifications_win_rs_cancel_push(raw, request_id) };
    }
}

impl PushRegistrar {
    /// Starts a WNS channel request on a worker thread and returns its cancellable request id. A
    /// newer request supersedes (cancels, never reports) the in-flight one.
    pub(super) fn register(&self, handle: &Arc<Handle>, on_done: RegisterDone) -> u64 {
        let request_id = self.next_request_id.fetch_add(1, Ordering::Relaxed) + 1;
        let generation = self.state.lock().unwrap_or_else(PoisonError::into_inner).generation;
        let cancelled = Arc::new(AtomicBool::new(false));
        let done = Arc::new(Mutex::new(Some(on_done)));
        let previous = {
            let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(prev) = active.as_ref() {
                prev.cancelled.store(true, Ordering::Release);
                cancel_in_core(handle, prev.request_id);
            }
            let worker = {
                let handle = Arc::clone(handle);
                let state = Arc::clone(&self.state);
                let cancelled = Arc::clone(&cancelled);
                let done = Arc::clone(&done);
                std::thread::Builder::new()
                    .name("nv-notifications-wns".into())
                    .spawn(move || {
                        let result = register_blocking(&handle, request_id);
                        if let Ok(reg) = &result {
                            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                            if state.generation == generation {
                                state.registration = Some(reg.clone());
                            }
                        }
                        let callback = done.lock().unwrap_or_else(PoisonError::into_inner).take();
                        if let Some(callback) = callback
                            && !cancelled.load(Ordering::Acquire)
                        {
                            callback(result);
                        }
                    })
            };
            match worker {
                Ok(worker) => active.replace(ActivePush {
                    request_id,
                    cancelled,
                    worker,
                }),
                Err(_) => {
                    let callback = done.lock().unwrap_or_else(PoisonError::into_inner).take();
                    if let Some(callback) = callback {
                        callback(Err(NvModStatus::InternalError));
                    }
                    active.take()
                }
            }
        };
        // The superseded worker returns within one 20 ms poll; never join ourselves (a request
        // issued from inside the previous request's callback).
        if let Some(prev) = previous
            && prev.worker.thread().id() != std::thread::current().id()
        {
            let _ = prev.worker.join();
        }
        request_id
    }

    /// Cancels `request_id` if it is the in-flight request: its `on_done` is never called.
    pub(super) fn cancel(&self, handle: &Handle, request_id: u64) {
        let active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(prev) = active.as_ref().filter(|a| a.request_id == request_id) {
            prev.cancelled.store(true, Ordering::Release);
            cancel_in_core(handle, request_id);
        }
    }

    /// Cancels whatever is in flight (owner teardown); the worker keeps the host alive until it
    /// returns.
    pub(super) fn cancel_all(&self, handle: &Handle) {
        let active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(prev) = active.as_ref() {
            prev.cancelled.store(true, Ordering::Release);
            cancel_in_core(handle, prev.request_id);
        }
    }

    pub(super) fn unregister(&self, handle: &Handle) -> Result<(), NvModStatus> {
        // SAFETY: valid host handle.
        status(unsafe { nv_notifications_win_rs_unregister_push(handle.raw()?) })?;
        self.invalidate();
        Ok(())
    }

    /// Drops the cached registration; in-flight completions from before this call are ignored.
    pub(super) fn invalidate(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.generation += 1;
        state.registration = None;
    }

    pub(super) fn current(&self) -> Option<PushRegistration> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).registration.clone()
    }
}
