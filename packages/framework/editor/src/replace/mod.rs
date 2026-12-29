//! Replaced passages: statement-based rewrite state, choices, and `Beside` tracking.

mod choose;
mod ops;
mod version;

use nativeview_crdt::says::Stand;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{IdSet, OpId, PeerId};
use nativeview_sync::{StateKey, SyncDoc};

use crate::SEPARATOR;
use crate::log::{
    BesideOrder, Change, Id, Logged, Stretch, has_words_of_others,
};
use crate::{FastMap, FastSet, fast_map_with_capacity};

pub(crate) use choose::{
    attached_stretch_chars, author_withdraw_deletes, edge_anchor, text_unit_mark_ops,
};
pub use ops::Passage;
pub(crate) use ops::whole;
use ops::resolve_unit_deletes;
pub use version::{OpenPassage, Version};
pub(crate) use version::{VersionPart, joined, push_unique_peer, spans_intersect, without};

/// An active `Change::Beside` entry targeting a rewrite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BesideEntry {
    pub(crate) id: Id,
    pub(crate) order: BesideOrder,
    pub(crate) author: PeerId,
}

/// Effective state of a rewrite's delete operations on its passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeleteStand {
    /// Deletes are in effect (normal `Keep::New`).
    On,
    /// Deletes are off (e.g. `Keep::Before`/`After` or unaccepted/undone).
    Off,
    /// Deletes are contested (e.g. concurrent `Keep::New` vs `Keep::After`, or concurrent choices).
    Contested,
}

/// A `Change::Replace` entry resolved against current statements, choices, and `Beside` entries.
#[derive(Debug, Clone)]
pub(crate) struct Rewrite {
    pub(crate) id: Id,
    /// Precomputed [`crate::log::text_of_entry`] for `id`.
    pub(crate) own_text: u64,
    pub(crate) unit_entries: Vec<Id>,
    pub(crate) stretches: Vec<Stretch>,
    /// Named characters per stretch (from `TextSeq::deleted_by(unit_ids)`).
    pub(crate) stretch_chars: Vec<Vec<IdSpan>>,
    /// Delete op ids in `unit_ids`, grouped by text key.
    pub(crate) unit_deletes: Vec<(u64, Vec<IdSpan>)>,
    /// Active local formatting ops in the passage when read.
    pub(crate) seen_marks: Vec<Id>,
    pub(crate) proposed: bool,
    pub(crate) stand: Stand,
    /// Active `Change::Beside` entries targeting this rewrite, in log order.
    pub(crate) besides: Vec<BesideEntry>,
    pub(crate) delete_stand: DeleteStand,
    /// Peers with a standing `Say(On)` on this rewrite (accept / choose).
    pub(crate) chosen_by: Vec<PeerId>,
    /// Peers with a standing `Say(On)` specifically on the delete ops.
    pub(crate) delete_on_by: Vec<PeerId>,
    /// Peers who declined/withdrew this rewrite without choosing another rewrite.
    pub(crate) declined_by: Vec<PeerId>,
    /// Peers of active `Change::Choose { version: None }` entries naming this place/rewrite.
    pub(crate) chosen_none_by: Vec<PeerId>,
    /// Operations covered by active `Change::Choose { version: Some(id) }` entries.
    pub(crate) choice_seen: IdSet,
    /// Operations covered by active `Change::Choose { version: None }` entries.
    pub(crate) none_seen: IdSet,
    /// Active `Choose` entry ids associated with this place/rewrite.
    pub(crate) active_choices: Vec<Id>,
    /// Delete ops on `text_of_entry(key, id)` emitted by the author's undo/withdraw unit.
    pub(crate) undo_deletes: Vec<IdSpan>,
    /// `true` when `!entry_on && stand != Contested`, yet foreign edits/inner rewrites keep it open.
    pub(crate) is_left: bool,
    /// `true` when this rewrite participates in `Parts` (`entry_on || stand == Contested || is_left`).
    pub(crate) participates: bool,
}

