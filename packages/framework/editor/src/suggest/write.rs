//! Writing proposed suggestion parts, accepting with `Keep::{New, Before, After}` + smart joint
//! (P17), and P18 superseded-kind handling.

use std::collections::BTreeMap;

use nativeview_crdt::says::About;
use nativeview_crdt::text::IdSpan;
use nativeview_sync::{StateKey, SyncDoc};

use crate::error::EditorError;
use crate::log::{BesideOrder, Behind, Change, Entry, Id, Place, SegmentId, text_of_entry};
use crate::replace::{
    DeleteStand, Rewrite, attached_stretch_chars, author_withdraw_deletes, text_unit_mark_ops,
    whole,
};
use crate::schema::Schema;
use crate::steps::{end_of, find, insert_raw, place_behind};
use crate::structure::{Block, Structure};
use crate::transaction::Transaction;

use super::{Edit, Keep, SuggestedEdit, SuggestedPart, SuggestionStatus};

pub(super) fn find_parts(
    tx: &Transaction<'_>,
    ids: &[Id],
) -> Result<Vec<SuggestedPart>, EditorError> {
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
        let found = tx
            .structure
            .suggestions
            .iter()
            .flat_map(|s| &s.parts)
            .find(|p| p.id == id)
            .cloned()
            .ok_or(EditorError::UnknownSuggestion)?;
        out.push(found);
    }
    Ok(out)
}

pub(super) fn check_edit(
    schema: &Schema,
    structure: &Structure,
    edit: &Edit,
) -> Result<(), EditorError> {
    let find_block = |id: SegmentId| -> Result<&Block, EditorError> {
        let ix = structure.block_of(id).ok_or(EditorError::UnknownBlock)?;
        Ok(&structure.blocks[ix])
    };
    match edit {
        Edit::Rewrite { passage, text } => {
            if passage.stretches.is_empty()
                || (passage.is_empty() && text.as_str().is_empty())
            {
                return Err(EditorError::NothingToInsert);
            }
            Ok(())
        }
        Edit::Insert { blocks, .. } if blocks.is_empty() => Err(EditorError::NothingToInsert),
        Edit::Insert { after, .. } => after.map_or(Ok(()), |id| find_block(id).map(drop)),
        Edit::Remove { block } => {
            let block = find_block(*block)?;
            if block.open.is_empty() {
                Ok(())
            } else {
                Err(EditorError::OpenPassage)
            }
        }
        Edit::SetKind { block, .. } => {
            let block = find_block(*block)?;
            if schema.content(&block.kind).is_none() {
                return Err(EditorError::Locked(block.kind.clone()));
            }
            Ok(())
        }
    }
}

