//! Recover the editor's part of a room delta, then order indivisible actions by their dependencies.

use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, NvCrdtDelta, OpId, TextOp, Unit, VersionVector};
use nativeview_sync::{StateKey, SyncDoc, SyncError};
use std::collections::{BTreeMap, BTreeSet};

use super::{Revision, VersionHistory};
use crate::{Change, Edge, Editor, EditorError, Entry, Id, log};

type Births = BTreeMap<StateKey, OpId>;

pub(super) fn timeline(editor: &Editor, doc: &SyncDoc) -> Result<VersionHistory, EditorError> {
    let key = editor.key();
    let delta = doc.full_delta_since(&VersionVector::new());
    let mut births = Births::new();
    let mut entries = BTreeMap::new();
    let mut refused = BTreeSet::new();
    for record in &delta.records {
        match record {
            CrdtRecord::RgaInsert {
                namespace,
                list_id,
                id,
                value,
                ..
            } if StateKey::scoped(*namespace, *list_id, 0) == key => {
                if let Some(entry) = Entry::from_value(value) {
                    if matches!(
                        entry.change,
                        Change::New { .. } | Change::Replace { .. } | Change::Beside { .. }
                    ) {
                        births.insert(StateKey(log::text_of_entry(key, (*id).into())), *id);
                    }
                    entries.insert(*id, entry);
                }
            }
            CrdtRecord::RgaRefused {
                namespace,
                list_id,
                id,
                ..
            } if StateKey::scoped(*namespace, *list_id, 0) == key => {
                refused.insert(*id);
            }
            _ => {}
        }
    }
    let mut groups = BTreeMap::new();
    let mut synthetic_deletes = Vec::new();
    for record in delta.records {
        if let CrdtRecord::RgaDelete {
            namespace,
            list_id,
            target_id,
            remove_op,
        } = &record
            && StateKey::scoped(*namespace, *list_id, 0) == key
            && *remove_op == OpId::ZERO
        {
            if !refused.contains(target_id) {
                synthetic_deletes.push((*target_id, record));
            }
            continue;
        }
        let ours = match &record {
            CrdtRecord::RgaInsert {
                namespace, list_id, ..
            }
            | CrdtRecord::RgaDelete {
                namespace, list_id, ..
            }
            | CrdtRecord::RgaRefused {
                namespace, list_id, ..
            } => StateKey::scoped(*namespace, *list_id, 0) == key,
            CrdtRecord::Text {
                namespace, text_id, ..
            } => births.contains_key(&StateKey::scoped(*namespace, *text_id, 0)),
            _ => doc.statement(&record).is_some_and(|s| {
                s.about.iter().any(|a| {
                    let k = StateKey::scoped(a.slot.namespace, a.slot.entity, 0);
                    k == key || births.contains_key(&k)
                })
            }),
        };
        if ours {
            group(&mut groups, record, &delta.units);
        }
    }
    let mut groups: Vec<_> = groups.into_values().collect();
    for (target_id, record) in synthetic_deletes {
        let at = groups.partition_point(|g| Id::from(g.ids.id) <= Id::from(target_id));
        if at > 0 && groups[at - 1].ids.contains(target_id) {
            groups[at - 1].records.push(record);
        }
    }
    for group in &mut groups {
        group.records.sort_unstable_by_key(|r| r.op_ids().id.seq);
    }
    let order = causal_order(&groups, &entries, &births)?;
    let mut revisions = Vec::with_capacity(groups.len());
    let mut batches = Vec::with_capacity(groups.len());
    for (lamport, index) in order {
        let group = &mut groups[index];
        let ids = group.ids;
        let timestamp = group
            .records
            .iter()
            .filter_map(|record| match record {
                CrdtRecord::Text {
                    op: TextOp::Mark { timestamp, .. },
                    ..
                } => Some(*timestamp),
                _ => None,
            })
            .max();
        revisions.push(Revision {
            ids,
            lamport,
            timestamp,
            is_unit: group.unit.is_some(),
            has_statements: group
                .records
                .iter()
                .any(|r| matches!(r, CrdtRecord::Say(_) | CrdtRecord::Unsay(_))),
            proposed: group.unit.is_some_and(|u| u.proposed),
        });
        let mut frontier = VersionVector::new();
        frontier.observe(ids.last());
        let delta = NvCrdtDelta::new(ids.id.peer, frontier, std::mem::take(&mut group.records));
        batches.push(delta.with_units(group.unit.into_iter().collect()));
    }
    Ok(VersionHistory {
        key,
        schema: editor.schema().clone(),
        source: (doc.instance_id(), doc.edit_rev(), doc.says_revision()),
        peer: doc.local_peer(),
        frontier: delta.version_vector,
        compacted: doc.compacted_through().clone(),
        revisions,
        batches,
    })
}

struct Group {
    ids: IdSpan,
    unit: Option<Unit>,
    records: Vec<CrdtRecord>,
}

