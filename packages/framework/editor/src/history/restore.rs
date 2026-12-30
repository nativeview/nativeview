//! A restore uses the same operations as undo, including for edits by other peers.
//! No character, entry, or history is copied over the live document.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_crdt::says::{About, Slot, Stand};
use nativeview_crdt::text::{DeleteSteps, IdSpan};
use nativeview_crdt::{CrdtRecord, IdSet, OpId, PeerId, TextOp};
use nativeview_sync::{StateKey, SyncClient, SyncDoc, SyncError};

use super::VersionHistory;
use crate::{Editor, EditorError, OpenPassage, Structure};

/// Compares open-passage structure and version marks while ignoring `chosen_by`, which records
/// the forward-only decision audit trail (including `Say(true)` emitted by restore itself).
fn same_open(x: &[OpenPassage], doc: &SyncDoc, y: &[OpenPassage], target: &SyncDoc) -> bool {
    x.len() == y.len()
        && x.iter().zip(y).all(|(ox, oy)| {
            ox.id == oy.id
                && ox.at == oy.at
                && ox.versions.len() == oy.versions.len()
                && ox.versions.iter().zip(&oy.versions).all(|(vx, vy)| {
                    vx.id == vy.id
                        && vx.authors == vy.authors
                        && vx.parts == vy.parts
                        && vx.is_open == vy.is_open
                        && vx.marks(doc) == vy.marks(target)
                })
        })
}

#[derive(Default)]
struct Switches(BTreeMap<Slot, IdSet>);

impl Switches {
    fn add(&mut self, slot: Slot, ops: IdSpan) {
        self.0.entry(slot).or_default().insert(ops);
    }
    fn about(self) -> Vec<About> {
        self.0
            .into_iter()
            .map(|(slot, ops)| About {
                slot,
                ops: ops.iter().collect(),
                chars: Vec::new(),
            })
            .collect()
    }
}

/// Splits `ids` at any `Say` boundary in `say_cuts` so each returned sub-span has uniform `Stand`.
fn uniform_subspans(
    slot: Slot,
    ids: IdSpan,
    say_cuts: &BTreeMap<(Slot, PeerId), Vec<u64>>,
) -> Vec<IdSpan> {
    if ids.len <= 1 {
        return vec![ids];
    }
    let Some(cuts) = say_cuts.get(&(slot, ids.id.peer)) else {
        return vec![ids];
    };
    let start = ids.id.seq;
    let end = start + u64::from(ids.len);
    let lo = cuts.partition_point(|&seq| seq <= start);
    let hi = cuts.partition_point(|&seq| seq < end);
    if lo == hi {
        return vec![ids];
    }
    let mut out = Vec::with_capacity(hi - lo + 1);
    let mut cur = start;
    for &cut in &cuts[lo..hi] {
        out.push(IdSpan::new(OpId::new(ids.id.peer, cur), (cut - cur) as u32));
        cur = cut;
    }
    out.push(IdSpan::new(OpId::new(ids.id.peer, cur), (end - cur) as u32));
    out
}