/// Writes one suggested part inside an active `proposed_unit`, returning its first entry id.
pub(super) fn write_part(
    tx: &mut Transaction<'_>,
    edit: &Edit,
    group: Option<Id>,
) -> Result<Id, EditorError> {
    match edit {
        Edit::Rewrite { passage, text } => {
            let change = Change::Replace {
                stretches: passage.stretches.clone(),
                seen_marks: passage.seen_marks.clone(),
            };
            let entry = tx.push_grouped(change, group)?;
            for (stretch, chars) in passage.stretches.iter().zip(&passage.chars) {
                if !chars.is_empty() {
                    tx.delete(stretch.text, chars)?;
                }
            }
            text.write(tx, StateKey(text_of_entry(tx.key, entry)), 0)?;
            Ok(entry)
        }
        Edit::Insert { after, blocks } => {
            let mut place = after.map(|id| place_behind(tx, id)).transpose()?;
            let mut first = None;
            for (kind, text) in blocks {
                let entry = tx.push_grouped(
                    Change::New {
                        place,
                        kind: kind.clone(),
                    },
                    group,
                )?;
                first.get_or_insert(entry);
                let segment = SegmentId::start(text_of_entry(tx.key, entry));
                text.write(tx, segment.text_key(), 0)?;
                let len = text.as_str().len();
                place = Some(Place {
                    slot: entry,
                    behind: end_of(tx.client.doc(), segment, &(0..len)),
                });
            }
            first.ok_or(EditorError::NothingToInsert)
        }
        Edit::Remove { block } => {
            let block = tx.structure.blocks[find(tx, *block)?].clone();
            let passage = whole(tx.client.doc(), &block)?;
            let change = Change::Replace {
                stretches: passage.stretches.clone(),
                seen_marks: passage.seen_marks.clone(),
            };
            let entry = tx.push_grouped(change, group)?;
            for (stretch, chars) in passage.stretches.iter().zip(&passage.chars) {
                if !chars.is_empty() {
                    tx.delete(stretch.text, chars)?;
                }
            }
            let last = passage.stretches.len() as u32;
            let behind = passage.stretches.last().map(|stretch| SegmentId {
                separator: Some(entry),
                cut: 2 * last,
                ..SegmentId::start(stretch.text)
            });
            let hide = Change::Hide {
                segment: block.id,
                through: Behind {
                    segment: behind.unwrap_or(block.id),
                    char: None,
                },
            };
            tx.push_grouped(hide, group)?;
            Ok(entry)
        }
        Edit::SetKind { block, kind } => {
            let b = &tx.structure.blocks[find(tx, *block)?];
            let segment = b.id;
            let was = Some(b.kind.clone());
            Ok(tx.push_grouped(
                Change::Kind {
                    segment,
                    kind: kind.clone(),
                    was,
                },
                group,
            )?)
        }
    }
}

pub(super) fn accept_part(
    tx: &mut Transaction<'_>,
    part: &SuggestedPart,
    keep: Keep,
) -> Result<(), EditorError> {
    let log_slot = tx.client.doc().slot_name(tx.key);
    match &part.edit {
        SuggestedEdit::Rewrite { text: new_key, .. } => {
            let Some(rw) = tx
                .structure
                .rewrites
                .iter()
                .find(|r| r.id == part.id)
                .cloned()
            else {
                return Err(EditorError::UnknownSuggestion);
            };
            let beside_order = match keep {
                Keep::New => None,
                Keep::Before => Some(BesideOrder::Before),
                Keep::After => Some(BesideOrder::After),
            };
            if let Some(order) = beside_order {
                let mut on_about = vec![About {
                    slot: log_slot,
                    ops: vec![IdSpan::new(rw.id.into(), 1)],
                    chars: Vec::new(),
                }];
                let mark_ops = text_unit_mark_ops(tx.client.doc(), *new_key, rw.id);
                if !mark_ops.is_empty() {
                    on_about.push(About {
                        slot: tx.client.doc().slot_name(*new_key),
                        ops: mark_ops,
                        chars: Vec::new(),
                    });
                }
                tx.say(true, on_about)?;
                let mut off_about: Vec<About> = Vec::new();
                for (text_raw, ops) in &rw.unit_deletes {
                    off_about.push(About {
                        slot: tx.client.doc().slot_name(StateKey(*text_raw)),
                        ops: ops.clone(),
                        chars: Vec::new(),
                    });
                }
                if !rw.undo_deletes.is_empty() {
                    off_about.push(About {
                        slot: tx.client.doc().slot_name(*new_key),
                        ops: rw.undo_deletes.clone(),
                        chars: Vec::new(),
                    });
                }
                if !off_about.is_empty() {
                    tx.say(false, off_about)?;
                }
                let old_text = passage_text_of(tx.client.doc(), &rw);
                let new_text = tx
                    .client
                    .doc()
                    .read_text(*new_key)
                    .map_or("", |t| t.as_str())
                    .to_owned();
                let beside_id = tx.push(Change::Beside {
                    entry: rw.id,
                    order,
                })?;
                let joint = smart_joint(&old_text, &new_text, order);
                if !joint.is_empty() {
                    insert_raw(tx, StateKey(text_of_entry(tx.key, beside_id)), 0, joint)?;
                }
            } else {
                if part.status == SuggestionStatus::Accepted
                    && rw.besides.is_empty()
                    && rw.delete_stand == DeleteStand::On
                {
                    return Ok(());
                }
                let about = rewrite_on_about(tx, &rw);
                tx.say(true, about)?;
                let mut off_about: Vec<About> = Vec::new();
                if !rw.besides.is_empty() {
                    off_about.push(About {
                        slot: log_slot,
                        ops: rw
                            .besides
                            .iter()
                            .map(|b| IdSpan::new(b.id.into(), 1))
                            .collect(),
                        chars: Vec::new(),
                    });
                }
                if !rw.undo_deletes.is_empty() {
                    off_about.push(About {
                        slot: tx.client.doc().slot_name(*new_key),
                        ops: rw.undo_deletes.clone(),
                        chars: Vec::new(),
                    });
                }
                if !off_about.is_empty() {
                    tx.say(false, off_about)?;
                }
            }
        }
        SuggestedEdit::Remove { .. } => {
            if part.status == SuggestionStatus::Accepted {
                return Ok(());
            }
            if let Some(rw) = tx
                .structure
                .rewrites
                .iter()
                .find(|r| r.id == part.id)
                .cloned()
            {
                let about = rewrite_on_about(tx, &rw);
                tx.say(true, about)?;
            } else {
                tx.say(true, part_about(tx, part))?;
            }
        }
        SuggestedEdit::Insert { .. } => {
            if part.status == SuggestionStatus::Accepted {
                return Ok(());
            }
            let entry_id = part.entries.last().copied().unwrap_or(part.id);
            let mut off_about = Vec::new();
            for text_key in proposal_texts(part) {
                let ops = author_withdraw_deletes(tx.client.doc(), log_slot, entry_id, text_key);
                if !ops.is_empty() {
                    off_about.push(About {
                        slot: tx.client.doc().slot_name(text_key),
                        ops,
                        chars: Vec::new(),
                    });
                }
            }
            let about = part_about(tx, part);
            tx.say(true, about)?;
            if !off_about.is_empty() {
                tx.say(false, off_about)?;
            }
        }
        SuggestedEdit::SetKind { block, .. } => {
            if part.status == SuggestionStatus::Accepted {
                return Ok(());
            }
            let later_kinds = later_active_kinds(tx.client.doc(), tx.key, part.id, *block);
            if !later_kinds.is_empty() {
                tx.say(
                    false,
                    vec![About {
                        slot: log_slot,
                        ops: later_kinds,
                        chars: Vec::new(),
                    }],
                )?;
            }
            tx.say(true, part_about(tx, part))?;
        }
    }
    Ok(())
}

