//! What a [`super::Room`] remembers about operations it did not pass on.
//!
//! - A refusal must reach its author, or the author keeps text nobody else has. The frame can get
//!   lost with a connection, so the room repeats its refusals whenever the author asks for a
//!   catch-up. Authors ignore what they already took back.
//! - An accepted operation can refer to a refused one (someone typed on before the refusal arrived,
//!   or added the next list entry). The room then keeps the refused characters or entries as
//!   invisible placeholders and sends them along. It creates them only at that point: an author
//!   without write permission leaves no trace.
//! - Other peers learn which numbers of an author they will never see, so their version vectors
//!   stay exact.

use std::collections::{BTreeMap, VecDeque};

use nativeview_crdt::text::{IdSpan, TextBody, TextOp};
use nativeview_crdt::{CrdtRecord, OpId, PeerId, SeqRanges};

use crate::doc::record_state_key;
use crate::handles::StateKey;
use crate::wire::SyncRejectReason;

/// Refusals remembered per author. Consecutive ones for the same reason count once.
/// Strictly smaller than `MAX_PER_PEER_CONTROL_QUEUE` (`256`) so replaying all remembered
/// refusals plus `JoinAck` and presence snapshots on reconnect NEVER evicts any refusal.
pub(super) const MAX_REFUSALS_PER_PEER: usize = 128;
/// Refused inserts per author whose place is remembered.
pub(super) const MAX_PLACES_PER_PEER: usize = 4_096;
/// Authors with remembered refusals.
pub(super) const MAX_REFUSED_PEERS: usize = 1_024;
/// Compact overflow markers remembered across peer evictions before falling back to global takeover.
pub(super) const MAX_OVERFLOWED_PEERS: usize = 4_096;

/// Refused operations with consecutive ids, one reason, and monotonic creation generation.
#[derive(Debug, Clone, Copy)]
pub(super) struct Refusal {
    pub(super) ids: IdSpan,
    pub(super) reason: SyncRejectReason,
    /// Monotonic generation stamped when this refusal was created or extended, so delayed
    /// takeover confirmation retires only refusals recorded at or before snapshot generation.
    pub(super) generation: u64,
}

#[derive(Debug, Clone, Default)]
struct PeerRefusals {
    refused: VecDeque<Refusal>,
    /// Placeholders of refused inserts, by their first operation.
    places: BTreeMap<u64, CrdtRecord>,
    /// Operations other peers have not been told about.
    skipped: SeqRanges,
}

/// All remembered refusals of a room.
#[derive(Debug, Clone, Default)]
pub(super) struct Refusals {
    peers: BTreeMap<PeerId, PeerRefusals>,
    /// Compact durable versioned markers (`peer -> overflow_gen >= 1`) for peers whose refusal
    /// history overflowed or was evicted; cleared ONLY once the peer demonstrably adopts a
    /// full-snapshot takeover generated at or after the recorded per-peer generation.
    peer_overflow_gen: BTreeMap<PeerId, u64>,
    /// Monotonic generation bumped when `peer_overflow_gen` exceeds [`MAX_OVERFLOWED_PEERS`];
    /// recoverable per peer via [`Self::adopted_global_gen`].
    global_overflow_gen: u64,
    /// Highest `global_overflow_gen` demonstrably adopted by each peer via full-snapshot takeover.
    adopted_global_gen: BTreeMap<PeerId, u64>,
    /// Monotonic counter stamped on every refusal creation/extension, independent of op sequence.
    next_refusal_gen: u64,
    /// Monotonic mutation counter mixed into `Room::revision()` (preserved on atomic rollback).
    state_rev: u64,
}

/// What everybody keeps of a refused insert: that something was there, not what it said. `None` for
/// operations nothing can hang below.
pub(super) fn placeholder(record: &CrdtRecord) -> Option<CrdtRecord> {
    match record {
        CrdtRecord::Text {
            namespace,
            text_id,
            op:
                TextOp::Insert {
                    id,
                    parent,
                    side,
                    body,
                },
        } => Some(CrdtRecord::Text {
            namespace: *namespace,
            text_id: *text_id,
            op: TextOp::Insert {
                id: *id,
                parent: *parent,
                side: *side,
                body: TextBody::Refused(body.char_len()?),
            },
        }),
        CrdtRecord::RgaInsert {
            namespace,
            list_id,
            id,
            after_id,
            ..
        } => Some(CrdtRecord::RgaRefused {
            namespace: *namespace,
            list_id: *list_id,
            id: *id,
            after_id: *after_id,
        }),
        _ => None,
    }
}

