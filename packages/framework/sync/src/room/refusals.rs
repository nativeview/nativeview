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
pub(super) const MAX_REFUSALS_PER_PEER: usize = 256;
/// Refused inserts per author whose place is remembered.
pub(super) const MAX_PLACES_PER_PEER: usize = 4_096;
/// Authors with remembered refusals.
pub(super) const MAX_REFUSED_PEERS: usize = 1_024;

/// Refused operations with consecutive ids and one reason.
#[derive(Debug, Clone, Copy)]
pub(super) struct Refusal {
    pub(super) ids: IdSpan,
    pub(super) reason: SyncRejectReason,
}

#[derive(Debug, Default)]
struct PeerRefusals {
    refused: VecDeque<Refusal>,
    /// Placeholders of refused inserts, by their first operation.
    places: BTreeMap<u64, CrdtRecord>,
    /// Operations other peers have not been told about.
    skipped: SeqRanges,
}

/// All remembered refusals of a room.
#[derive(Debug, Default)]
pub(super) struct Refusals {
    peers: BTreeMap<PeerId, PeerRefusals>,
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
    fn peer(&mut self, peer: PeerId) -> &mut PeerRefusals {
        if self.peers.len() >= MAX_REFUSED_PEERS && !self.peers.contains_key(&peer) {
            // Losing an entry costs its author a full resync at worst, never consistency.
            self.peers.pop_first();
        }
        self.peers.entry(peer).or_default()
    }

    /// Remembers that `ids` were refused, to tell their author again.
    pub(super) fn refuse(&mut self, ids: IdSpan, reason: SyncRejectReason) {
        let entry = self.peer(ids.id.peer);
        if let Some(last) = entry.refused.back_mut()
            && last.reason == reason
            && last.ids.id.seq + u64::from(last.ids.len) == ids.id.seq
            && let Some(len) = last.ids.len.checked_add(ids.len)
        {
            last.ids.len = len;
            return;
        }
        if entry.refused.len() == MAX_REFUSALS_PER_PEER {
            entry.refused.pop_front();
        }
        entry.refused.push_back(Refusal { ids, reason });
    }

    /// Remembers the place of a refused insert, as its [`placeholder`].
    pub(super) fn keep_place(&mut self, placeholder: CrdtRecord) {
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
        self.peer(ids.id.peer)
            .skipped
            .insert(ids.id.seq, ids.id.seq + u64::from(ids.len));
    }

    /// Takes the operations of `author` that other peers have to be told about.
    pub(super) fn take_skipped(&mut self, author: PeerId, out: &mut Vec<CrdtRecord>) {
        let Some(entry) = self.peers.get_mut(&author) else {
            return;
        };
        for (start, end) in core::mem::take(&mut entry.skipped).iter() {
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