fn rewrite_on_about(tx: &Transaction<'_>, rw: &Rewrite) -> Vec<About> {
    let mut by_slot: BTreeMap<nativeview_crdt::says::Slot, (Vec<IdSpan>, Vec<IdSpan>)> =
        BTreeMap::new();
    let log_slot = tx.client.doc().slot_name(tx.key);
    for &eid in &rw.unit_entries {
        by_slot
            .entry(log_slot)
            .or_default()
            .0
            .push(IdSpan::new(eid.into(), 1));
    }
    let own_key = StateKey(text_of_entry(tx.key, rw.id));
    let mark_ops = text_unit_mark_ops(tx.client.doc(), own_key, rw.id);
    if !mark_ops.is_empty() {
        let slot = tx.client.doc().slot_name(own_key);
        by_slot.entry(slot).or_default().0.extend(mark_ops);
    }
    let attached = attached_stretch_chars(tx, rw);
    for (text_raw, ops) in &rw.unit_deletes {
        if let Some((chars_limit, is_partial)) = attached.get(text_raw) {
            let slot = tx.client.doc().slot_name(StateKey(*text_raw));
            let entry = by_slot.entry(slot).or_default();
            entry.0.extend(ops.iter().copied());
            if *is_partial {
                entry.1.extend(chars_limit.iter().copied());
            }
        }
    }
    by_slot
        .into_iter()
        .filter(|(_, (ops, _))| !ops.is_empty())
        .map(|(slot, (ops, chars))| About { slot, ops, chars })
        .collect()
}