impl VersionHistory {
    /// Restores the visible blocks, marks and original character identities as one undoable
    /// forward edit. Decisions remain in the audit trail. Returning to a pending proposal can
    /// require declining it, since only its author can retract a statement.
    ///
    /// Rejects stale histories and any restore that would silently resolve a disagreement
    /// or lose a version. Capture a new history after the document changes.
    pub fn restore(
        &self,
        editor: &mut Editor,
        client: &mut SyncClient,
        now_ms: u64,
        index: usize,
    ) -> Result<(), EditorError> {
        let doc = client.doc();
        if self.key != editor.key()
            || self.source != (doc.instance_id(), doc.edit_rev(), doc.says_revision())
        {
            return Err(SyncError::InvalidValue("stale editor history").into());
        }
        self.check(index)?;
        if index == self.len() {
            return Ok(());
        }
        let target = self.snapshot(index)?;
        let mut say_cuts: BTreeMap<(Slot, PeerId), Vec<u64>> = BTreeMap::new();
        if doc.says().has_says() {
            for batch in &self.batches {
                for rec in &batch.records {
                    if let CrdtRecord::Say(say) = rec {
                        for about in &say.about {
                            for span in &about.ops {
                                let cuts = say_cuts.entry((about.slot, span.id.peer)).or_default();
                                cuts.push(span.id.seq);
                                cuts.push(span.id.seq + u64::from(span.len));
                            }
                        }
                    }
                }
            }
            for cuts in say_cuts.values_mut() {
                cuts.sort_unstable();
                cuts.dedup();
            }
        }
        let mut keys = BTreeMap::<StateKey, Vec<IdSpan>>::new();
        let mut once_spans = BTreeMap::<(StateKey, OpId), IdSet>::new();
        let mut clear_ops = BTreeMap::<StateKey, IdSet>::new();
        let mut clear_once = BTreeMap::<StateKey, BTreeSet<OpId>>::new();
        let mut off = Switches::default();
        let mut on = Switches::default();
        let mut scoped_off: Vec<(Slot, OpId, Vec<IdSpan>)> = Vec::new();
        let mut scoped_on: Vec<(Slot, OpId, Vec<IdSpan>)> = Vec::new();
        for (i, batch) in self.batches.iter().enumerate() {
            for rec in &batch.records {
                let key = match rec {
                    CrdtRecord::RgaInsert { .. } => self.key,
                    CrdtRecord::Text {
                        namespace,
                        text_id,
                        op,
                    } => {
                        let key = StateKey::scoped(*namespace, *text_id, 0);
                        let deleted = keys.entry(key).or_default();
                        if let TextOp::Delete {
                            op: del_op,
                            steps,
                            spans,
                        } = op
                        {
                            deleted.extend_from_slice(spans);
                            if *steps == DeleteSteps::Once {
                                let set = once_spans.entry((key, *del_op)).or_default();
                                for &span in spans {
                                    set.insert(span);
                                }
                            }
                            let slot = doc.slot_name(key);
                            for sub in uniform_subspans(slot, rec.op_ids(), &say_cuts) {
                                let live_stand = doc.stand(key, sub.id);
                                let needs_clear = (live_stand == Stand::Contested
                                    && (i >= index
                                        || target.doc.stand(key, sub.id) != Stand::Contested))
                                    || (i >= index
                                        && doc.is_proposed(sub.id)
                                        && live_stand == Stand::Unsaid);
                                if needs_clear {
                                    if *steps == DeleteSteps::Once {
                                        clear_once.entry(key).or_default().insert(*del_op);
                                    } else {
                                        clear_ops.entry(key).or_default().insert(sub);
                                    }
                                }
                            }
                        }
                        if !matches!(op, TextOp::Mark { .. }) {
                            continue;
                        }
                        key
                    }
                    _ => continue,
                };
                let ids = rec.op_ids();
                let wanted = i < index && target.doc.is_on(key, ids.id);
                if wanted != doc.is_on(key, ids.id)
                    || (i >= index
                        && doc.is_proposed(ids.id)
                        && doc.stand(key, ids.id) == Stand::Unsaid)
                    || (doc.stand(key, ids.id) == Stand::Contested
                        && (i >= index || target.doc.stand(key, ids.id) != Stand::Contested))
                {
                    let switches = if wanted { &mut on } else { &mut off };
                    switches.add(doc.slot_name(key), ids);
                }
            }
        }
        // Restore the original deletes too. A rewrite's deletes, for example, name the
        // passage that it replaced. A fresh delete of the same words would mean something else.
        for (&key, all) in &keys {
            if all.is_empty() {
                continue;
            }
            let slot = doc.slot_name(key);
            let effective = |d: &SyncDoc| -> (IdSet, BTreeMap<OpId, IdSet>) {
                let mut ops = IdSet::default();
                let mut once: BTreeMap<OpId, IdSet> = BTreeMap::new();
                for del in d
                    .read_text(key)
                    .into_iter()
                    .flat_map(|seq| seq.deletes_on(all))
                {
                    if del.ops.len == 1 && once_spans.contains_key(&(key, del.ops.id)) {
                        let entry = once.entry(del.ops.id).or_default();
                        for span in del.chars {
                            entry.insert(span);
                        }
                    } else {
                        ops.insert(del.ops);
                    }
                }
                (ops, once)
            };
            let (live_ops, mut live_once) = effective(doc);
            let (wanted_ops, wanted_once) = effective(&target.doc);
            for span in live_ops.iter().flat_map(|s| wanted_ops.outside(s)) {
                off.add(slot, span);
            }
            for span in wanted_ops.iter().flat_map(|s| live_ops.outside(s)) {
                on.add(slot, span);
            }
            if let Some(cleared) = clear_ops.get(&key) {
                for span in cleared.iter().flat_map(|s| wanted_ops.outside(s)) {
                    off.add(slot, span);
                }
            }
            let cleared_once = clear_once.get(&key);
            let once_ids: BTreeSet<OpId> = live_once
                .keys()
                .chain(wanted_once.keys())
                .chain(cleared_once.into_iter().flat_map(|s| s.iter()))
                .copied()
                .collect();
            for op in once_ids {
                let cleared = cleared_once.is_some_and(|s| s.contains(&op));
                let live_chars = live_once.remove(&op).unwrap_or_default();
                let wanted_chars = wanted_once.get(&op);
                let Some(wanted_chars) = wanted_chars.filter(|w| !w.is_empty()) else {
                    if !live_chars.is_empty() || cleared {
                        off.add(slot, IdSpan::new(op, 1));
                    }
                    continue;
                };
                let wanted_is_full = once_spans
                    .get(&(key, op))
                    .is_some_and(|full| full.iter().all(|s| wanted_chars.outside(s).is_empty()));
                if cleared || live_chars.is_empty() {
                    if wanted_is_full {
                        on.add(slot, IdSpan::new(op, 1));
                    } else {
                        if cleared {
                            off.add(slot, IdSpan::new(op, 1));
                        }
                        scoped_on.push((slot, op, wanted_chars.iter().collect()));
                    }
                } else {
                    let extra_off: Vec<IdSpan> = live_chars
                        .iter()
                        .flat_map(|s| wanted_chars.outside(s))
                        .collect();
                    let missing_on: Vec<IdSpan> = wanted_chars
                        .iter()
                        .flat_map(|s| live_chars.outside(s))
                        .collect();
                    if !extra_off.is_empty() {
                        scoped_off.push((slot, op, extra_off));
                    }
                    if !missing_on.is_empty() {
                        scoped_on.push((slot, op, missing_on));
                    }
                }
            }
        }
        editor.run(client, now_ms, false, |_, tx| {
            tx.say(false, off.about())?;
            for (slot, op, chars) in scoped_off {
                tx.say(
                    false,
                    vec![About {
                        slot,
                        ops: vec![IdSpan::new(op, 1)],
                        chars,
                    }],
                )?;
            }
            tx.say(true, on.about())?;
            for (slot, op, chars) in scoped_on {
                tx.say(
                    true,
                    vec![About {
                        slot,
                        ops: vec![IdSpan::new(op, 1)],
                        chars,
                    }],
                )?;
            }
            for &key in keys.keys() {
                let Some(seq) = tx.client.doc().read_text(key) else {
                    continue;
                };
                let wanted: IdSet = target
                    .doc
                    .read_text(key)
                    .into_iter()
                    .flat_map(|t| t.visible_spans())
                    .collect();
                let extra: Vec<_> = seq
                    .visible_spans()
                    .flat_map(|s| wanted.outside(s))
                    .collect();
                // A statement can have switched a delete for only part of its character range.
                if let Some((ops, chars)) = seq.hiding(&wanted.iter().collect::<Vec<_>>()) {
                    tx.say(
                        false,
                        vec![About {
                            slot: tx.client.doc().slot_name(key),
                            ops,
                            chars,
                        }],
                    )?;
                }
                if !extra.is_empty() {
                    tx.delete(key.raw(), &extra)?;
                }
            }
            let doc = tx.client.doc();
            let restored = Structure::read(doc, self.key);
            let expected = &target.structure.blocks;
            if restored.blocks.len() != expected.len()
                || restored.blocks.iter().zip(expected).any(|(x, y)| {
                    x.id != y.id
                        || x.kind != y.kind
                        || x.attributes != y.attributes
                        || x.text_with_versions(doc) != y.text_with_versions(&target.doc)
                        || x.marks(doc) != y.marks(&target.doc)
                        || !same_open(&x.open, doc, &y.open, &target.doc)
                })
            {
                return Err(EditorError::OpenPassage);
            }
            Ok(())
        })
    }
}
