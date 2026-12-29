//! A restore uses the same operations as undo, including for edits by other peers.
//! No character, entry, or history is copied over the live document.

use std::collections::BTreeMap;

use nativeview_crdt::says::{About, Slot, Stand};
use nativeview_crdt::{CrdtRecord, IdSet, TextOp};
use nativeview_sync::{StateKey, SyncClient, SyncDoc, SyncError};

use super::VersionHistory;
use crate::{Editor, EditorError, Structure};

#[derive(Default)]
struct Switches(BTreeMap<Slot, IdSet>);

impl Switches {
    fn add(&mut self, slot: Slot, ops: nativeview_crdt::text::IdSpan) {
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
        let mut keys = BTreeMap::<StateKey, Vec<_>>::new();
        let mut off = Switches::default();
        let mut on = Switches::default();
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
                        if let TextOp::Delete { spans, .. } = op {
                            deleted.extend_from_slice(spans);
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
            let effective = |doc: &SyncDoc| -> IdSet {
                doc.read_text(key)
                    .into_iter()
                    .flat_map(|seq| seq.deletes_on(all))
                    .map(|d| d.ops)
                    .collect()
            };
            let live = effective(doc);
            let wanted = effective(&target.doc);
            for span in live.iter().flat_map(|s| wanted.outside(s)) {
                off.add(slot, span);
            }
            for span in wanted.iter().flat_map(|s| live.outside(s)) {
                on.add(slot, span);
            }
        }
        editor.run(client, now_ms, false, |_, tx| {
            tx.say(false, off.about())?;
            tx.say(true, on.about())?;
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
                })
            {
                return Err(EditorError::OpenPassage);
            }
            Ok(())
        })
    }
}