impl Refusals {
    fn mark_overflowed(&mut self, peer: PeerId) {
        if self.peer_overflow_gen.len() >= MAX_OVERFLOWED_PEERS
            && !self.peer_overflow_gen.contains_key(&peer)
        {
            self.global_overflow_gen = self.global_overflow_gen.saturating_add(1).max(1);
        } else {
            let slot = self.peer_overflow_gen.entry(peer).or_insert(0);
            *slot = slot.saturating_add(1).max(1);
        }
    }

    /// Current `(peer_overflow_gen, global_overflow_gen)` watermark for `peer`.
    #[inline]
    pub(super) fn overflow_gens(&self, peer: PeerId) -> (u64, u64) {
        (
            self.peer_overflow_gen.get(&peer).copied().unwrap_or(0),
            self.global_overflow_gen,
        )
    }

    /// Current monotonic refusal creation generation.
    #[inline]
    pub(super) fn current_refusal_gen(&self) -> u64 {
        self.next_refusal_gen
    }

    /// Monotonic state-change revision mixed into [`super::Room::revision`].
    #[inline]
    pub(super) fn state_rev(&self) -> u64 {
        self.state_rev
    }

    /// Durable overflow recovery markers for [`super::Room::save`].
    pub(super) fn overflow_state(
        &self,
    ) -> (&BTreeMap<PeerId, u64>, u64, &BTreeMap<PeerId, u64>) {
        (
            &self.peer_overflow_gen,
            self.global_overflow_gen,
            &self.adopted_global_gen,
        )
    }

    /// Restores durable overflow recovery markers during [`super::Room::restore`].
    pub(super) fn restore_overflow_state(
        &mut self,
        peer_overflow_gen: BTreeMap<PeerId, u64>,
        global_overflow_gen: u64,
        adopted_global_gen: BTreeMap<PeerId, u64>,
    ) {
        self.peer_overflow_gen = peer_overflow_gen;
        self.global_overflow_gen = global_overflow_gen;
        self.adopted_global_gen = adopted_global_gen;
        self.state_rev = self.state_rev.wrapping_add(1);
    }

    fn peer(&mut self, peer: PeerId) -> &mut PeerRefusals {
        if self.peers.len() >= MAX_REFUSED_PEERS && !self.peers.contains_key(&peer) {
            // Preserve a compact overflow marker when evicting a peer with remembered refusals
            // so it is forced into a clean full-snapshot takeover on reconnect.
            if let Some((evicted_peer, evicted_entry)) = self.peers.pop_first()
                && !evicted_entry.refused.is_empty()
            {
                self.mark_overflowed(evicted_peer);
            }
        }
        self.peers.entry(peer).or_default()
    }

    /// Remembers that `ids` were refused, to tell their author again.
    pub(super) fn refuse(&mut self, ids: IdSpan, reason: SyncRejectReason) {
        self.next_refusal_gen = self.next_refusal_gen.saturating_add(1);
        self.state_rev = self.state_rev.wrapping_add(1);
        let generation = self.next_refusal_gen;
        let mut overflowed = false;
        {
            let entry = self.peer(ids.id.peer);
            if let Some(last) = entry.refused.back_mut()
                && last.reason == reason
                && last.ids.id.seq + u64::from(last.ids.len) == ids.id.seq
                && let Some(len) = last.ids.len.checked_add(ids.len)
            {
                last.ids.len = len;
                last.generation = generation;
                return;
            }
            if entry.refused.len() == MAX_REFUSALS_PER_PEER {
                entry.refused.pop_front();
                overflowed = true;
            }
            entry.refused.push_back(Refusal {
                ids,
                reason,
                generation,
            });
        }
        if overflowed {
            self.mark_overflowed(ids.id.peer);
        }
    }

    /// Returns `true` if `peer`'s remembered refusal history overflowed or was evicted and the
    /// peer has not yet adopted a full-snapshot takeover at or above both overflow generations.
    #[inline]
    pub(super) fn has_overflowed(&self, peer: PeerId) -> bool {
        self.peer_overflow_gen.contains_key(&peer)
            || (self.global_overflow_gen > 0
                && self.adopted_global_gen.get(&peer).copied().unwrap_or(0)
                    < self.global_overflow_gen)
    }

