//! Statement-based version selection (`Editor::choose`) and stretch attachment helpers.

use std::collections::{BTreeMap, HashSet};

use nativeview_crdt::says::About;
use nativeview_crdt::text::{IdSpan, TextAnchor};
use nativeview_crdt::{OpId, PeerId};
use nativeview_sync::{StateKey, SyncClient, SyncDoc};

use crate::editor::Editor;
use crate::error::EditorError;
use crate::log::{Change, Edge, Id, Ids, MAX_SPANS, Stretch, text_of_entry};
use crate::replace::{OpenPassage, Rewrite, joined};
use crate::transaction::Transaction;

impl Editor {
    /// Decides for one version of an open passage by version id (`None` = the old passage, or
    /// empty block for a contested inserted block). Emits one unit (`Change::Choose` + `Say`s),
    /// deleting nothing; undo brings the exact prior state (including any disagreement) back.
    pub fn choose(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        passage: Id,
        version: Option<Id>,
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |_, tx| {
            let open = tx
                .structure
                .blocks
                .iter()
                .flat_map(|b| &b.open)
                .find(|open| open.id == passage)
                .cloned()
                .ok_or(EditorError::UnknownPassage)?;
            if !open.versions.iter().any(|v| v.id == version) {
                return Err(EditorError::UnknownPassage);
            }

            let mut group_rewrites: Vec<Rewrite> = Vec::new();
            let mut seen_rids: HashSet<Id> = HashSet::new();
            for v in &open.versions {
                let Some(vid) = v.id else { continue };
                if let Some(r) = tx
                    .structure
                    .rewrites
                    .iter()
                    .find(|r| r.id == vid || r.besides.iter().any(|b| b.id == vid))
                    && seen_rids.insert(r.id)
                {
                    group_rewrites.push(r.clone());
                }
            }

            if group_rewrites.is_empty() {
                return choose_open_new(tx, &open, passage, version);
            }

            let chosen_beside = version.and_then(|vid| {
                group_rewrites.iter().find_map(|r| {
                    r.besides
                        .iter()
                        .find(|b| b.id == vid)
                        .map(|b| (r.id, *b))
                })
            });

            let seen = collect_seen(tx, &open, &group_rewrites);
            tx.push(Change::Choose {
                place: passage,
                version,
                seen,
            })?;

            let log_slot = tx.client.doc().slot_name(tx.key);
            let mut on_by_slot: BTreeMap<nativeview_crdt::says::Slot, (Vec<IdSpan>, Vec<IdSpan>)> =
                BTreeMap::new();
            let mut off_by_slot: BTreeMap<nativeview_crdt::says::Slot, (Vec<IdSpan>, Vec<IdSpan>)> =
                BTreeMap::new();
            let push_op = |map: &mut BTreeMap<_, (Vec<IdSpan>, Vec<IdSpan>)>,
                           slot,
                           span: IdSpan| {
                let entry = map.entry(slot).or_default();
                if !entry.0.contains(&span) {
                    entry.0.push(span);
                }
            };

            for r in &group_rewrites {
                for &cid in &r.active_choices {
                    push_op(&mut off_by_slot, log_slot, IdSpan::new(cid.into(), 1));
                }
            }

            if let Some((rid, beside)) = chosen_beside {
                for r in &group_rewrites {
                    if r.id == rid {
                        for &eid in &r.unit_entries {
                            push_op(&mut on_by_slot, log_slot, IdSpan::new(eid.into(), 1));
                        }
                        let own_key = StateKey(text_of_entry(tx.key, r.id));
                        let own_slot = tx.client.doc().slot_name(own_key);
                        for op in text_unit_mark_ops(tx.client.doc(), own_key, r.id) {
                            push_op(&mut on_by_slot, own_slot, op);
                        }
                        for (text_raw, ops) in &r.unit_deletes {
                            let slot = tx.client.doc().slot_name(StateKey(*text_raw));
                            for &op in ops {
                                push_op(&mut off_by_slot, slot, op);
                            }
                        }
                        if !r.undo_deletes.is_empty() {
                            for &op in &r.undo_deletes {
                                push_op(&mut off_by_slot, own_slot, op);
                            }
                        }
                        for b in &r.besides {
                            let span = IdSpan::new(b.id.into(), 1);
                            if b.order == beside.order {
                                push_op(&mut on_by_slot, log_slot, span);
                            } else {
                                push_op(&mut off_by_slot, log_slot, span);
                            }
                        }
                    } else {
                        turn_off_rewrite(tx, r, log_slot, &mut off_by_slot);
                    }
                }
            } else if let Some(chosen_id) = version {
                for r in &group_rewrites {
                    if r.id == chosen_id {
                        for &eid in &r.unit_entries {
                            push_op(&mut on_by_slot, log_slot, IdSpan::new(eid.into(), 1));
                        }
                        let own_key = StateKey(text_of_entry(tx.key, r.id));
                        let own_slot = tx.client.doc().slot_name(own_key);
                        for op in text_unit_mark_ops(tx.client.doc(), own_key, r.id) {
                            push_op(&mut on_by_slot, own_slot, op);
                        }
                        let active_stretches = attached_stretch_chars(tx, r);
                        for (text_raw, ops) in &r.unit_deletes {
                            let slot = tx.client.doc().slot_name(StateKey(*text_raw));
                            if let Some((chars_limit, is_partial)) = active_stretches.get(text_raw)
                            {
                                let entry = on_by_slot.entry(slot).or_default();
                                for &op in ops {
                                    if !entry.0.contains(&op) {
                                        entry.0.push(op);
                                    }
                                }
                                if *is_partial {
                                    entry.1.extend(chars_limit.iter().copied());
                                }
                            }
                        }
                        if !r.undo_deletes.is_empty() {
                            for &op in &r.undo_deletes {
                                push_op(&mut off_by_slot, own_slot, op);
                            }
                        }
                        for b in &r.besides {
                            push_op(&mut off_by_slot, log_slot, IdSpan::new(b.id.into(), 1));
                        }
                    } else {
                        turn_off_rewrite(tx, r, log_slot, &mut off_by_slot);
                    }
                }
            } else {
                for r in &group_rewrites {
                    turn_off_rewrite(tx, r, log_slot, &mut off_by_slot);
                }
            }

            let to_about = |map: BTreeMap<_, (Vec<IdSpan>, Vec<IdSpan>)>| -> Vec<About> {
                map.into_iter()
                    .filter(|(_, (ops, _))| !ops.is_empty())
                    .map(|(slot, (ops, chars))| About { slot, ops, chars })
                    .collect()
            };
            let off_about = to_about(off_by_slot);
            let on_about = to_about(on_by_slot);
            if !off_about.is_empty() {
                tx.say(false, off_about)?;
            }
            if !on_about.is_empty() {
                tx.say(true, on_about)?;
            }
            Ok(())
        })
    }
}

