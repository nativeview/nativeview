//! [`GuestVm`] operations shared by the inline runner and the worker thread. The two differ only in
//! where a result goes: into the runner's own fields, or through the worker's mailbox.

use std::sync::atomic::Ordering;

use nativeview_abi::{
    HostServiceId, NV_GUEST_DIRECT_MSG_COMPLETION, NV_GUEST_DIRECT_MSG_EVENT,
    NV_GUEST_DIRECT_MSG_HOST_BATCH, NV_GUEST_TICK_PHASE_POLL_ASYNC,
};
use nativeview_engine::tracker::PointerCaptureRequest;

use super::calls::GuestVm;
use super::hooks::CachedTickDemand;
use super::queues::GuestAsyncQueues;

/// Outcome of one guest tick phase.
#[derive(Clone, Copy, Default)]
pub(crate) struct GuestStep {
    pub(crate) dirty: bool,
    pub(crate) demand: CachedTickDemand,
    pub(crate) has_overrides: bool,
}

impl GuestVm {
    /// Runs one tick phase (`0` only queries demand); `None` once the guest has trapped.
    pub(crate) fn step(&mut self, now_ms: Option<u64>, phase_flags: u32) -> Option<GuestStep> {
        if self.is_trapped() {
            return None;
        }
        let res = self.tick(now_ms.unwrap_or(0), phase_flags)?;
        Some(GuestStep {
            dirty: res.dirty,
            demand: CachedTickDemand::from_guest(res.demand, now_ms),
            has_overrides: res.has_overrides,
        })
    }

    /// Delivers every queued completion, then every queued event, then polls the guest's async
    /// work. `None` once the guest has trapped.
    pub(crate) fn poll_async(&mut self, queues: &GuestAsyncQueues, has_queue: bool, now_ms: Option<u64>) -> Option<GuestStep> {
        if self.is_trapped() {
            return None;
        }
        let mut dirty = false;
        if has_queue {
            // Each item is popped under the lock but delivered outside it: the guest may enqueue.
            loop {
                let item = queues.completions.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                let Some(c) = item else { break };
                dirty |= self.direct_completion(c.req_id, c.status, &c.payload);
                if self.is_trapped() {
                    return None;
                }
            }
            loop {
                let item = queues.events.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                let Some(ev) = item else { break };
                dirty |= self.direct_event(ev.service_id, ev.event_id, ev.flags, &ev.payload);
                if self.is_trapped() {
                    return None;
                }
            }
        }
        let mut step = self.step(now_ms, NV_GUEST_TICK_PHASE_POLL_ASYNC)?;
        step.dirty |= dirty;
        Some(step)
    }

    /// Delivers a Direct-FFI completion; returns whether the guest became dirty.
    pub(crate) fn direct_completion(&mut self, req_id: u64, status: i32, payload: &[u8]) -> bool {
        self.direct_msg(NV_GUEST_DIRECT_MSG_COMPLETION, req_id, status, 0, payload)
    }

    /// Delivers an already policy-filtered Direct-FFI event; returns whether the guest became dirty.
    pub(crate) fn direct_event(&mut self, service_id: HostServiceId, event_id: u32, flags: u32, payload: &[u8]) -> bool {
        self.direct_msg(NV_GUEST_DIRECT_MSG_EVENT, u64::from(service_id.0), event_id as i32, flags, payload)
    }

    /// Delivers an `NvHostEventBatch`; returns whether the guest became dirty.
    pub(crate) fn host_batch(&mut self, batch: &[u8]) -> bool {
        self.direct_msg(NV_GUEST_DIRECT_MSG_HOST_BATCH, 0, 0, 0, batch)
    }

    /// Hands every pending pointer-capture request to `sink`.
    pub(crate) fn drain_capture_requests(&mut self, mut sink: impl FnMut(PointerCaptureRequest)) {
        if self.is_trapped() {
            return;
        }
        let bytes = self.drain_captures();
        if bytes.is_empty() {
            return;
        }
        let _ = nativeview_abi::decode_pointer_captures_with(bytes, |raw| {
            if let Some(req) = PointerCaptureRequest::from_abi(raw) {
                sink(req);
            }
        });
    }
}

impl GuestAsyncQueues {
    /// Clears the pending flags; returns `(has queued items, was woken)`.
    pub(crate) fn take_pending(&self) -> (bool, bool) {
        (
            self.has_pending.swap(false, Ordering::AcqRel),
            self.wake_pending.swap(false, Ordering::AcqRel),
        )
    }
}