    /// Clears `peer`'s durable overflow marker ONLY if no newer per-peer overflow occurred after
    /// `adopted_peer_gen`, records `adopted_global_gen`, and retires ONLY remembered refusals
    /// created at or before `adopted_refusal_gen` (retaining post-snapshot refusals even if they
    /// landed inside an unresolved causal gap with `seq < watermark_seq`).
    pub(super) fn confirm_takeover(
        &mut self,
        peer: PeerId,
        adopted_peer_gen: u64,
        adopted_global_gen: u64,
        adopted_refusal_gen: u64,
    ) {
        if self
            .peer_overflow_gen
            .get(&peer)
            .is_some_and(|&cur| cur <= adopted_peer_gen)
        {
            self.peer_overflow_gen.remove(&peer);
        }
        if adopted_global_gen > 0 {
            if self.adopted_global_gen.len() >= MAX_OVERFLOWED_PEERS
                && !self.adopted_global_gen.contains_key(&peer)
            {
                self.adopted_global_gen.pop_first();
            }
            let slot = self.adopted_global_gen.entry(peer).or_insert(0);
            *slot = (*slot).max(adopted_global_gen);
        }
        if let Some(entry) = self.peers.get_mut(&peer) {
            entry.refused.retain(|r| r.generation > adopted_refusal_gen);
        }
        self.state_rev = self.state_rev.wrapping_add(1);
    }

    /// Remembers the place of a refused insert, as its [`placeholder`].
    pub(super) fn keep_place(&mut self, placeholder: CrdtRecord) {
        self.state_rev = self.state_rev.wrapping_add(1);
        let first = placeholder.op_ids().id;
        let entry = self.peer(first.peer);
        // Typing on after refused text is refused one character at a time.
        if let CrdtRecord::Text { op: next, .. } = &placeholder
            && let Some((_, last)) = entry.places.iter_mut().next_back()
            && record_state_key(last) == record_state_key(&placeholder)
            && let CrdtRecord::Text { op: last, .. } = last
            && last.try_append(next)
        {
            return;
        }
        if entry.places.len() == MAX_PLACES_PER_PEER {
            entry.places.pop_first();
        }
        entry.places.insert(first.seq, placeholder);
    }

    /// All remembered refusals.
    pub(super) fn all(&self) -> impl Iterator<Item = &Refusal> {
        self.peers.values().flat_map(|p| &p.refused)
    }

    /// All remembered places.
    pub(super) fn all_places(&self) -> impl Iterator<Item = &CrdtRecord> {
        self.peers.values().flat_map(|p| p.places.values())
    }

    /// All operations other peers have not been told about, as `(peer, start, end)`.
    pub(super) fn all_skipped(&self) -> Vec<(PeerId, u64, u64)> {
        let peers = self.peers.iter();
        peers
            .flat_map(|(&peer, p)| p.skipped.iter().map(move |(s, e)| (peer, s, e)))
            .collect()
    }

    /// Remembers operations that are not passed on to other peers.
    pub(super) fn skip(&mut self, ids: IdSpan) {
        self.state_rev = self.state_rev.wrapping_add(1);
        self.peer(ids.id.peer)
            .skipped
            .insert(ids.id.seq, ids.id.seq + u64::from(ids.len));
    }

    /// Takes the operations of `author` that other peers have to be told about.
    pub(super) fn take_skipped(&mut self, author: PeerId, out: &mut Vec<CrdtRecord>) {
        let Some(entry) = self.peers.get_mut(&author) else {
            return;
        };
        let skipped = core::mem::take(&mut entry.skipped);
        if skipped.is_empty() {
            return;
        }
        self.state_rev = self.state_rev.wrapping_add(1);
        for (start, end) in skipped.iter() {
            let mut at = start;
            while at < end {
                let len = u32::try_from(end - at).unwrap_or(u32::MAX);
                out.push(CrdtRecord::Skipped {
                    ids: IdSpan::new(OpId::new(author, at), len),
                });
                at += u64::from(len);
            }
        }
    }

    /// Refusals to repeat to `author`.
    pub(super) fn of(&self, author: PeerId) -> impl Iterator<Item = &Refusal> {
        self.peers.get(&author).into_iter().flat_map(|p| &p.refused)
    }

    /// Placeholder of the first refused insert into the slot `key` that created something in `span`.
    pub(super) fn placeholder_in(&self, key: StateKey, span: IdSpan) -> Option<&CrdtRecord> {
        let places = &self.peers.get(&span.id.peer)?.places;
        let before = places.range(..span.id.seq).next_back();
        let inside = places.range(span.id.seq..=span.last().seq);
        before
            .into_iter()
            .chain(inside)
            .map(|(_, place)| place)
            .find(|place| {
                place.op_ids().last().seq >= span.id.seq && record_state_key(place) == Some(key)
            })
    }
}
