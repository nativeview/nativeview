//! Reading suggestions and evaluating per-part states (`Same | Changed`) using unified
//! `TextSeq::passage_state` plus P1/P5/P18 rules.

use nativeview_crdt::says::Stand;
use nativeview_crdt::text::PassageState;
use nativeview_sync::{StateKey, SyncDoc};

use crate::log::{Change, Edge, Id, Logged, Place, SegmentId, text_of_entry};
use crate::replace::{Rewrite, edge_anchor, joined};
use crate::structure::{Block, Structure};
use crate::{FastMap, OneOrMore, fast_map_with_capacity, has_separator};

use super::{SuggestedEdit, SuggestedPart, Suggestion, SuggestionStatus};

/// Index from text key to `(suggestion_ix, part_ix)` pairs touching that text.
pub(crate) type SuggestionTextIndex = FastMap<u64, OneOrMore<(usize, usize)>>;

/// Reads all suggestions from `logged` (proposed units only), computing per-part `status` and
/// `state` (`Same | Changed`) for every kind of part (`Rewrite`, `Insert`, `Remove`, `SetKind`),
/// along with a `text_raw -> [(suggestion_ix, part_ix)]` index for O(1) incremental refresh.
pub(crate) fn read_suggestions(
    doc: &SyncDoc,
    key: StateKey,
    logged: &[Logged],
    rewrites: &[Rewrite],
    blocks: &[Block],
    homes: &FastMap<SegmentId, usize>,
    slot_owner: &FastMap<Id, SegmentId>,
) -> (Vec<Suggestion>, SuggestionTextIndex) {
    let mut suggestions: Vec<Suggestion> = Vec::new();
    let mut suggestions_by_text: FastMap<u64, OneOrMore<(usize, usize)>> = FastMap::default();
    let mut sug_index: FastMap<Id, usize> = FastMap::default();
    let mut part_index: FastMap<Id, (usize, usize)> = FastMap::default();
    let mut pending_puts: FastMap<Id, Vec<Id>> = FastMap::default();
    let mut rewrite_by_id: FastMap<Id, &Rewrite> = fast_map_with_capacity(rewrites.len());
    let mut participating_by_text: FastMap<u64, OneOrMore<usize>> = FastMap::default();
    for (rix, rw) in rewrites.iter().enumerate() {
        rewrite_by_id.insert(rw.id, rw);
        if !rw.participates {
            continue;
        }
        for s in &rw.stretches {
            participating_by_text
                .entry(s.text)
                .and_modify(|list| list.push_dedup(rix))
                .or_insert_with(|| OneOrMore::new(rix));
        }
    }
    let log_slot = doc.slot_name(key);

    for item in logged {
        if !item.proposed {
            continue;
        }
        let id = item.order.1;
        let part_id = item.part_id();
        let sug_id = item.entry.group.unwrap_or(part_id);
        let text = StateKey(if item.text_raw != 0 {
            item.text_raw
        } else {
            text_of_entry(key, id)
        });

        // Append to existing part if another entry in the same proposed unit was already seen.
        if let Some(&(six, pix)) = part_index.get(&part_id) {
            let part = &mut suggestions[six].parts[pix];
            part.entries.push(id);
            match (&mut part.edit, &item.entry.change) {
                (SuggestedEdit::Insert { blocks }, Change::New { kind, .. }) => {
                    blocks.push((kind.clone(), text));
                    if part.status == SuggestionStatus::Withdrawn
                        && doc.read_text(text).is_some_and(|t| !t.as_str().is_empty())
                    {
                        part.status = SuggestionStatus::Declined;
                    }
                }
                (edit, Change::Hide { segment, .. }) => {
                    *edit = SuggestedEdit::Remove { block: *segment };
                    // Re-check Remove block existence for state.
                    if !homes.contains_key(segment) {
                        part.state = PassageState::Changed;
                    }
                }
                _ => {}
            }
            continue;
        }

        if matches!(item.entry.change, Change::Put { .. }) {
            pending_puts.entry(part_id).or_default().push(id);
            continue;
        }

        let status = part_status(doc, key, log_slot, item, &item.entry.change);
        let (edit, state) = match &item.entry.change {
            Change::New { place, kind } => {
                let state = insert_state(*place, homes, slot_owner);
                (
                    SuggestedEdit::Insert {
                        blocks: vec![(kind.clone(), text)],
                    },
                    state,
                )
            }
            Change::Kind { segment, kind, was } => {
                let state = kind_state(*segment, was.as_deref(), status, blocks, homes);
                (
                    SuggestedEdit::SetKind {
                        block: *segment,
                        kind: kind.clone(),
                    },
                    state,
                )
            }
            Change::Replace { .. } => {
                let own = rewrite_by_id.get(&id).copied();
                let state = own.map_or(PassageState::Changed, |rw| {
                    rewrite_part_state(doc, rw, rewrites, &participating_by_text, homes)
                });
                let block = own
                    .and_then(|rw| rewrite_block(rw, homes))
                    .and_then(|bix| blocks.get(bix).map(|b| b.id));
                (SuggestedEdit::Rewrite { block, text }, state)
            }
            _ => continue,
        };

        let six = *sug_index.entry(sug_id).or_insert_with(|| {
            suggestions.push(Suggestion {
                id: sug_id,
                parts: Vec::new(),
            });
            suggestions.len() - 1
        });
        let mut entries = pending_puts.remove(&part_id).unwrap_or_default();
        entries.push(id);
        let pix = suggestions[six].parts.len();
        suggestions[six].parts.push(SuggestedPart {
            id: part_id,
            edit,
            status,
            state,
            entries,
        });
        part_index.insert(part_id, (six, pix));
        if let Some(rw) = rewrite_by_id.get(&part_id) {
            for st in &rw.stretches {
                suggestions_by_text
                    .entry(st.text)
                    .and_modify(|list| list.push_dedup((six, pix)))
                    .or_insert_with(|| OneOrMore::new((six, pix)));
            }
        }
    }

    (suggestions, suggestions_by_text)
}