fn choose_open_new(
    tx: &mut Transaction<'_>,
    open: &OpenPassage,
    passage: Id,
    version: Option<Id>,
) -> Result<(), EditorError> {
    let prior_choices: Vec<IdSpan> = tx
        .client
        .doc()
        .read_rga(tx.key)
        .map_or_else(Vec::new, |rga| {
            rga.iter_visible()
                .filter(|node| tx.client.doc().is_on(tx.key, node.id))
                .filter_map(|node| {
                    let entry = crate::log::Entry::from_value(&node.value)?;
                    matches!(entry.change, Change::Choose { place, .. } if place == passage)
                        .then_some(IdSpan::new(node.id, 1))
                })
                .collect()
        });
    let mut seen: Vec<Ids> = vec![Ids::from(IdSpan::new(passage.into(), 1))];
    for &span in &prior_choices {
        seen.push(Ids::from(span));
    }
    for v in &open.versions {
        for (_, spans) in v.chars() {
            for &s in spans {
                seen.push(Ids::from(s));
            }
        }
    }
    seen.truncate(MAX_SPANS);
    tx.push(Change::Choose {
        place: passage,
        version,
        seen,
    })?;
    let log_slot = tx.client.doc().slot_name(tx.key);
    let mut about = vec![About {
        slot: log_slot,
        ops: vec![IdSpan::new(passage.into(), 1)],
        chars: Vec::new(),
    }];
    let own_key = StateKey(text_of_entry(tx.key, passage));
    let mark_ops = text_unit_mark_ops(tx.client.doc(), own_key, passage);
    if !mark_ops.is_empty() {
        about.push(About {
            slot: tx.client.doc().slot_name(own_key),
            ops: mark_ops,
            chars: Vec::new(),
        });
    }
    let mut off_about = Vec::new();
    if !prior_choices.is_empty() {
        off_about.push(About {
            slot: log_slot,
            ops: prior_choices,
            chars: Vec::new(),
        });
    }
    if version.is_some() {
        let undo_deletes = author_withdraw_deletes(tx.client.doc(), log_slot, passage, own_key);
        if !undo_deletes.is_empty() {
            off_about.push(About {
                slot: tx.client.doc().slot_name(own_key),
                ops: undo_deletes,
                chars: Vec::new(),
            });
        }
    }
    if !off_about.is_empty() {
        tx.say(false, off_about)?;
    }
    tx.say(version.is_some(), about)?;
    Ok(())
}

