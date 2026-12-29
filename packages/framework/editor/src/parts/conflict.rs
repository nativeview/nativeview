//! Conflict grouping (`O(R log R)` interval sweep + Union-Find), change detection, and
//! crossing-mark propagation for open passages.

use nativeview_crdt::says::Stand;
use nativeview_crdt::text::{IdSpan, TextMark, TextPosition};
use nativeview_crdt::{IdSet, OpId};

use crate::log::{BesideOrder, Id, SegmentId};
use crate::replace::{
    BesideEntry, DeleteStand, OpenPassage, Version, spans_intersect, without,
};
use crate::{FastMap, FastSet};

use super::{Parts, Source};

/// Path-compressed Union-Find over rewrite indices.
struct UnionFind(Vec<usize>);

impl UnionFind {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = (ra.min(rb), ra.max(rb));
            self.0[hi] = lo;
        }
    }
}

impl Parts {
    /// Decides for every participating rewrite whether it settles cleanly or opens a passage with
    /// versions. Runs in O(segments + rewrites * log(rewrites)).
    pub(super) fn settle(
        &mut self,
        source: &Source<'_>,
        detached: &[bool],
        is_joined: &impl Fn(SegmentId) -> bool,
    ) {
        let covered: Vec<usize> = (0..self.all.len())
            .filter(|&ix| !self.all[ix].covers.is_empty())
            .collect();
        if covered.is_empty() {
            return;
        }
        for &ix in &covered {
            self.all[ix].dropped = true;
        }

        let mut flow_by_rep: Vec<Vec<(usize, usize)>> = vec![Vec::new(); source.rewrites.len()];
        for (pos, &ix) in self.flow.iter().enumerate() {
            for &r in &self.all[ix].covers {
                flow_by_rep[r].push((pos, ix));
            }
        }

        let mut chars_cache: FastMap<usize, Vec<IdSpan>> = FastMap::default();
        let mut undo_deletes_by_text: FastMap<u64, Vec<IdSpan>> = FastMap::default();
        for outer in source.rewrites {
            if !outer.undo_deletes.is_empty() {
                undo_deletes_by_text
                    .entry(outer.own_text)
                    .or_default()
                    .extend(outer.undo_deletes.iter().copied());
            }
        }

        for group in self.groups(source, &covered, &flow_by_rep) {
            let mut passage_pairs: Vec<(usize, usize)> = group
                .iter()
                .flat_map(|&r| flow_by_rep[r].iter().copied())
                .collect();
            passage_pairs.sort_unstable_by_key(|&(pos, _)| pos);
            passage_pairs.dedup_by_key(|&mut (pos, _)| pos);
            let passage: Vec<usize> = passage_pairs.into_iter().map(|(_, ix)| ix).collect();

            if group.len() == 1 {
                let r = group[0];
                let rw = &source.rewrites[r];
                if rw.entry_on()
                    && !rw.contested_beside()
                    && rw.declined_by.is_empty()
                    && rw.chosen_none_by.is_empty()
                    && !detached[r]
                    && !self.is_changed(
                        source,
                        &group,
                        &passage,
                        is_joined,
                        &undo_deletes_by_text,
                    )
                {
                    continue;
                }
            }

            let left_all = group.iter().all(|&r| source.rewrites[r].is_left);
            let any_detached = group.iter().any(|&r| detached[r]);
            let any_declined = group
                .iter()
                .any(|&r| !source.rewrites[r].declined_by.is_empty());
            let any_chosen_none = group
                .iter()
                .any(|&r| !source.rewrites[r].chosen_none_by.is_empty());
            let any_contested_beside = group
                .iter()
                .any(|&r| source.rewrites[r].contested_beside());
            let changed = left_all
                || any_detached
                || self.is_changed(
                    source,
                    &group,
                    &passage,
                    is_joined,
                    &undo_deletes_by_text,
                );
            let show_old = changed || any_declined || any_chosen_none;

            if !show_old
                && !any_contested_beside
                && group.len() > 1
                && self.all_identical(source, &group)
            {
                for &r in &group[1..] {
                    self.drop_text(r);
                }
                continue;
            }

            for &ix in &passage {
                chars_cache
                    .entry(ix)
                    .or_insert_with(|| self.chars(source, ix));
            }

            let mut versions: Vec<Version> = Vec::with_capacity(group.len() + 1);
            for &r in &group {
                let rw = &source.rewrites[r];
                if rw.contested_beside() {
                    if rw.delete_stand != DeleteStand::Off {
                        let mut v =
                            self.build_version(source, &group, &passage, &chars_cache, Some(r));
                        v.chosen_by = rw.delete_on_by.clone();
                        versions.push(v);
                    }
                    for order in [BesideOrder::Before, BesideOrder::After] {
                        let matching: Vec<&BesideEntry> =
                            rw.besides.iter().filter(|b| b.order == order).collect();
                        if let Some(&first_b) = matching.first() {
                            let mut v = self.build_beside_version(
                                source,
                                &group,
                                &passage,
                                &chars_cache,
                                r,
                                *first_b,
                            );
                            v.chosen_by = matching.iter().map(|b| b.author).collect();
                            v.chosen_by.sort_unstable();
                            v.chosen_by.dedup();
                            versions.push(v);
                        }
                    }
                } else {
                    versions.push(self.build_version(
                        source,
                        &group,
                        &passage,
                        &chars_cache,
                        Some(r),
                    ));
                }
            }
            if show_old {
                versions.push(self.build_version(
                    source,
                    &group,
                    &passage,
                    &chars_cache,
                    None,
                ));
            }
            for &r in &group {
                self.drop_text(r);
            }
            let open = OpenPassage {
                id: source.rewrites[group[0]].id,
                at: 0,
                versions,
            };
            if let Some(&at) = passage.first() {
                self.open.push((at, open));
            }
        }
    }

