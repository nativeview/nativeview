//! Client-side close-request correlation for paired `nv://pair` thin clients
//! (`[INV:close-request-single-path]`).
//!
//! Tracks pending close-request key downs sent upstream in `EventBatch` frames by
//! `(wire_session_id, event_sequence)` so when the pair server replies with
//! `NvWireKind::DispatchOutcome` containing `DispatchResult::CLOSE_REQUEST`, the client routes
//! that exact key through [`LaidOutScene::dispatch_routing_close_request`] and forwards any
//! synthesized target-only `Custom "close"` back upstream.

use std::collections::VecDeque;

use nativeview_abi::{
    DispatchResult, EventBatchBuf, EventFlags, KeyEventInput, NodeId, SurfaceId, TimestampUs,
    ValidatedEvent, ValidatedEvents, CLOSE_REQUEST_KEYS,
};
use nativeview_layout::{LaidOutScene, StoreLayoutEngine};
use nativeview_wire::ReconnectingWireClient;

/// Bounded ring capacity for correlated in-flight close-request key downs per pair session.
const MAX_PENDING_CLOSE_KEYS: usize = 32;

/// Copy-only record of one upstream close-request key down awaiting its server `DispatchOutcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PendingCloseKey {
    session_id: u64,
    event_sequence: u32,
    surface: SurfaceId,
    node: NodeId,
    timestamp: TimestampUs,
    key: &'static str,
    flags: EventFlags,
}

impl PendingCloseKey {
    fn from_validated(
        session_id: u64,
        event_sequence: u32,
        ev: ValidatedEvent<'_>,
    ) -> Option<Self> {
        if !ev.is_close_request_key_down() {
            return None;
        }
        let key = CLOSE_REQUEST_KEYS
            .iter()
            .copied()
            .find(|&k| k == ev.key())?;
        Some(Self {
            session_id,
            event_sequence,
            surface: ev.surface(),
            node: ev.node(),
            timestamp: ev.timestamp(),
            key,
            flags: ev.flags(),
        })
    }

    pub(crate) fn push_into(&self, dst: &mut EventBatchBuf) {
        dst.push_key_down(KeyEventInput {
            surface: self.surface,
            node: self.node,
            timestamp: self.timestamp,
            key: self.key,
            code: self.key,
            flags: self.flags,
            key_code: 0,
        });
    }
}

/// Bounded queue of in-flight close-request keys sent over one paired wire link.
#[derive(Default)]
pub(crate) struct PendingCloseKeys {
    entries: VecDeque<PendingCloseKey>,
}

impl PendingCloseKeys {
    pub(crate) fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    /// Prunes entries strictly older than `session_id`, preserving any close keys already
    /// dispatched on the newly activated session (or newer).
    pub(crate) fn prune_older_sessions(&mut self, session_id: u64) {
        self.entries.retain(|entry| entry.session_id >= session_id);
    }