/// Delete ops on `text_key` emitted by the author's active `Say(false)` (withdraw/undo) units
/// targeting `entry_id`, whether or not those statements were answered by later `Say(true)`.
pub(crate) fn author_withdraw_deletes(
    doc: &SyncDoc,
    log_slot: nativeview_crdt::says::Slot,
    entry_id: Id,
    text_key: StateKey,
) -> Vec<IdSpan> {
    if !doc.says().has_says() {
        return Vec::new();
    }
    let Some(seq) = doc.read_text(text_key) else {
        return Vec::new();
    };
    let about = [About {
        slot: log_slot,
        ops: vec![IdSpan::new(entry_id.into(), 1)],
        chars: Vec::new(),
    }];
    let mut out = Vec::new();
    for span in doc.says().counting(&about, Some(PeerId(entry_id.peer))) {
        for off in 0..u64::from(span.len) {
            let op = OpId::new(span.id.peer, span.id.seq + off);
            if doc.says().get(op).is_some_and(|say| !say.on)
                && let Some(u) = doc.unit_of(op)
            {
                for d in seq.delete_ops_in(u.ids) {
                    if !out.contains(&d) {
                        out.push(d);
                    }
                }
            }
        }
    }
    out
}

/// Formatting ops written inside `unit_id`'s unit on `text_key`.
pub(crate) fn text_unit_mark_ops(doc: &SyncDoc, text_key: StateKey, unit_id: Id) -> Vec<IdSpan> {
    let Some(unit) = doc.unit_of(unit_id.into()) else {
        return Vec::new();
    };
    doc.read_text(text_key)
        .map_or_else(Vec::new, |seq| seq.mark_ops_in(unit.ids))
}

/// Adds a rewrite, its deletes, its `Beside` entries, and any active inner rewrites (P8) to `off`.
fn turn_off_rewrite(
    tx: &Transaction<'_>,
    r: &Rewrite,
    log_slot: nativeview_crdt::says::Slot,
    off_by_slot: &mut BTreeMap<nativeview_crdt::says::Slot, (Vec<IdSpan>, Vec<IdSpan>)>,
) {
    let mut stack = vec![r.id];
    let mut visited = HashSet::new();
    while let Some(rid) = stack.pop() {
        if !visited.insert(rid) {
            continue;
        }
        let Some(cur) = tx.structure.rewrites.iter().find(|x| x.id == rid) else {
            continue;
        };
        let entry = off_by_slot.entry(log_slot).or_default();
        for &eid in &cur.unit_entries {
            let span = IdSpan::new(eid.into(), 1);
            if !entry.0.contains(&span) {
                entry.0.push(span);
            }
        }
        for b in &cur.besides {
            let span = IdSpan::new(b.id.into(), 1);
            if !entry.0.contains(&span) {
                entry.0.push(span);
            }
        }
        for (text_raw, ops) in &cur.unit_deletes {
            let slot = tx.client.doc().slot_name(StateKey(*text_raw));
            let e = off_by_slot.entry(slot).or_default();
            for &op in ops {
                if !e.0.contains(&op) {
                    e.0.push(op);
                }
            }
        }
        let own_text = text_of_entry(tx.key, rid);
        let own_key = StateKey(own_text);
        let mark_ops = text_unit_mark_ops(tx.client.doc(), own_key, rid);
        if !mark_ops.is_empty() {
            let slot = tx.client.doc().slot_name(own_key);
            let e = off_by_slot.entry(slot).or_default();
            for op in mark_ops {
                if !e.0.contains(&op) {
                    e.0.push(op);
                }
            }
        }
        for inner in &tx.structure.rewrites {
            if inner.participates && inner.stretches.iter().all(|s| s.text == own_text) {
                stack.push(inner.id);
            }
        }
    }
}