impl Rewrite {
    #[inline]
    pub(crate) const fn entry_on(&self) -> bool {
        self.stand.is_on_when(self.proposed)
    }

    #[inline]
    pub(crate) fn is_insert(&self) -> bool {
        self.stretch_chars.iter().all(Vec::is_empty)
    }

    pub(crate) fn settled_beside(&self) -> Option<BesideEntry> {
        let first = *self.besides.first()?;
        if !self.entry_on()
            || self.stand == Stand::Contested
            || !self.declined_by.is_empty()
            || !self.chosen_none_by.is_empty()
            || self.delete_stand != DeleteStand::Off
        {
            return None;
        }
        self.besides
            .iter()
            .all(|b| b.order == first.order)
            .then_some(first)
    }

    pub(crate) fn contested_beside(&self) -> bool {
        if !self.participates || self.besides.is_empty() {
            return false;
        }
        let first_order = self.besides[0].order;
        self.stand == Stand::Contested
            || !self.declined_by.is_empty()
            || !self.chosen_none_by.is_empty()
            || self.delete_stand != DeleteStand::Off
            || self.besides.iter().any(|b| b.order != first_order)
    }

    pub(crate) fn all_chars(&self) -> Vec<IdSpan> {
        joined(self.stretch_chars.iter().flatten().copied())
    }

    pub(crate) fn all_delete_ops(&self) -> Vec<IdSpan> {
        self.unit_deletes
            .iter()
            .flat_map(|(_, ops)| ops.iter().copied())
            .collect()
    }

    pub(crate) fn same_passage(&self, other: &Self) -> bool {
        self.stretches.len() == other.stretches.len()
            && self
                .stretches
                .iter()
                .zip(&other.stretches)
                .all(|(a, b)| a.text == b.text)
            && self.stretch_chars == other.stretch_chars
    }
}

/// Active `Change::Choose` entry: `(entry_id, author, place, version, seen)`.
pub(crate) type ActiveChoice = (Id, PeerId, Id, Option<Id>, Vec<IdSpan>);

/// Active `Change::Choose` index for fast lookup by place / version / seen rewrite.
#[derive(Default)]
pub(crate) struct ChoiceIndex {
    pub(crate) active: Vec<ActiveChoice>,
    pub(crate) choose_some_units: FastSet<OpId>,
}

impl ChoiceIndex {
    pub(crate) fn read(logged: &[Logged]) -> Self {
        let mut out = Self::default();
        for item in logged {
            if !item.is_on() {
                continue;
            }
            if let Change::Choose {
                place,
                version,
                seen,
            } = &item.entry.change
            {
                let id = item.order.1;
                let spans: Vec<IdSpan> = seen.iter().map(|&s| s.into()).collect();
                if version.is_some() {
                    out.choose_some_units.insert(item.unit_ids.id);
                }
                out.active.push((id, PeerId(id.peer), *place, *version, spans));
            }
        }
        out
    }

    pub(crate) fn is_choose_some_say(&self, doc: &SyncDoc, say_op: OpId) -> bool {
        doc.unit_of(say_op)
            .is_some_and(|u| self.choose_some_units.contains(&u.ids.id))
    }

    pub(crate) fn none_seen_for(&self, id: Id) -> IdSet {
        let mut set = IdSet::default();
        for (_, _, place, version, spans) in &self.active {
            if *place == id && version.is_none() {
                for &s in spans {
                    set.insert(s);
                }
            }
        }
        set
    }
}