pub(super) fn part_about(tx: &Transaction<'_>, part: &SuggestedPart) -> Vec<About> {
    let mut by_slot: BTreeMap<nativeview_crdt::says::Slot, Vec<IdSpan>> = BTreeMap::new();
    let log_slot = tx.client.doc().slot_name(tx.key);
    for &eid in &part.entries {
        by_slot
            .entry(log_slot)
            .or_default()
            .push(IdSpan::new(eid.into(), 1));
    }
    if let Some(rw) = tx.structure.rewrites.iter().find(|r| r.id == part.id) {
        for (text_raw, ops) in &rw.unit_deletes {
            by_slot
                .entry(tx.client.doc().slot_name(StateKey(*text_raw)))
                .or_default()
                .extend(ops.iter().copied());
        }
    }
    for text_key in proposal_texts(part) {
        let mark_ops = text_unit_mark_ops(tx.client.doc(), text_key, part.id);
        if !mark_ops.is_empty() {
            by_slot
                .entry(tx.client.doc().slot_name(text_key))
                .or_default()
                .extend(mark_ops);
        }
    }
    by_slot
        .into_iter()
        .filter(|(_, ops)| !ops.is_empty())
        .map(|(slot, ops)| About {
            slot,
            ops,
            chars: Vec::new(),
        })
        .collect()
}

pub(super) fn proposal_texts(part: &SuggestedPart) -> Vec<StateKey> {
    match &part.edit {
        SuggestedEdit::Rewrite { text, .. } => vec![*text],
        SuggestedEdit::Insert { blocks } => blocks.iter().map(|(_, k)| *k).collect(),
        SuggestedEdit::Remove { .. } | SuggestedEdit::SetKind { .. } => Vec::new(),
    }
}

fn later_active_kinds(
    doc: &SyncDoc,
    key: StateKey,
    part_id: Id,
    segment: SegmentId,
) -> Vec<IdSpan> {
    let Some(rga) = doc.read_rga(key) else {
        return Vec::new();
    };
    let mut seen_part = false;
    let mut out = Vec::new();
    for node in rga.iter_visible() {
        let id: Id = node.id.into();
        if id == part_id {
            seen_part = true;
            continue;
        }
        if !seen_part || !doc.is_on(key, node.id) {
            continue;
        }
        if let Some(Entry {
            change: Change::Kind { segment: s, .. },
            ..
        }) = Entry::from_value(&node.value)
            && s == segment
        {
            out.push(IdSpan::new(node.id, 1));
        }
    }
    out
}

fn passage_text_of(doc: &SyncDoc, rw: &Rewrite) -> String {
    let mut out = String::new();
    for (stretch, chars) in rw.stretches.iter().zip(&rw.stretch_chars) {
        if let Some(seq) = doc.read_text(StateKey(stretch.text)) {
            out.push_str(&seq.text_of(chars));
        }
    }
    out
}

/// Smart separator for [`Keep::Before`] / [`Keep::After`] (P17).
fn smart_joint(old_text: &str, new_text: &str, order: BesideOrder) -> &'static str {
    let (left, right) = match order {
        BesideOrder::Before => (new_text, old_text),
        BesideOrder::After => (old_text, new_text),
    };
    let (Some(l), Some(r)) = (left.chars().next_back(), right.chars().next()) else {
        return "";
    };
    if l.is_whitespace() || r.is_whitespace() {
        return "";
    }
    let opens_left = match l {
        '“' => !left.contains('„'),
        '‘' => !left.contains('‚'),
        '(' | '[' | '{' | '„' | '«' | '‹' | '‚' | '「' | '『' | '（' | '［' | '｛' => true,
        _ => false,
    };
    let attaches_right = match r {
        '“' => left.contains('„'),
        '‘' => left.contains('‚'),
        '.' | ','
            | ';'
            | ':'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '»'
            | '›'
            | '”'
            | '’'
            | '…'
            | '%'
            | '‰'
            | '」'
            | '』'
            | '）'
            | '］'
            | '｝' => true,
        _ => false,
    };
    if opens_left || attaches_right {
        ""
    } else {
        " "
    }
}