/// Determines which stretches of `r` remain attached to stretch 0's block (P5).
pub(crate) fn attached_stretch_chars(
    tx: &Transaction<'_>,
    r: &Rewrite,
) -> BTreeMap<u64, (Vec<IdSpan>, bool)> {
    let mut out: BTreeMap<u64, (Vec<IdSpan>, bool)> = BTreeMap::new();
    let Some(first_stretch) = r.stretches.first() else {
        return out;
    };
    let home_of = |stretch: &Stretch| -> Option<usize> {
        let seg = match stretch.from {
            Edge::Segment(s) => s,
            _ => crate::log::SegmentId::start(stretch.text),
        };
        tx.structure.block_of(seg)
    };
    let first_home = home_of(first_stretch);
    let mut skipped_by_text: HashSet<u64> = HashSet::new();
    for (ix, (stretch, chars)) in r.stretches.iter().zip(&r.stretch_chars).enumerate() {
        let attached = ix == 0 || first_home.is_none() || home_of(stretch) == first_home;
        if attached {
            out.entry(stretch.text)
                .or_insert_with(|| (Vec::new(), false))
                .0
                .extend(chars.iter().copied());
        } else {
            skipped_by_text.insert(stretch.text);
        }
    }
    for (text_raw, (_, is_partial)) in &mut out {
        if skipped_by_text.contains(text_raw) {
            *is_partial = true;
        }
    }
    out
}

/// Collects every operation currently observed in `open` for `Choose::seen`.
fn collect_seen(
    tx: &Transaction<'_>,
    open: &OpenPassage,
    group_rewrites: &[Rewrite],
) -> Vec<Ids> {
    let doc = tx.client.doc();
    let mut spans: Vec<IdSpan> = Vec::new();
    let mut push = |span: IdSpan| {
        if spans.len() < MAX_SPANS && !spans.contains(&span) {
            spans.push(span);
        }
    };
    for r in group_rewrites {
        push(IdSpan::new(r.id.into(), 1));
        for &cid in &r.active_choices {
            push(IdSpan::new(cid.into(), 1));
        }
        for b in &r.besides {
            push(IdSpan::new(b.id.into(), 1));
        }
        let own_text = text_of_entry(tx.key, r.id);
        for inner in &tx.structure.rewrites {
            if inner.participates && inner.stretches.iter().all(|s| s.text == own_text) {
                push(IdSpan::new(inner.id.into(), 1));
            }
        }
        for (stretch, chars) in r.stretches.iter().zip(&r.stretch_chars) {
            if let Some(seq) = doc.read_text(StateKey(stretch.text)) {
                for d in seq.deletes_on(chars) {
                    push(d.ops);
                }
                if let (Some(a), Some(b)) = (
                    edge_anchor(&stretch.from, true),
                    edge_anchor(&stretch.to, false),
                ) {
                    for op in seq.local_mark_ops(&a, &b) {
                        push(IdSpan::new(op, 1));
                    }
                    for ch in seq.chars_between(&a, &b) {
                        push(ch);
                    }
                }
            }
        }
    }
    for v in &open.versions {
        for (_, vspans) in v.chars() {
            for &s in vspans {
                push(s);
            }
        }
    }
    for (seg, covers) in &tx.structure.covered {
        if covers.iter().any(|c| group_rewrites.iter().any(|r| r.id == *c))
            && let Some(sep) = seg.id.separator
            && seg.id.cut == 0
        {
            push(IdSpan::new(sep.into(), 1));
        }
    }
    joined(spans)
        .into_iter()
        .take(MAX_SPANS)
        .map(Ids::from)
        .collect()
}

pub(crate) fn edge_anchor(edge: &Edge, front: bool) -> Option<TextAnchor> {
    match edge {
        Edge::Char(id) => Some(if front {
            TextAnchor::after((*id).into())
        } else {
            TextAnchor::before((*id).into())
        }),
        Edge::Segment(seg) => match seg.separator {
            Some(sep) if seg.cut == 0 => Some(if front {
                TextAnchor::after(sep.into())
            } else {
                TextAnchor::before(sep.into())
            }),
            None if seg.cut == 0 => Some(TextAnchor::START),
            _ => None,
        },
        Edge::End => Some(TextAnchor::END),
    }
}