/// Proposed `Change::New` blocks that stay open (`true` = open `{text | }` at slot; `false` =
/// chosen None after others wrote in it, keeping its slot for followers).
pub(crate) fn open_new_blocks(
    doc: &SyncDoc,
    key: StateKey,
    logged: &[Logged],
    choices: &ChoiceIndex,
) -> FastMap<Id, bool> {
    let mut out = FastMap::default();
    for item in logged {
        if !item.proposed || item.is_on() || !matches!(item.entry.change, Change::New { .. }) {
            continue;
        }
        let id = item.order.1;
        let text_key = StateKey(item.text_raw);
        let none_seen = choices.none_seen_for(id);
        let has_unseen_foreign = doc.read_text(text_key).is_some_and(|t| {
            t.visible_spans()
                .filter(|s| s.id.peer.0 != id.peer)
                .any(|s| !none_seen.outside(s).is_empty())
        });
        if item.stand == Stand::Contested || has_unseen_foreign {
            out.insert(id, true);
        } else if !none_seen.is_empty() || has_words_of_others(doc, key, id) {
            out.insert(id, false);
        }
    }
    out
}

/// Reads all `Change::Replace` entries and resolves statements, choices, `Beside`, and P8 nesting.
pub(crate) fn read_rewrites(
    doc: &SyncDoc,
    key: StateKey,
    logged: &[Logged],
    choices: &ChoiceIndex,
) -> Vec<Rewrite> {
    let mut hide_by_unit: FastMap<OpId, Vec<Id>> = FastMap::default();
    let mut besides_by_target: FastMap<Id, Vec<BesideEntry>> = FastMap::default();
    for item in logged {
        if matches!(item.entry.change, Change::Hide { .. }) {
            hide_by_unit
                .entry(item.unit_ids.id)
                .or_default()
                .push(item.order.1);
        } else if item.is_on()
            && let Change::Beside { entry, order } = item.entry.change
        {
            besides_by_target.entry(entry).or_default().push(BesideEntry {
                id: item.order.1,
                order,
                author: PeerId(item.order.1.peer),
            });
        }
    }

    let slot_log = doc.slot_name(key);
    let mut out: Vec<Rewrite> = Vec::new();
    let mut stretches_by_id: Option<FastMap<Id, &[Stretch]>> = None;
    for item in logged {
        let Change::Replace {
            stretches,
            seen_marks,
        } = &item.entry.change
        else {
            continue;
        };
        if stretches.is_empty() {
            continue;
        }
        let id = item.order.1;
        if stretches.len() > 1 {
            let map = stretches_by_id.get_or_insert_with(|| {
                let mut m = fast_map_with_capacity(out.len() + 1);
                for prev in logged {
                    if let Change::Replace {
                        stretches: prev_s, ..
                    } = &prev.entry.change
                    {
                        m.insert(prev.order.1, prev_s.as_slice());
                    }
                }
                m
            });
            map.insert(id, stretches.as_slice());
        } else if let Some(map) = stretches_by_id.as_mut() {
            map.insert(id, stretches.as_slice());
        }
        let op_id: OpId = id.into();
        let unit_ids = item.unit_ids;
        let besides = besides_by_target.remove(&id).unwrap_or_default();
        let entry_on = item.is_on();
        let contested = item.stand == Stand::Contested;
        let own_text = item.text_raw;
        let own_text_key = StateKey(own_text);

        let (mut chosen_by, declined_by, undo_deletes) =
            collect_standing_says(doc, slot_log, id, own_text_key, choices);

        let mut choice_seen = IdSet::default();
        let mut none_seen = IdSet::default();
        let mut chosen_none_by: Vec<PeerId> = Vec::new();
        let mut active_choices: Vec<Id> = Vec::new();
        for &(cid, author, place, version, ref spans) in &choices.active {
            let mentions = place == id
                || version == Some(id)
                || besides.iter().any(|b| version == Some(b.id))
                || spans.iter().any(|s| s.contains(op_id));
            if !mentions {
                continue;
            }
            active_choices.push(cid);
            if version == Some(id) {
                push_unique_peer(&mut chosen_by, author);
                for &s in spans {
                    choice_seen.insert(s);
                }
            } else if version.is_none() {
                push_unique_peer(&mut chosen_none_by, author);
                for &s in spans {
                    none_seen.insert(s);
                }
            } else if version.is_some_and(|v| besides.iter().any(|b| b.id == v)) {
                for &s in spans {
                    choice_seen.insert(s);
                }
            }
        }

        let has_unseen_foreign = !entry_on
            && !contested
            && doc.read_text(own_text_key).is_some_and(|t| {
                let foreign = t
                    .visible_spans()
                    .filter(|s| s.id.peer.0 != id.peer)
                    .any(|s| !none_seen.outside(s).is_empty());
                if item.proposed {
                    foreign
                } else {
                    foreign && t.as_str().chars().any(|c| c != SEPARATOR)
                }
            });

        let (stretch_chars, unit_deletes, delete_stand, delete_on_by) = resolve_unit_deletes(
            doc,
            stretches,
            unit_ids,
            item.proposed,
            stretches_by_id.as_ref(),
        );
        let is_left = !entry_on && !contested && has_unseen_foreign;
        let participates = entry_on || contested || is_left;
        let mut entries_in_unit = vec![id];
        if let Some(hides) = hide_by_unit.get(&unit_ids.id) {
            entries_in_unit.extend(hides.iter().copied());
        }

        out.push(Rewrite {
            id,
            own_text,
            unit_entries: entries_in_unit,
            stretches: stretches.clone(),
            stretch_chars,
            unit_deletes,
            seen_marks: seen_marks.clone(),
            proposed: item.proposed,
            stand: item.stand,
            besides,
            delete_stand,
            chosen_by,
            delete_on_by,
            declined_by,
            chosen_none_by,
            choice_seen,
            none_seen,
            active_choices,
            undo_deletes,
            is_left,
            participates,
        });
    }

    propagate_inner_rewrites(&mut out);
    out
}