    fn all_identical(&self, source: &Source<'_>, group: &[usize]) -> bool {
        let first_ix = group[0];
        let first = &source.rewrites[first_ix];
        let is_plain = |r: usize| {
            let brought = self
                .brought
                .get(&r)
                .map_or(&[][..], |b| &self.flow[b.clone()]);
            let own = source.text_of(r);
            brought.iter().all(|&ix| self.all[ix].id.text == own)
        };
        if !first.entry_on()
            || first.stand == Stand::Contested
            || first.is_left
            || !is_plain(first_ix)
        {
            return false;
        }
        let first_seq = source.text(source.text_of(first_ix));
        group[1..].iter().all(|&r| {
            let own = &source.rewrites[r];
            own.entry_on()
                && own.stand != Stand::Contested
                && !own.is_left
                && is_plain(r)
                && own.same_passage(first)
                && source.text(source.text_of(r)).same_appearance(first_seq)
        })
    }

    /// Groups conflicting participating rewrites in O(R log R) using interval sweep + Union-Find.
    fn groups(
        &self,
        source: &Source<'_>,
        covered: &[usize],
        flow_by_rep: &[Vec<(usize, usize)>],
    ) -> Vec<Vec<usize>> {
        let n = source.rewrites.len();
        let mut uf = UnionFind::new(n);

        for &ix in covered {
            let covers = &self.all[ix].covers;
            if covers.len() < 2 {
                continue;
            }
            for (pos, &a) in covers.iter().enumerate() {
                let ra = &source.rewrites[a];
                for &b in &covers[pos + 1..] {
                    let rb = &source.rewrites[b];
                    let conflict = if ra.is_insert() || rb.is_insert() {
                        true
                    } else {
                        spans_intersect(&ra.all_chars(), &rb.all_chars())
                    };
                    if conflict {
                        uf.union(a, b);
                    }
                }
            }
        }

        // Skip interval sweep entirely for texts touched by at most one rewrite (99% case).
        let mut text_owner: FastMap<u64, usize> = FastMap::default();
        let mut has_multi_text = false;
        for (r, pairs) in flow_by_rep.iter().enumerate() {
            for &(_, ix) in pairs {
                let text = self.all[ix].id.text;
                match text_owner.get_mut(&text) {
                    None => {
                        text_owner.insert(text, r);
                    }
                    Some(prev) if *prev != r => {
                        *prev = usize::MAX;
                        has_multi_text = true;
                    }
                    _ => {}
                }
            }
        }
        if has_multi_text {
            struct Interval {
                rewrite: usize,
                from: TextPosition,
                to: TextPosition,
                is_insert: bool,
            }
            let mut by_text: FastMap<u64, Vec<Interval>> = FastMap::default();
            for (r, pairs) in flow_by_rep.iter().enumerate() {
                if pairs.is_empty() {
                    continue;
                }
                let rw = &source.rewrites[r];
                for &(_, ix) in pairs {
                    let part = &self.all[ix];
                    if text_owner.get(&part.id.text) != Some(&usize::MAX) {
                        continue;
                    }
                    let seq = source.text(part.id.text);
                    let (Some(from), Some(to)) = (
                        seq.anchor_position(&part.start),
                        seq.anchor_position(&part.end),
                    ) else {
                        continue;
                    };
                    by_text.entry(part.id.text).or_default().push(Interval {
                        rewrite: r,
                        from,
                        to,
                        is_insert: rw.is_insert(),
                    });
                }
            }
            for intervals in by_text.values_mut() {
                if intervals.len() < 2 {
                    continue;
                }
                intervals.sort_unstable_by_key(|iv| (iv.from, iv.to, iv.rewrite));
                let mut active: Vec<usize> = Vec::new();
                for i in 0..intervals.len() {
                    let cur = &intervals[i];
                    active.retain(|&j| intervals[j].to >= cur.from);
                    for &j in &active {
                        let prev = &intervals[j];
                        if prev.rewrite == cur.rewrite {
                            continue;
                        }
                        let conflict = if prev.is_insert || cur.is_insert {
                            true
                        } else if prev.to > cur.from {
                            spans_intersect(
                                &source.rewrites[prev.rewrite].all_chars(),
                                &source.rewrites[cur.rewrite].all_chars(),
                            )
                        } else {
                            false
                        };
                        if conflict {
                            uf.union(prev.rewrite, cur.rewrite);
                        }
                    }
                    active.push(i);
                }
            }
        }

        let active_reps: FastSet<usize> = covered
            .iter()
            .flat_map(|&ix| self.all[ix].covers.iter().copied())
            .collect();
        let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); n];
        for r in 0..n {
            if active_reps.contains(&r) {
                let root = uf.find(r);
                buckets[root].push(r);
            }
        }
        buckets.retain(|g| !g.is_empty());
        buckets
    }

    /// Whether somebody changed the passage without the group or its active `Choose` knowing.
    fn is_changed(
        &self,
        source: &Source<'_>,
        group: &[usize],
        passage: &[usize],
        is_joined: &impl Fn(SegmentId) -> bool,
        undo_deletes_by_text: &FastMap<u64, Vec<IdSpan>>,
    ) -> bool {
        let has_choice_seen = group
            .iter()
            .any(|&r| !source.rewrites[r].choice_seen.is_empty());
        let choice_seen: Option<IdSet> = if has_choice_seen {
            let mut set = IdSet::default();
            for &r in group {
                for span in source.rewrites[r].choice_seen.iter() {
                    set.insert(span);
                }
            }
            Some(set)
        } else {
            None
        };
        let is_seen = |span: IdSpan| {
            choice_seen
                .as_ref()
                .is_some_and(|set| set.outside(span).is_empty())
        };
        let mut group_named: Option<IdSet> = None;

        for &ix in passage {
            let part = &self.all[ix];
            if part.is_split() && !is_joined(part.id) {
                let sep_seen = part.id.separator.is_some_and(|sep| {
                    let op: OpId = sep.into();
                    is_seen(IdSpan::new(op, 1))
                });
                if !sep_seen {
                    return true;
                }
            }
            if !part.range.is_empty() {
                let named = group_named.get_or_insert_with(|| {
                    group
                        .iter()
                        .flat_map(|&r| source.rewrites[r].stretch_chars.iter().flatten().copied())
                        .collect()
                });
                let seq = source.text(part.id.text);
                if let Ok(vis) = seq.passage(part.range.clone()) {
                    for span in vis.chars {
                        for outside_named in named.outside(span) {
                            if !is_seen(outside_named) {
                                return true;
                            }
                        }
                    }
                }
            }
        }

        let mut group_deletes: Option<Vec<IdSpan>> = None;
        for &r in group {
            let rw = &source.rewrites[r];
            for (stretch, named_chars) in rw.stretches.iter().zip(&rw.stretch_chars) {
                let seq = source.text(stretch.text);
                if !named_chars.is_empty() {
                    let own_ops_here = if group.len() == 1 {
                        rw.unit_deletes
                            .iter()
                            .find(|(t, _)| *t == stretch.text)
                            .map(|(_, ops)| ops.as_slice())
                            .unwrap_or(&[])
                    } else {
                        &[]
                    };
                    if group.len() > 1 || seq.has_delete_outside(own_ops_here) {
                        for del in seq.deletes_on(named_chars) {
                            let ignored = group_deletes.get_or_insert_with(|| {
                                group_ignored_deletes_indexed(source, group, undo_deletes_by_text)
                            });
                            if ignored.contains(&del.ops) {
                                continue;
                            }
                            for span in without(&[del.ops], ignored) {
                                if !is_seen(span) {
                                    return true;
                                }
                            }
                        }
                    }
                }
                if !rw.seen_marks.is_empty() || seq.marks().next().is_some() {
                    let mut current_local: Vec<Id> = Vec::new();
                    for &ix in passage {
                        let part = &self.all[ix];
                        if part.id.text == stretch.text && part.covers.contains(&r) {
                            for op in seq.local_mark_ops(&part.start, &part.end) {
                                let id: Id = op.into();
                                if !current_local.contains(&id) {
                                    current_local.push(id);
                                }
                            }
                        }
                    }
                    for &mid in &current_local {
                        if !rw.seen_marks.contains(&mid) && !is_seen(IdSpan::new(mid.into(), 1)) {
                            return true;
                        }
                    }
                    for &mid in &rw.seen_marks {
                        if !current_local.contains(&mid) && !is_seen(IdSpan::new(mid.into(), 1)) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// Computes crossing marks of `seq` strictly spanning `start..end` merged with `parent_inherited`.
pub(super) fn crossing_for_segment(
    seq: &nativeview_crdt::TextSeq,
    start: &nativeview_crdt::text::TextAnchor,
    end: &nativeview_crdt::text::TextAnchor,
    parent_inherited: &[TextMark],
) -> Vec<TextMark> {
    if parent_inherited.is_empty() && seq.marks().next().is_none() {
        return Vec::new();
    }
    let mut out = parent_inherited.to_vec();
    for mark in seq.marks_crossing(start, end) {
        out.push(mark.clone());
    }
    out
}

/// Delete ops belonging to `group` plus any outer rewrite's undo deletes on its own text (P8).
pub(super) fn group_ignored_deletes(source: &Source<'_>, group: &[usize]) -> Vec<IdSpan> {
    let mut out: Vec<IdSpan> = group
        .iter()
        .flat_map(|&r| source.rewrites[r].all_delete_ops())
        .collect();
    for &r in group {
        for stretch in &source.rewrites[r].stretches {
            for outer in source.rewrites {
                if !outer.undo_deletes.is_empty() && outer.own_text == stretch.text {
                    out.extend(outer.undo_deletes.iter().copied());
                }
            }
        }
    }
    out
}

fn group_ignored_deletes_indexed(
    source: &Source<'_>,
    group: &[usize],
    undo_deletes_by_text: &FastMap<u64, Vec<IdSpan>>,
) -> Vec<IdSpan> {
    let mut out: Vec<IdSpan> = group
        .iter()
        .flat_map(|&r| source.rewrites[r].all_delete_ops())
        .collect();
    if undo_deletes_by_text.is_empty() {
        return out;
    }
    for &r in group {
        for stretch in &source.rewrites[r].stretches {
            if let Some(dels) = undo_deletes_by_text.get(&stretch.text) {
                out.extend(dels.iter().copied());
            }
        }
    }
    out
}