/// Incrementally refreshes `SuggestedPart::state` for open rewrite/remove suggestions touching
/// `text_raw` when typing occurs in that text (O(suggestions on that text)).
pub(crate) fn refresh_suggestion_states_for_text(
    doc: &SyncDoc,
    structure: &mut Structure,
    text_raw: u64,
) {
    let Some(targets) = structure.suggestions_by_text.get(&text_raw) else {
        return;
    };
    let mut touched_texts = crate::FastSet::default();
    touched_texts.insert(text_raw);
    for (six, pix) in targets.iter() {
        if let Some(part) = structure
            .suggestions
            .get(six)
            .and_then(|s| s.parts.get(pix))
            && let Some(rw) = structure.rewrites.iter().find(|r| r.id == part.id)
        {
            for st in &rw.stretches {
                touched_texts.insert(st.text);
            }
        }
    }
    let mut participating_by_text: FastMap<u64, OneOrMore<usize>> = FastMap::default();
    for (rix, rw) in structure.rewrites.iter().enumerate() {
        if !rw.participates {
            continue;
        }
        for s in &rw.stretches {
            if touched_texts.contains(&s.text) {
                participating_by_text
                    .entry(s.text)
                    .and_modify(|list| list.push_dedup(rix))
                    .or_insert_with(|| OneOrMore::new(rix));
            }
        }
    }
    for (six, pix) in targets.iter() {
        let Some(part) = structure
            .suggestions
            .get_mut(six)
            .and_then(|s| s.parts.get_mut(pix))
        else {
            continue;
        };
        if !matches!(
            part.edit,
            SuggestedEdit::Rewrite { .. } | SuggestedEdit::Remove { .. }
        ) {
            continue;
        }
        let Some(rw) = structure.rewrites.iter().find(|r| r.id == part.id) else {
            continue;
        };
        part.state = rewrite_part_state(
            doc,
            rw,
            &structure.rewrites,
            &participating_by_text,
            &structure.homes,
        );
        if let SuggestedEdit::Remove { block } = part.edit
            && !structure.homes.contains_key(&block)
        {
            part.state = PassageState::Changed;
        }
    }
}

fn part_status(
    doc: &SyncDoc,
    key: StateKey,
    log_slot: nativeview_crdt::says::Slot,
    item: &Logged,
    change: &Change,
) -> SuggestionStatus {
    match item.stand {
        Stand::On => SuggestionStatus::Accepted,
        Stand::Contested => SuggestionStatus::Contested,
        Stand::Unsaid => SuggestionStatus::Open,
        Stand::Off => {
            let id = item.order.1;
            let has_author_off = doc
                .says()
                .standing(log_slot, id.into())
                .any(|s| !s.on && s.op.peer.0 == id.peer);
            match change {
                Change::Replace { .. } | Change::New { .. } => {
                    let prop_key = StateKey(text_of_entry(key, id));
                    let prop_empty = doc
                        .read_text(prop_key)
                        .is_none_or(|t| t.as_str().is_empty());
                    if has_author_off && prop_empty {
                        SuggestionStatus::Withdrawn
                    } else {
                        SuggestionStatus::Declined
                    }
                }
                Change::Kind { .. } | Change::Hide { .. } => {
                    if has_author_off {
                        SuggestionStatus::Withdrawn
                    } else {
                        SuggestionStatus::Declined
                    }
                }
                _ => SuggestionStatus::Declined,
            }
        }
    }
}

/// P18: `Edit::Insert` is `Changed` when the block it should follow has been removed.
fn insert_state(
    place: Option<Place>,
    homes: &FastMap<SegmentId, usize>,
    slot_owner: &FastMap<Id, SegmentId>,
) -> PassageState {
    let Some(place) = place else {
        return PassageState::Same;
    };
    let Some(&owner_seg) = slot_owner.get(&place.slot) else {
        return PassageState::Changed;
    };
    if homes.contains_key(&owner_seg) {
        PassageState::Same
    } else {
        PassageState::Changed
    }
}