fn collect_standing_says(
    doc: &SyncDoc,
    slot_log: nativeview_crdt::says::Slot,
    id: Id,
    own_text_key: StateKey,
    choices: &ChoiceIndex,
) -> (Vec<PeerId>, Vec<PeerId>, Vec<IdSpan>) {
    let mut chosen_by = Vec::new();
    let mut declined_by = Vec::new();
    if !doc.says().has_says() {
        return (chosen_by, declined_by, Vec::new());
    }
    for say in doc.says().standing(slot_log, id.into()) {
        if say.on {
            push_unique_peer(&mut chosen_by, say.op.peer);
        } else if !choices.is_choose_some_say(doc, say.op) {
            push_unique_peer(&mut declined_by, say.op.peer);
        }
    }
    let undo_deletes = author_withdraw_deletes(doc, slot_log, id, own_text_key);
    (chosen_by, declined_by, undo_deletes)
}

/// P8: if a participating rewrite lives purely inside an inactive outer rewrite's text and is not
/// covered by a `Choose(None)` against that outer rewrite, keep the outer rewrite as `is_left`.
fn propagate_inner_rewrites(out: &mut [Rewrite]) {
    if out.len() < 2 {
        return;
    }
    let mut text_to_owner: FastMap<u64, usize> = fast_map_with_capacity(out.len());
    for (ix, r) in out.iter().enumerate() {
        text_to_owner.insert(r.own_text, ix);
    }
    loop {
        let mut changed = false;
        for inner_ix in 0..out.len() {
            if !out[inner_ix].participates {
                continue;
            }
            let inner_id = out[inner_ix].id;
            let first_text = out[inner_ix].stretches[0].text;
            if !out[inner_ix].stretches.iter().all(|s| s.text == first_text) {
                continue;
            }
            let Some(&outer_ix) = text_to_owner.get(&first_text) else {
                continue;
            };
            if outer_ix == inner_ix || out[outer_ix].participates {
                continue;
            }
            let inner_op: OpId = inner_id.into();
            if out[outer_ix]
                .none_seen
                .within(IdSpan::new(inner_op, 1))
                .next()
                .is_none()
            {
                out[outer_ix].is_left = true;
                out[outer_ix].participates = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}
