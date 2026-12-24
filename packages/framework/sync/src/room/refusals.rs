//! What a [`super::Room`] remembers about operations it did not pass on.
//!
//! - A refusal must reach its author, or the author keeps text nobody else has. The frame can get
//!   lost with a connection, so the room repeats its refusals whenever the author asks for a
//!   catch-up. Authors ignore what they already took back.
//! - An accepted operation can refer to refused text (someone typed on before the refusal
//!   arrived). The room then keeps the refused characters as invisible placeholders and sends them
//!   along. It creates them only at that point: an author without write permission leaves no trace.
//! - Other peers learn which numbers of an author they will never see, so their version vectors
//!   stay exact.

use std::collections::{BTreeMap, VecDeque};

use nativeview_crdt::text::{IdSpan, TextBody, TextOp, TextSide};
use nativeview_crdt::{CrdtRecord, OpId, PeerId, SeqRanges};

use crate::handles::StateKey;
use crate::wire::SyncRejectReason;

/// Refusals remembered per author.
pub(super) const MAX_REFUSALS_PER_PEER: usize = 256;
/// Authors with remembered refusals.
pub(super) const MAX_REFUSED_PEERS: usize = 1_024;

/// Refused operations with consecutive ids and one reason.
#[derive(Debug, Clone)]
pub(super) struct Refusal {
    pub(super) ids: IdSpan,
    pub(super) reason: SyncRejectReason,
    /// Place of the characters when this was a text insert.
    pub(super) text: Option<(StateKey, Option<OpId>, TextSide)>,
}

#[derive(Debug, Default)]
struct PeerRefusals {
    refused: VecDeque<Refusal>,
    /// Operations other peers have not been told about.
    skipped: SeqRanges,
}

/// All remembered refusals of a room.
#[derive(Debug, Default)]
pub(super) struct Refusals {
    peers: BTreeMap<PeerId, PeerRefusals>,
}

impl Refusals {
    fn peer(&mut self, peer: PeerId) -> &mut PeerRefusals {
        if self.peers.len() >= MAX_REFUSED_PEERS && !self.peers.contains_key(&peer) {
            // Losing an entry costs its author a full resync at worst, never consistency.
            self.peers.pop_first();
        }
        self.peers.entry(peer).or_default()
    }

    /// Remembers a refused record.
    pub(super) fn refuse(&mut self, record: &CrdtRecord, key: StateKey, reason: SyncRejectReason) {
        let ids = record.op_ids();
        let text = match record {
            CrdtRecord::Text {
                op: TextOp::Insert { parent, side, .. },
                ..
            } => Some((key, *parent, *side)),
            _ => None,
        };
        let entry = self.peer(ids.id.peer);
        if let Some(last) = entry.refused.back_mut()
            && last.reason == reason
            && last.ids.id.seq + u64::from(last.ids.len) == ids.id.seq
            && let Some(len) = last.ids.len.checked_add(ids.len)
        {
            let continues = match (&last.text, &text) {
                (None, None) => true,
                (Some((a, ..)), Some((b, Some(parent), TextSide::Right))) => {
                    a == b && parent.peer == ids.id.peer && parent.seq + 1 == ids.id.seq
                }
                _ => false,
            };
            if continues {
                last.ids.len = len;
                return;
            }
        }
        self.remember(Refusal { ids, reason, text });
    }

    pub(super) fn remember(&mut self, refusal: Refusal) {
        let entry = self.peer(refusal.ids.id.peer);
        if entry.refused.len() == MAX_REFUSALS_PER_PEER {
            entry.refused.pop_front();
        }
        entry.refused.push_back(refusal);
    }

    /// All remembered refusals.
    pub(super) fn all(&self) -> impl Iterator<Item = &Refusal> {
        self.peers.values().flat_map(|p| &p.refused)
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

    /// Placeholder of the first refused text insert that created a character in `span`.
    pub(super) fn placeholder_in(&self, key: StateKey, span: IdSpan) -> Option<TextOp> {
        self.of(span.id.peer).find_map(|refusal| {
            let (text, parent, side) = refusal.text?;
            let ids = refusal.ids;
            let overlaps =
                ids.id.seq <= span.last().seq && span.id.seq <= ids.last().seq && text == key;
            overlaps.then_some(TextOp::Insert {
                id: ids.id,
                parent,
                side,
                body: TextBody::Refused(ids.len),
            })
        })
    }
}
