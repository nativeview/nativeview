//! Document maintenance: causal tombstone compaction, departed-peer gap retirement, and
//! per-frame expansion work estimation.

use nativeview_crdt::text::{IdSpan, TextCompactionStats};
use nativeview_crdt::{CrdtRecord, OpId, PeerId, VersionVector};

use super::delta::record_state_key;
use super::{SyncDoc, SyncSlotData};
use crate::handles::StateKey;

/// Summary of space reclaimed by [`SyncDoc::compact`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DocCompactionStats {
    /// Aggregated statistics across all compacted [`nativeview_crdt::TextSeq`] slots.
    pub text: TextCompactionStats,
    /// Total tombstones removed across all [`nativeview_crdt::RgaList`] slots.
    pub removed_rga_tombstones: usize,
}

impl SyncDoc {
    /// Compacts causally stable tombstones and delete logs across all `TextSeq` and `RgaList`
    /// slots once every known peer has observed `stable` and no peer can undo them.
    pub fn compact(&mut self, stable: &VersionVector) -> DocCompactionStats {
        let mut stats = DocCompactionStats::default();
        for payload in &mut self.payloads {
            match &mut payload.data {
                SyncSlotData::Text(slot) => {
                    let s = slot.seq.compact(stable);
                    stats.text.removed_runs += s.removed_runs;
                    stats.text.removed_chars += s.removed_chars;
                    stats.text.removed_deletes += s.removed_deletes;
                    stats.text.removed_hidden_bytes += s.removed_hidden_bytes;
                }
                SyncSlotData::RgaList { list } => {
                    stats.removed_rga_tombstones += list.compact(stable);
                }
                _ => {}
            }
        }
        self.compacted_through.merge(stable);
        if stats.removed_rga_tombstones > 0
            || stats.text.removed_runs > 0
            || stats.text.removed_chars > 0
            || stats.text.removed_deletes > 0
            || stats.text.removed_hidden_bytes > 0
        {
            self.note_doc_reset();
        }
        stats
    }

    /// Marks causally stable `remove_ids` as tombstoned inside the RGA list at `key` and
    /// immediately compacts all tombstones covered by `stable`.
    ///
    /// Callers must only pass IDs whose removal is semantically equivalent for all replicas
    /// (for example, superseded style/attribute entries strictly inside `stable`).
    pub fn compact_rga_entries(
        &mut self,
        key: StateKey,
        remove_ids: &[OpId],
        stable: &VersionVector,
    ) -> usize {
        let Some(slot) = self.slot_for_key(key) else {
            return 0;
        };
        let mut removed = 0usize;
        if let SyncSlotData::RgaList { list } = &mut self.payloads[slot.index()].data {
            for &id in remove_ids {
                if stable.contains(id) && list.delete(id) {
                    removed += 1;
                }
            }
            let _ = list.compact(stable);
        }
        if removed > 0 {
            self.mark_slot_dirty(slot);
            self.note_doc_reset();
        }
        removed
    }

    /// Closes every unbridged sequence gap for a permanently departed `peer`, dropping any
    /// `TextSeq` waiting operations blocked on those lost sequences and advancing `peer`'s
    /// causal frontier to its highest known sequence. Returns the permanently closed gap spans.
    pub fn retire_peer(&mut self, peer: PeerId) -> Vec<IdSpan> {
        let last_known = self.last_known_seq(peer);
        let frontier = self.version_vector.get(peer);
        if last_known <= frontier {
            self.out_of_order_seqs.remove(&peer);
            return Vec::new();
        }
        let mut lost = Vec::new();
        let mut cursor = frontier + 1;
        while cursor <= last_known {
            let remaining = last_known - cursor + 1;
            let len = u32::try_from(remaining).unwrap_or(u32::MAX);
            let span = IdSpan::new(OpId::new(peer, cursor), len);
            lost.extend(self.unobserved(span));
            cursor = cursor.saturating_add(u64::from(len));
        }
        let _ = self.close_lost_peer_gaps(&lost);
        self.advance_causal_peer(peer, last_known);
        self.note_doc_reset();
        lost
    }

    /// Drops `TextSeq` waiting operations blocked on permanently lost `lost` spans across all
    /// text slots. Only called for permanently retired peers (`SYNC_FLAG_PEER_RETIRED`), never
    /// for ordinary refused-op `Skipped` records whose placeholders may arrive out of order.
    pub(crate) fn close_lost_peer_gaps(&mut self, lost: &[IdSpan]) -> usize {
        if lost.is_empty() {
            return 0;
        }
        let mut dropped = 0usize;
        for payload in &mut self.payloads {
            if let SyncSlotData::Text(slot) = &mut payload.data {
                dropped += slot.seq.close_lost_peer_gaps(lost);
            }
        }
        dropped
    }

    /// Estimates the expansion work units of `records` in O(records), stopping early as soon as
    /// `budget` is exceeded. Prevents quadratic `Say`×`Delete` and `Delete`×`Run` DoS frames.
    pub fn estimate_frame_work(&self, records: &[CrdtRecord], budget: u64) -> u64 {
        let mut total = 0u64;
        for rec in records {
            let cost = match rec {
                CrdtRecord::Say(say) => {
                    let answers: u64 = say.answers.iter().map(|s| u64::from(s.len)).sum();
                    let about: u64 = say
                        .about
                        .iter()
                        .map(|a| {
                            let ops: u64 = a.ops.iter().map(|s| u64::from(s.len)).sum();
                            let chars: u64 = a.chars.iter().map(|s| u64::from(s.len)).sum();
                            ops.saturating_add(chars).max(1)
                        })
                        .sum();
                    1u64.saturating_add(answers).saturating_add(about)
                }
                CrdtRecord::Unsay(unsay) => {
                    let say_cost = self.says.get(unsay.say).map_or(1, |say| {
                        say.about
                            .iter()
                            .flat_map(|a| &a.ops)
                            .map(|s| u64::from(s.len))
                            .sum::<u64>()
                            .max(1)
                    });
                    1u64.saturating_add(say_cost)
                }
                CrdtRecord::Text { op, .. } => match op {
                    nativeview_crdt::text::TextOp::Insert { body, .. } => {
                        1u64.saturating_add(u64::from(body.char_len().unwrap_or(1)) / 64)
                    }
                    nativeview_crdt::text::TextOp::Delete { spans, .. } => {
                        let run_est = record_state_key(rec)
                            .and_then(|k| self.read_text(k))
                            .map_or(spans.len() as u64, |t| {
                                t.estimate_delete_runs(spans, budget.saturating_sub(total))
                            });
                        1u64.saturating_add(run_est.max(spans.len() as u64))
                    }
                    nativeview_crdt::text::TextOp::Mark { .. } => 1,
                    nativeview_crdt::text::TextOp::Fill { parts, .. } => {
                        1u64.saturating_add(parts.len() as u64)
                    }
                },
                _ => 1,
            };
            total = total.saturating_add(cost);
            if total > budget {
                return total;
            }
        }
        total
    }
}
