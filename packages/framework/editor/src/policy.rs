//! Room-policy helpers for origin integrity and open-passage hidden-text authorization.

use nativeview_crdt::text::{AnchorSide, IdSpan, TextAnchor, TextBody, TextOp, TextSide};
use nativeview_crdt::{CrdtRecord, IdSet, OpId, PeerId};
use nativeview_sync::{StateKey, SyncDoc, SyncSlotKind};

use crate::SEPARATOR;
use crate::log::text_of_entry;
use crate::structure::Structure;

/// Returns `true` when every non-separator character added by `records` is accompanied in the same
/// unit by an active setting formatting mark of `kind` authored by the same peer covering those
/// characters in document order, with no same-unit clearing mark or `Say(false)` deactivating it.
///
/// Use inside `RoomPolicy::validate_unit` to enforce that automated or bot peers never insert
/// unmarked text (P12 / P15).
pub fn names_its_origin(records: &[CrdtRecord], kind: u16) -> bool {
    struct OriginMark {
        slot: (u16, u64),
        op: OpId,
        start: TextAnchor,
        end: TextAnchor,
    }
    struct MonotonicChain {
        slot: (u16, u64),
        peer: PeerId,
        extensible: bool,
        last: u64,
        runs: Vec<(u64, u64)>,
        non_sep: Vec<u64>,
    }
    impl MonotonicChain {
        fn contains_char(&self, seq: u64) -> bool {
            self.runs.iter().any(|&(lo, hi)| seq >= lo && seq <= hi)
        }
    }

    let mut marks: Vec<OriginMark> = Vec::new();
    let mut chains: Vec<MonotonicChain> = Vec::new();

    for rec in records {
        let CrdtRecord::Text {
            namespace,
            text_id,
            op,
        } = rec
        else {
            continue;
        };
        let slot = (*namespace, *text_id);
        match op {
            TextOp::Mark {
                op,
                kind: mk,
                value,
                start,
                end,
                ..
            } if *mk == kind => {
                // Reject any same-unit mark clearing `kind` (P15 bypass guard).
                if value.is_none() {
                    return false;
                }
                marks.push(OriginMark {
                    slot,
                    op: *op,
                    start: *start,
                    end: *end,
                });
            }
            TextOp::Insert {
                id,
                parent,
                side,
                body: TextBody::Text(text),
            } => {
                let mut count = 0u64;
                let mut non_sep = Vec::new();
                for (offset, ch) in text.chars().enumerate() {
                    let Some(seq) = id.seq.checked_add(offset as u64) else {
                        return false;
                    };
                    count += 1;
                    if ch != SEPARATOR {
                        non_sep.push(seq);
                    }
                }
                if count == 0 {
                    continue;
                }
                let run_first = id.seq;
                let Some(run_last) = id.seq.checked_add(count - 1) else {
                    return false;
                };
                // In Fugue, a right-appended chain where each chunk's parent is strictly
                // the previous chunk's last character is guaranteed monotonic in document
                // order; keep exact inserted runs so sequence gaps cannot be forged as anchors.
                let extends = chains.last_mut().filter(|c| {
                    c.extensible
                        && c.slot == slot
                        && c.peer == id.peer
                        && *side == TextSide::Right
                        && *parent == Some(OpId::new(id.peer, c.last))
                        && run_first > c.last
                });
                if let Some(chain) = extends {
                    chain.last = run_last;
                    chain.runs.push((run_first, run_last));
                    chain.non_sep.extend(non_sep);
                } else {
                    chains.push(MonotonicChain {
                        slot,
                        peer: id.peer,
                        extensible: true,
                        last: run_last,
                        runs: vec![(run_first, run_last)],
                        non_sep,
                    });
                }
            }
            TextOp::Fill { parts, .. } => {
                for part in parts {
                    if part.span.len == 0 {
                        continue;
                    }
                    let first = part.span.id.seq;
                    let Some(last) = first.checked_add(u64::from(part.span.len) - 1) else {
                        return false;
                    };
                    let non_sep: Vec<u64> = (first..=last).collect();
                    chains.push(MonotonicChain {
                        slot,
                        peer: part.span.id.peer,
                        extensible: false,
                        last,
                        runs: vec![(first, last)],
                        non_sep,
                    });
                }
            }
            TextOp::Insert {
                body: TextBody::Withheld(_),
                ..
            } => return false,
            _ => {}
        }
    }

    // Reject any same-unit `Say(false)` that deactivates one of the origin marks.
    for rec in records {
        if let CrdtRecord::Say(say) = rec
            && !say.on
        {
            for about in &say.about {
                let about_slot = (about.slot.namespace, about.slot.entity);
                if marks.iter().any(|m| {
                    m.slot == about_slot && about.ops.iter().any(|span| span.contains(m.op))
                }) {
                    return false;
                }
            }
        }
    }

    let covered = |chain: &MonotonicChain, seq: u64| -> bool {
        marks.iter().any(|m| {
            if m.slot != chain.slot || m.op.peer != chain.peer || m.op.seq <= seq {
                return false;
            }
            let start_ok = m.start == TextAnchor::START
                || (m.start.id.peer == chain.peer
                    && chain.contains_char(m.start.id.seq)
                    && match m.start.side {
                        AnchorSide::Before => m.start.id.seq <= seq,
                        AnchorSide::After => m.start.id.seq < seq,
                    });
            let end_ok = m.end == TextAnchor::END
                || (m.end.id.peer == chain.peer
                    && chain.contains_char(m.end.id.seq)
                    && match m.end.side {
                        AnchorSide::After => m.end.id.seq >= seq,
                        AnchorSide::Before => m.end.id.seq > seq,
                    });
            start_ok && end_ok
        })
    };

    chains
        .iter()
        .all(|chain| chain.non_sep.iter().all(|&seq| covered(chain, seq)))
}

/// Returns `true` when every character in `spans` of text `key` belongs to a version of a
/// currently open passage in the document stored in `doc`.
///
/// Use inside `RoomPolicy::may_read_hidden` so late joiners can fetch the old words of an open
/// passage via `SyncClient::request_text` without leaking deleted text outside open passages.
pub fn is_in_open_passage(doc: &SyncDoc, key: StateKey, spans: &[IdSpan]) -> bool {
    if spans.is_empty() {
        return false;
    }
    // Locate the document RGA log that legitimately owns `key` (by verifying an entry id hashes
    // to `key` under that document's key, preventing spoofing via unrelated RGA slots).
    let mut doc_key: Option<StateKey> = None;
    for meta in doc.meta_slice() {
        if meta.kind != SyncSlotKind::RgaList {
            continue;
        }
        let candidate = meta.state_key;
        if let Some(rga) = doc.read_rga(candidate)
            && rga
                .iter_visible()
                .any(|node| text_of_entry(candidate, node.id.into()) == key.raw())
        {
            doc_key = Some(candidate);
            break;
        }
    }
    let Some(doc_key) = doc_key else {
        return false;
    };
    let structure = Structure::read(doc, doc_key);
    let mut allowed = IdSet::default();
    for block in &structure.blocks {
        for open in &block.open {
            for version in &open.versions {
                for (text_key, vspans) in version.chars() {
                    if text_key == key {
                        for &s in vspans {
                            allowed.insert(s);
                        }
                    }
                }
            }
        }
    }
    spans.iter().all(|&span| allowed.outside(span).is_empty())
}