// A stored run can straddle several units and stretches of ordinary typing. Cut by operation
// number, never by byte index. TextOp::slice also handles backward runs of deletes.
fn group(groups: &mut BTreeMap<Id, Group>, record: CrdtRecord, units: &[Unit]) {
    let ids = record.op_ids();
    let end = ids.last().seq + 1;
    let mut at = ids.id;
    while at.seq < end {
        let pos = units.partition_point(|u| Id::from(u.ids.last()) < Id::from(at));
        let next = units.get(pos).filter(|u| u.ids.id.peer == at.peer);
        let unit = next.filter(|u| u.ids.contains(at)).copied();
        let stop = match unit {
            Some(u) => u.ids.last().seq + 1,
            None => next.map_or(end, |u| u.ids.id.seq),
        }
        .min(end);
        let len = (stop - at.seq) as u32;
        let span = unit.map_or(IdSpan::new(at, len), |u| u.ids);
        let batch = groups.entry(span.id.into()).or_insert_with(|| Group {
            ids: span,
            unit,
            records: Vec::new(),
        });
        if at == ids.id && stop == end {
            batch.records.push(record);
            return;
        }
        if let CrdtRecord::Text {
            namespace,
            text_id,
            op,
        } = &record
        {
            batch.records.push(CrdtRecord::Text {
                namespace: *namespace,
                text_id: *text_id,
                op: op.slice((at.seq - ids.id.seq) as u32, len),
            });
        }
        at.seq = stop;
    }
}

// One peer's prior actions form a chain, so a reference to a span needs only its last
// retained predecessor. Even an entry claiming billions of characters costs one lookup.
fn causal_order(
    groups: &[Group],
    entries: &BTreeMap<OpId, Entry>,
    births: &Births,
) -> Result<Vec<(usize, usize)>, EditorError> {
    let mut edges = vec![Vec::new(); groups.len()];
    let mut pending = vec![0usize; groups.len()];
    let mut ready = BTreeSet::new();
    for (i, group) in groups.iter().enumerate() {
        let mut deps = BTreeSet::new();
        if i > 0 && groups[i - 1].ids.id.peer == group.ids.id.peer {
            deps.insert(i - 1);
        }
        let mut depends = |id: OpId| {
            let at = groups.partition_point(|g| Id::from(g.ids.id) <= Id::from(id));
            if at > 0 && at - 1 != i && groups[at - 1].ids.id.peer == id.peer {
                deps.insert(at - 1);
            }
        };
        for record in &group.records {
            match record {
                CrdtRecord::RgaInsert { after_id, id, .. }
                | CrdtRecord::RgaRefused { after_id, id, .. } => {
                    if let Some(after) = after_id {
                        depends(*after);
                    }
                    if let Some(entry) = entries.get(id) {
                        entry_dependencies(entry, births, &mut depends);
                    }
                }
                CrdtRecord::RgaDelete { target_id, .. } => depends(*target_id),
                CrdtRecord::Text {
                    op,
                    namespace,
                    text_id,
                } => {
                    if let Some(id) = births.get(&StateKey::scoped(*namespace, *text_id, 0)) {
                        depends(*id);
                    }
                    for span in op.references() {
                        depends(span.last());
                    }
                }
                CrdtRecord::Say(say) => {
                    for span in say
                        .answers
                        .iter()
                        .chain(say.about.iter().flat_map(|a| a.ops.iter().chain(&a.chars)))
                    {
                        depends(span.last());
                    }
                }
                CrdtRecord::Unsay(unsay) => depends(unsay.say),
                _ => {}
            }
        }
        pending[i] = deps.len();
        if deps.is_empty() {
            ready.insert((1, group.ids.id, i));
        }
        for dep in deps {
            edges[dep].push(i);
        }
    }
    let mut order = Vec::with_capacity(groups.len());
    while let Some((clock, _, i)) = ready.pop_first() {
        order.push((clock, i));
        for &next in &edges[i] {
            pending[next] -= 1;
            if pending[next] == 0 {
                ready.insert((clock + 1, groups[next].ids.id, next));
            }
        }
    }
    if order.len() != groups.len() {
        return Err(SyncError::InvalidValue("cyclic editor history").into());
    }
    Ok(order)
}

fn depend_segment(segment: crate::SegmentId, births: &Births, depends: &mut impl FnMut(OpId)) {
    if let Some(id) = births.get(&segment.text_key()) {
        depends(*id);
    }
    if let Some(id) = segment.separator {
        depends(id.into());
    }
}

fn depend_behind(behind: log::Behind, births: &Births, depends: &mut impl FnMut(OpId)) {
    depend_segment(behind.segment, births, depends);
    if let Some(id) = behind.char {
        depends(id.into());
    }
}

fn entry_dependencies(entry: &Entry, births: &Births, depends: &mut impl FnMut(OpId)) {
    if let Some(id) = entry.group {
        depends(id.into());
    }
    if let Some(segment) = entry.change.segment() {
        depend_segment(segment, births, depends);
    }
    match &entry.change {
        Change::New { place, .. } | Change::Put { place, .. } => {
            if let Some(place) = place {
                depends(place.slot.into());
                depend_behind(place.behind, births, depends);
            }
            if let Change::Put {
                through: Some(end), ..
            } = &entry.change
            {
                depend_behind(*end, births, depends);
            }
        }
        Change::Hide { through: end, .. }
        | Change::Join {
            onto: Some(end), ..
        } => {
            depend_behind(*end, births, depends);
        }
        Change::Replace {
            stretches,
            seen_marks,
        } => {
            for id in seen_marks {
                depends((*id).into());
            }
            for stretch in stretches {
                if let Some(id) = births.get(&StateKey(stretch.text)) {
                    depends(*id);
                }
                for edge in [stretch.from, stretch.to] {
                    match edge {
                        Edge::Char(id) => depends(id.into()),
                        Edge::Segment(segment) => depend_segment(segment, births, depends),
                        Edge::End => {}
                    }
                }
            }
        }
        Change::Choose {
            place,
            version,
            seen,
        } => {
            depends((*place).into());
            if let Some(id) = version {
                depends((*id).into());
            }
            for span in seen {
                depends(IdSpan::from(*span).last());
            }
        }
        Change::Beside { entry, .. } => depends((*entry).into()),
        _ => {}
    }
}