    pub(crate) fn record(
        &mut self,
        session_id: u64,
        event_sequence: u32,
        ev: ValidatedEvent<'_>,
    ) {
        let Some(entry) = PendingCloseKey::from_validated(session_id, event_sequence, ev) else {
            return;
        };
        if self.entries.len() >= MAX_PENDING_CLOSE_KEYS {
            let _ = self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    /// Pops the pending close key matching `(session_id, event_sequence)`, pruning any older
    /// entries from earlier sessions or earlier ordered sequences.
    pub(crate) fn take(&mut self, session_id: u64, event_sequence: u32) -> Option<PendingCloseKey> {
        while let Some(front) = self.entries.front().copied() {
            if front.session_id < session_id {
                let _ = self.entries.pop_front();
                continue;
            }
            if front.session_id > session_id {
                return None;
            }
            if front.event_sequence == event_sequence {
                return self.entries.pop_front();
            }
            // Wrapping forward distance check: prune older unmatched sequences on the ordered stream.
            if event_sequence.wrapping_sub(front.event_sequence) < (u32::MAX / 2) {
                let _ = self.entries.pop_front();
                continue;
            }
            return None;
        }
        None
    }
}

/// Sends `events` upstream over `client`, splitting after every close-request key down (matching
/// [`LaidOutScene::dispatch_routing_close_request`]) and recording each close key's wire
/// `(session_id, event_sequence)` in `pending`. Batches without close keys take the zero-overhead
/// single-batch fast path.
pub(crate) fn send_events_tracking_close_keys(
    client: &ReconnectingWireClient,
    pending: &mut PendingCloseKeys,
    events: ValidatedEvents<'_>,
) -> bool {
    if events.is_empty() || !client.is_connected() {
        return false;
    }
    if !events.iter().any(|ev| ev.is_close_request_key_down()) {
        return super::replica::send_validated_events(client, events);
    }

    let mut all_ok = true;
    let mut rest = events;
    loop {
        let end = rest
            .iter()
            .position(|ev| ev.is_close_request_key_down())
            .map_or(rest.len(), |i| i + 1);
        let (part, tail) = rest.split_at(end);
        let mut buf = EventBatchBuf::with_capacity(part.len(), part.bytes().len());
        buf.extend_from_validated(part);
        match client.send_events_tracked(buf.to_wire_bytes()) {
            Ok((sid, seq)) => {
                if let Some(last) = end.checked_sub(1).and_then(|idx| part.get(idx))
                    && last.is_close_request_key_down()
                {
                    pending.record(sid, seq, last);
                }
            }
            Err(_) => {
                all_ok = false;
            }
        }
        if tail.is_empty() {
            break;
        }
        rest = tail;
    }
    all_ok
}

/// Routes one server `DispatchOutcome` through [`LaidOutScene::dispatch_routing_close_request`]
/// (`[INV:close-request-single-path]`), forwarding any synthesized target-only `Custom "close"`
/// upstream via `send_close`. Returns `true` if a `close` event was routed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn route_pair_dispatch_outcome<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    pending: &mut PendingCloseKeys,
    key_scratch: &mut EventBatchBuf,
    close_batch: &mut EventBatchBuf,
    session_id: u64,
    event_sequence: u32,
    outcome: DispatchResult,
    mut send_close: impl FnMut(ValidatedEvents<'_>),
) -> bool {
    let Some(pending_key) = pending.take(session_id, event_sequence) else {
        return false;
    };
    if !outcome.is_close_request() {
        return false;
    }
    key_scratch.clear();
    pending_key.push_into(key_scratch);
    let mut reported = false;
    let mut routed_close = false;
    let _ = scene.dispatch_routing_close_request(
        key_scratch.as_validated(),
        close_batch,
        |ev| {
            if !reported {
                reported = true;
                outcome
            } else {
                routed_close = true;
                send_close(ev);
                DispatchResult::empty()
            }
        },
    );
    routed_close
}

/// Drains `pending_outcomes`, routing at most one close request per call through
/// `scene.dispatch_routing_close_request` (`[INV:close-request-single-path]`). Returns `true`
/// when a target-only `Custom "close"` was synthesized and forwarded via `send_close`.
pub(crate) fn route_pending_dispatch_outcomes_queue<L: StoreLayoutEngine>(
    scene: Option<&LaidOutScene<L>>,
    pending_close_keys: &mut PendingCloseKeys,
    pending_outcomes: &mut Vec<(u64, u32, DispatchResult)>,
    key_scratch: &mut EventBatchBuf,
    close_batch: &mut EventBatchBuf,
    mut send_close: impl FnMut(ValidatedEvents<'_>),
) -> bool {
    if pending_outcomes.is_empty() {
        return false;
    }
    let mut close_sent = false;
    let drained = std::mem::take(pending_outcomes);
    for (session_id, event_sequence, outcome) in drained {
        if close_sent {
            let _ = pending_close_keys.take(session_id, event_sequence);
            continue;
        }
        let Some(scene) = scene else {
            let _ = pending_close_keys.take(session_id, event_sequence);
            continue;
        };
        if route_pair_dispatch_outcome(
            scene,
            pending_close_keys,
            key_scratch,
            close_batch,
            session_id,
            event_sequence,
            outcome,
            &mut send_close,
        ) {
            close_sent = true;
        }
    }
    close_sent
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::{CLOSE_KEY_ESCAPE, CLOSE_KEY_GO_BACK};

    fn close_key_batch(key: &str, ts: u64) -> EventBatchBuf {
        let mut b = EventBatchBuf::with_capacity(1, 16);
        b.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: NodeId::ROOT,
            timestamp: TimestampUs(ts),
            key,
            code: key,
            flags: EventFlags::EMPTY,
            key_code: 0,
        });
        b
    }

    #[test]
    fn pending_close_keys_handles_u32_sequence_wraparound() {
        let mut q = PendingCloseKeys::new();
        let b1 = close_key_batch(CLOSE_KEY_ESCAPE, 1);
        let b2 = close_key_batch(CLOSE_KEY_GO_BACK, 2);
        let b3 = close_key_batch(CLOSE_KEY_ESCAPE, 3);
        q.record(1, u32::MAX - 1, b1.as_validated().get(0).unwrap());
        q.record(1, u32::MAX, b2.as_validated().get(0).unwrap());
        q.record(1, 1, b3.as_validated().get(0).unwrap());

        // Matching sequence 0 (past MAX-1 and MAX across wrap) prunes both older entries and
        // preserves future wrapped sequence 1.
        assert_eq!(q.take(1, 0), None);
        let entry = q.take(1, 1).expect("wrapped sequence 1 preserved");
        assert_eq!(entry.timestamp, TimestampUs(3));
        assert_eq!(entry.key, CLOSE_KEY_ESCAPE);

        // Record across wrap and match directly on u32::MAX and 0.
        q.record(2, u32::MAX, b1.as_validated().get(0).unwrap());
        q.record(2, 0, b2.as_validated().get(0).unwrap());
        assert_eq!(q.take(2, u32::MAX).unwrap().timestamp, TimestampUs(1));
        assert_eq!(q.take(2, 0).unwrap().timestamp, TimestampUs(2));
    }

    #[test]
    fn pending_close_keys_evicts_oldest_on_overflow() {
        let mut q = PendingCloseKeys::new();
        for seq in 0..(MAX_PENDING_CLOSE_KEYS as u32 + 5) {
            let b = close_key_batch(CLOSE_KEY_ESCAPE, u64::from(seq));
            q.record(1, seq, b.as_validated().get(0).unwrap());
        }
        assert_eq!(q.entries.len(), MAX_PENDING_CLOSE_KEYS);
        // First 5 entries (0..5) were evicted; sequence 5 is the oldest remaining entry.
        assert_eq!(q.take(1, 4), None);
        let fifth = q.take(1, 5).expect("oldest retained entry");
        assert_eq!(fifth.timestamp, TimestampUs(5));
        let last = q
            .take(1, MAX_PENDING_CLOSE_KEYS as u32 + 4)
            .expect("newest retained entry");
        assert_eq!(last.timestamp, TimestampUs(MAX_PENDING_CLOSE_KEYS as u64 + 4));
    }

    #[test]
    fn prune_older_sessions_preserves_new_session_keys_on_reconnect() {
        let mut q = PendingCloseKeys::new();
        let old = close_key_batch(CLOSE_KEY_ESCAPE, 10);
        let new_a = close_key_batch(CLOSE_KEY_GO_BACK, 20);
        let new_b = close_key_batch(CLOSE_KEY_ESCAPE, 30);
        q.record(1, 9, old.as_validated().get(0).unwrap());
        q.record(2, 1, new_a.as_validated().get(0).unwrap());
        q.record(2, 2, new_b.as_validated().get(0).unwrap());

        q.prune_older_sessions(2);
        assert_eq!(q.take(1, 9), None);
        assert_eq!(q.take(2, 1).expect("preserved session 2 key").timestamp, TimestampUs(20));
        assert_eq!(q.take(2, 2).expect("preserved session 2 key").timestamp, TimestampUs(30));
    }
}
