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
