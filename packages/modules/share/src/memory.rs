//! Deterministic in-memory [`ShareBackend`] + [`ShareAsyncBackend`] for unit tests, headless
//! runners, and SSR.

use std::sync::Mutex;

use nativeview_abi::NvModStatus;

use crate::contract::validate_share_payload_if_unchecked;
use crate::spec::{ShareAsyncBackend, ShareBackend, ShareOutcome, SharePayload, ShareResult};

struct MemoryShareState {
    can_share: bool,
    next_result: Result<ShareResult, NvModStatus>,
    shared_payloads: Vec<SharePayload>,
    cancelled_requests: Vec<u64>,
}

/// Deterministic in-memory [`ShareBackend`] + [`ShareAsyncBackend`] recording every validated
/// [`SharePayload`] and returning configurable outcomes (`Completed`, `Dismissed`, or error).
pub struct MemoryShare {
    state: Mutex<MemoryShareState>,
}

impl Default for MemoryShare {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryShare {
    /// Creates an in-memory backend that reports `can_share() == Ok(true)` and settles every
    /// validated share with [`ShareOutcome::Completed`] (`activity_type: Some("memory.share")`).
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemoryShareState {
                can_share: true,
                next_result: Ok(ShareResult {
                    outcome: ShareOutcome::Completed,
                    activity_type: Some("memory.share".to_owned()),
                }),
                shared_payloads: Vec::new(),
                cancelled_requests: Vec::new(),
            }),
        }
    }

    /// Creates an in-memory backend with an explicit `can_share` capability flag.
    pub fn with_can_share(can_share: bool) -> Self {
        let mem = Self::new();
        mem.set_can_share(can_share);
        mem
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemoryShareState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Configures the boolean returned by [`ShareBackend::can_share`].
    pub fn set_can_share(&self, can_share: bool) {
        self.lock().can_share = can_share;
    }

    /// Configures the result returned by subsequent [`ShareAsyncBackend::share`] calls.
    pub fn set_next_result(&self, result: Result<ShareResult, NvModStatus>) {
        self.lock().next_result = result;
    }

    /// Returns a chronological snapshot of every validated payload passed to `share`.
    pub fn shared_payloads(&self) -> Vec<SharePayload> {
        self.lock().shared_payloads.clone()
    }

    /// Returns request IDs passed to [`ShareAsyncBackend::cancel`].
    pub fn cancelled_requests(&self) -> Vec<u64> {
        self.lock().cancelled_requests.clone()
    }

    /// Clears recorded payload and cancellation history (useful in benchmarks and long loops).
    pub fn clear_history(&self) {
        let mut st = self.lock();
        st.shared_payloads.clear();
        st.cancelled_requests.clear();
    }
}

impl ShareBackend for MemoryShare {
    fn can_share(&self) -> Result<bool, NvModStatus> {
        Ok(self.lock().can_share)
    }
}

impl ShareAsyncBackend for MemoryShare {
    fn share(
        &self,
        payload: SharePayload,
        on_done: Box<dyn FnOnce(Result<ShareResult, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if let Err(status) = validate_share_payload_if_unchecked(&payload) {
            on_done(Err(status));
            return None;
        }
        let outcome = {
            let mut st = self.lock();
            if !st.can_share {
                Err(NvModStatus::Unsupported)
            } else {
                st.shared_payloads.push(payload);
                st.next_result.clone()
            }
        };
        on_done(outcome);
        None
    }

    fn cancel(&self, request_id: u64) {
        self.lock().cancelled_requests.push(request_id);
    }
}
