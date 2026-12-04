//! Atomic, zero-allocation coalescing `NvWireKind::FrameAck` outbound slot for
//! [`crate::ReconnectingWireClient`].
//!
//! Coalescing `(session_id, acked_sequence, status)` under one uncontended `Mutex<FrameAckSlot>`
//! guarantees zero heap allocations, strict per-session monotonicity across `take_for_session`
//! boundaries, zero torn cross-session reads, and zero lost acks under concurrent producer/worker
//! interleavings.

use std::sync::Mutex;

use nativeview_wire_core::FRAME_ACK_STATUS_APPLIED;
use tokio::sync::Notify;

#[derive(Default)]
struct FrameAckSlot {
    session_id: u64,
    last_emitted_seq: u32,
    pending: Option<(u32, u8)>,
}

/// Coalesces rapid `FrameAck` emissions to the highest sequence per wire session.
pub(crate) struct FrameAckCoalescer {
    slot: Mutex<FrameAckSlot>,
    notify: Notify,
}

impl FrameAckCoalescer {
    pub(crate) fn new() -> Self {
        Self {
            slot: Mutex::new(FrameAckSlot::default()),
            notify: Notify::new(),
        }
    }

    /// Records the latest `(acked_sequence, status)` for `session_id` and wakes the wire worker.
    /// Zero heap allocations.
    pub(crate) fn record(&self, session_id: u64, acked_sequence: u32, status: u8) {
        if session_id == 0 {
            return;
        }
        let mut should_notify = false;
        {
            let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            if slot.session_id != session_id {
                slot.session_id = session_id;
                slot.last_emitted_seq = 0;
                slot.pending = Some((acked_sequence, status));
                should_notify = true;
            } else {
                let floor = slot.last_emitted_seq;
                let allow_vs_emitted = acked_sequence > floor
                    || (acked_sequence == floor && status != FRAME_ACK_STATUS_APPLIED);
                if allow_vs_emitted {
                    let update = match slot.pending {
                        None => true,
                        Some((cur_seq, cur_status)) => {
                            acked_sequence > cur_seq
                                || (acked_sequence == cur_seq && status != cur_status)
                        }
                    };
                    if update {
                        slot.pending = Some((acked_sequence, status));
                        should_notify = true;
                    }
                }
            }
        }
        if should_notify {
            self.notify.notify_one();
        }
    }

    /// Waits until a `FrameAck` has been recorded.
    pub(crate) async fn notified(&self) {
        self.notify.notified().await;
    }

    /// Takes the pending `(acked_sequence, status)` if it belongs to `expected_session_id`.
    pub(crate) fn take_for_session(&self, expected_session_id: u64) -> Option<(u32, u8)> {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if slot.session_id != expected_session_id {
            if slot.session_id < expected_session_id {
                slot.pending = None;
            }
            return None;
        }
        let taken = slot.pending.take();
        if let Some((seq, _)) = taken {
            slot.last_emitted_seq = slot.last_emitted_seq.max(seq);
        }
        taken
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use nativeview_wire_core::{FRAME_ACK_STATUS_APPLIED, FRAME_ACK_STATUS_DECODE_ERROR};

    use super::FrameAckCoalescer;

    #[test]
    fn coalesces_monotonically_across_take_and_switches_sessions_atomically() {
        let c = FrameAckCoalescer::new();
        c.record(0, 1, FRAME_ACK_STATUS_APPLIED);
        assert_eq!(c.take_for_session(1), None);

        c.record(1, 5, FRAME_ACK_STATUS_APPLIED);
        c.record(1, 3, FRAME_ACK_STATUS_APPLIED);
        c.record(1, 7, FRAME_ACK_STATUS_APPLIED);
        assert_eq!(c.take_for_session(1), Some((7, FRAME_ACK_STATUS_APPLIED)));
        assert_eq!(c.take_for_session(1), None);

        // Monotonicity holds even after `take_for_session` drained the slot.
        c.record(1, 6, FRAME_ACK_STATUS_APPLIED);
        assert_eq!(c.take_for_session(1), None);
        // Error status on the same sequence is allowed to override.
        c.record(1, 7, FRAME_ACK_STATUS_DECODE_ERROR);
        assert_eq!(c.take_for_session(1), Some((7, FRAME_ACK_STATUS_DECODE_ERROR)));

        // New session resets sequence floor cleanly and never leaks to old session.
        c.record(2, 1, FRAME_ACK_STATUS_APPLIED);
        assert_eq!(c.take_for_session(1), None);
        assert_eq!(c.take_for_session(2), Some((1, FRAME_ACK_STATUS_APPLIED)));
    }

    #[test]
    fn concurrent_record_and_take_never_drops_latest_sequence() {
        let c = Arc::new(FrameAckCoalescer::new());
        let prod = Arc::clone(&c);
        let handle = thread::spawn(move || {
            for seq in 1..=5_000u32 {
                prod.record(1, seq, FRAME_ACK_STATUS_APPLIED);
            }
        });
        let mut last = 0u32;
        while last < 5_000 {
            if let Some((seq, st)) = c.take_for_session(1) {
                assert_eq!(st, FRAME_ACK_STATUS_APPLIED);
                assert!(seq > last, "non-monotonic ack {seq} <= {last}");
                last = seq;
            } else {
                thread::yield_now();
            }
        }
        handle.join().unwrap();
        assert_eq!(last, 5_000);
    }
}