/// P18: `Edit::SetKind` is `Changed` when the block is gone or its kind differs from `was`.
fn kind_state(
    segment: SegmentId,
    was: Option<&str>,
    status: SuggestionStatus,
    blocks: &[Block],
    homes: &FastMap<SegmentId, usize>,
) -> PassageState {
    let Some(&bix) = homes.get(&segment) else {
        return PassageState::Changed;
    };
    let Some(block) = blocks.get(bix) else {
        return PassageState::Changed;
    };
    if block.id != segment {
        return PassageState::Changed;
    }
    if matches!(status, SuggestionStatus::Open | SuggestionStatus::Contested)
        && let Some(expected) = was
        && block.kind != expected
    {
        return PassageState::Changed;
    }
    PassageState::Same
}

/// Unified passage state for a rewrite/remove suggestion using `TextSeq::passage_between`,
/// plus P1 active-rewrite overlap and P5 cross-block split checks.
fn rewrite_part_state(
    doc: &SyncDoc,
    rw: &Rewrite,
    all_rewrites: &[Rewrite],
    participating_by_text: &FastMap<u64, OneOrMore<usize>>,
    homes: &FastMap<SegmentId, usize>,
) -> PassageState {
    let mut first_home: Option<usize> = None;
    for (stretch, named_chars) in rw.stretches.iter().zip(&rw.stretch_chars) {
        let Some(seq) = doc.read_text(StateKey(stretch.text)) else {
            return PassageState::Changed;
        };
        let (Some(start), Some(end)) = (
            edge_anchor(&stretch.from, true),
            edge_anchor(&stretch.to, false),
        ) else {
            return PassageState::Changed;
        };
        // P5: all stretches must still lie in the same block.
        let home = stretch_home(stretch, homes);
        match (first_home, home) {
            (_, None) => return PassageState::Changed,
            (None, Some(h)) => first_home = Some(h),
            (Some(a), Some(b)) if a != b => return PassageState::Changed,
            _ => {}
        }
        // Check visible characters via `TextSeq::passage_between` (outer-edge anchors).
        let Some(now) = seq.passage_between(start, end) else {
            return PassageState::Changed;
        };
        let chars_match = if named_chars.len() <= 1 {
            now.chars == *named_chars
        } else {
            now.chars == joined(named_chars.iter().copied())
        };
        if !chars_match {
            return PassageState::Changed;
        }
        // Check for unjoined separator inside the stretch.
        if has_separator(seq.as_str())
            && let Some(range) = seq.resolve_range(&start, &end)
            && has_separator(&seq.as_str()[range])
        {
            return PassageState::Changed;
        }
        // Check local (non-crossing) formatting / comment changes.
        if !rw.seen_marks.is_empty() || seq.marks().next().is_some() {
            let mut local: Vec<Id> = seq
                .local_mark_ops(&start, &end)
                .into_iter()
                .map(Id::from)
                .collect();
            local.sort_unstable();
            local.dedup();
            if local != rw.seen_marks {
                return PassageState::Changed;
            }
        }
        // P1: check whether any participating rewrite overlaps or meets this stretch's place.
        if let Some(others) = participating_by_text.get(&stretch.text)
            && let (Some(ps), Some(pe)) = (seq.anchor_position(&start), seq.anchor_position(&end))
        {
            for other_ix in others.iter() {
                let other = &all_rewrites[other_ix];
                if other.id == rw.id {
                    continue;
                }
                for (os, ochars) in other.stretches.iter().zip(&other.stretch_chars) {
                    if os.text != stretch.text {
                        continue;
                    }
                    let (Some(oa), Some(ob)) =
                        (edge_anchor(&os.from, true), edge_anchor(&os.to, false))
                    else {
                        continue;
                    };
                    let (Some(ops), Some(ope)) =
                        (seq.anchor_position(&oa), seq.anchor_position(&ob))
                    else {
                        continue;
                    };
                    let overlaps = if rw.is_insert() || other.is_insert() {
                        ops <= pe && ps <= ope
                    } else {
                        ops < pe && ps < ope && crate::replace::spans_intersect(named_chars, ochars)
                    };
                    if overlaps {
                        return PassageState::Changed;
                    }
                }
            }
        }
    }
    PassageState::Same
}

fn rewrite_block(rw: &Rewrite, homes: &FastMap<SegmentId, usize>) -> Option<usize> {
    let first = rw.stretches.first()?;
    stretch_home(first, homes)
}

fn stretch_home(stretch: &crate::log::Stretch, homes: &FastMap<SegmentId, usize>) -> Option<usize> {
    let seg = match stretch.from {
        Edge::Segment(s) => s,
        _ => SegmentId::start(stretch.text),
    };
    homes.get(&seg).copied()
}
