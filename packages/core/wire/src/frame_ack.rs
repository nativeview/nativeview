//! Lock-free, coalescing `NveWireKind::FrameAck` outbound slot for [`crate::ReconnectingWireClient`].
//!
//! Storing the latest `(session_id, acked_sequence, status)` in atomics guarantees that calling
//! `send_frame_ack` never allocates, never blocks the UI thread, and can never be dropped by a
//! full `EventBatch` outbound queue.

use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::Notify;

/// Coalesces rapid `FrameAck` emissions to the highest sequence per wire session.
pub(crate) struct FrameAckCoalescer {
    /// Session epoch (`0` = empty / nothing pending).
    session_id: AtomicU64,
    /// Packed `(status as u64) << 32 | (acked_sequence as u64)`.
    packed: AtomicU64,
    notify: Notify,
}

impl FrameAckCoalescer {
    pub(crate) fn new() -> Self {
        Self {
            session_id: AtomicU64::new(0),
            packed: AtomicU64::new(0),
            notify: Notify::new(),
        }
    }

    /// Records the latest `(acked_sequence, status)` for `session_id` and wakes the wire worker.
    /// Wait-free, zero heap allocations.
    pub(crate) fn record(&self, session_id: u64, acked_sequence: u32, status: u8) {
        if session_id == 0 {
            return;
        }
        let next_packed = ((status as u64) << 32) | (acked_sequence as u64);
        // Update payload first, then publish `session_id` with Release so readers never observe
        // a valid `session_id` paired with a stale payload across session transitions.
        let prev_sid = self.session_id.load(Ordering::Acquire);
        if prev_sid == session_id {
            // Monotonic within the same session unless an error status overrides or sequence advances.
            let _ = self.packed.fetch_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                let cur_seq = cur as u32;
                let cur_status = (cur >> 32) as u8;
                if acked_sequence > cur_seq
                    || (acked_sequence == cur_seq && status != cur_status)
                {
                    Some(next_packed)
                } else {
                    None
                }
            });
        } else {
            self.packed.store(next_packed, Ordering::Release);
            self.session_id.store(session_id, Ordering::Release);
        }
        self.notify.notify_one();
    }

    /// Waits until a `FrameAck` has been recorded.
    pub(crate) async fn notified(&self) {
        self.notify.notified().await;
    }

    /// Takes the pending `(acked_sequence, status)` if it belongs to `expected_session_id`.
    pub(crate) fn take_for_session(&self, expected_session_id: u64) -> Option<(u32, u8)> {
        let sid = self.session_id.load(Ordering::Acquire);
        if sid == 0 {
            return None;
        }
        if sid != expected_session_id {
            // Clear stale ack from a dead session if untouched.
            let _ = self
                .session_id
                .compare_exchange(sid, 0, Ordering::AcqRel, Ordering::Acquire);
            return None;
        }
        let packed = self.packed.load(Ordering::Acquire);
        if self
            .session_id
            .compare_exchange(sid, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            Some((packed as u32, (packed >> 32) as u8))
        } else {
            None
        }
    }
}
