//! Keyed list reconcilers ([`For`], [`ForKeyed`], [`ForKeyedRange`]) with duplicate-key
//! deduplication and an inline Longest Increasing Subsequence (LIS) minimal-move reconciler.

use core::hash::Hash;
use core::marker::PhantomData;
use core::ops::Range;

use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id, in_scope,
    LocalSignal, ReadSignal, ScopeId,
};
use rustc_hash::FxHashMap;

use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::prop::{IntoProp, Prop};
use crate::region::{RegionChild, RegionId};
use crate::view::View;

/// Computes the Longest Increasing Subsequence mask over `seq` (ignoring `usize::MAX` sentinels)
/// using reusable scratch buffers (`tails`, `tail_idx`, `preds`, `in_lis`) so steady-state
/// reconciles perform zero scratch allocations.
pub(crate) fn compute_lis_mask(
    seq: &[usize],
    tails: &mut Vec<usize>,
    tail_idx: &mut Vec<usize>,
    preds: &mut Vec<usize>,
    in_lis: &mut Vec<bool>,
) {
    tails.clear();
    tail_idx.clear();
    preds.clear();
    preds.resize(seq.len(), usize::MAX);
    in_lis.clear();
    in_lis.resize(seq.len(), false);

    for (i, &val) in seq.iter().enumerate() {
        if val == usize::MAX {
            continue;
        }
        let pos = tails.partition_point(|&t| t < val);
        if pos > 0 {
            preds[i] = tail_idx[pos - 1];
        }
        if pos == tails.len() {
            tails.push(val);
            tail_idx.push(i);
        } else {
            tails[pos] = val;
            tail_idx[pos] = i;
        }
    }

    if let Some(&mut last) = tail_idx.last_mut() {
        let mut cur = last;
        while cur != usize::MAX {
            in_lis[cur] = true;
            cur = preds[cur];
        }
    }
}

struct ForRow<T: 'static, K> {
    key: K,
    scope: ScopeId,
    region: RegionId,
    sig: LocalSignal<T>,
}

struct ForScratch<K> {
    old_index: FxHashMap<K, usize>,
    seen_keys: FxHashMap<K, ()>,
    used_old: Vec<bool>,
    new_to_old: Vec<usize>,
    tails: Vec<usize>,
    tail_idx: Vec<usize>,
    preds: Vec<usize>,
    in_lis: Vec<bool>,
    next_children: Vec<RegionChild>,
}

impl<K> Default for ForScratch<K> {
    fn default() -> Self {
        Self {
            old_index: FxHashMap::default(),
            seen_keys: FxHashMap::default(),
            used_old: Vec::new(),
            new_to_old: Vec::new(),
            tails: Vec::new(),
            tail_idx: Vec::new(),
            preds: Vec::new(),
            in_lis: Vec::new(),
            next_children: Vec::new(),
        }
    }
}

/// Keyed list reconciler creating one [`LocalSignal<T>`] per live key and passing a `Copy`
/// [`ReadSignal<T>`] to `render_row`.
///
/// - [`For::new`] updates live rows via `set_if_changed` (requires `T: PartialEq`).
/// - [`For::new_uncompared`] updates live rows via `set` unconditionally (no `PartialEq` bound).
/// - Duplicate keys in a batch are deduplicated (first wins; debug-warned in debug builds).
/// - Reorders use an inline LIS reconciler; identical-order updates skip `ChildGroup` replacement.
pub struct For<T: 'static, K, KF, VF, V> {
    each: Prop<Vec<T>>,
    key_fn: KF,
    render_row: VF,
    compare_eq: Option<fn(&T, &T) -> bool>,
    _marker: PhantomData<fn() -> (K, V)>,
}

impl<T, K, KF, VF, V> For<T, K, KF, VF, V>
where
    T: PartialEq + Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    KF: Fn(&T) -> K + 'static,
    VF: Fn(ReadSignal<T>) -> V + 'static,
    V: View + 'static,
{
    /// Creates a keyed list updating matched rows via equality comparison (`set_if_changed`).
    #[inline]
    pub fn new<M>(each: impl IntoProp<Vec<T>, M>, key_fn: KF, render_row: VF) -> Self {
        Self {
            each: each.into_prop(),
            key_fn,
            render_row,
            compare_eq: Some(|a, b| a == b),
            _marker: PhantomData,
        }
    }
}

impl<T, K, KF, VF, V> For<T, K, KF, VF, V>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    KF: Fn(&T) -> K + 'static,
    VF: Fn(ReadSignal<T>) -> V + 'static,
    V: View + 'static,
{
    /// Creates a keyed list for `!PartialEq` item types (updates matched rows unconditionally).
    #[inline]
    pub fn new_uncompared<M>(each: impl IntoProp<Vec<T>, M>, key_fn: KF, render_row: VF) -> Self {
        Self {
            each: each.into_prop(),
            key_fn,
            render_row,
            compare_eq: None,
            _marker: PhantomData,
        }
    }
}

impl<T, K, KF, VF, V> View for For<T, K, KF, VF, V>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    KF: Fn(&T) -> K + 'static,
    VF: Fn(ReadSignal<T>) -> V + 'static,
    V: View + 'static,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent = target.parent();
        let list_region = target.push_group(cx);
        let parent_scope = current_scope_id();
        let each = self.each;
        let key_fn = self.key_fn;
        let render_row = self.render_row;
        let compare_eq = self.compare_eq;

        let mut rows: Vec<ForRow<T, K>> = Vec::new();
        let mut scratch: ForScratch<K> = ForScratch::default();

        let reconcile_items =
            move |cx: &mut MountCx<'_>,
                  items: &[T],
                  rows: &mut Vec<ForRow<T, K>>,
                  scratch: &mut ForScratch<K>| {
                scratch.old_index.clear();
                for (idx, row) in rows.iter().enumerate() {
                    scratch.old_index.insert(row.key.clone(), idx);
                }
                scratch.seen_keys.clear();
                scratch.used_old.clear();
                scratch.used_old.resize(rows.len(), false);
                scratch.new_to_old.clear();

                // Deduplicate incoming keys in deterministic input order.
                let mut dedup_indices: smallvec::SmallVec<[usize; 16]> = smallvec::SmallVec::new();
                for (item_idx, item) in items.iter().enumerate() {
                    let key = (key_fn)(item);
                    if scratch.seen_keys.insert(key.clone(), ()).is_some() {
                        #[cfg(debug_assertions)]
                        eprintln!(
                            "nativeview-view: duplicate key in `For` skipped (index {item_idx})"
                        );
                        continue;
                    }
                    dedup_indices.push(item_idx);
                    if let Some(&old_idx) = scratch.old_index.get(&key) {
                        scratch.used_old[old_idx] = true;
                        scratch.new_to_old.push(old_idx);
                    } else {
                        scratch.new_to_old.push(usize::MAX);
                    }
                }

                // Fast path: identical length and every row stays in exact same slot.
                let all_in_place = dedup_indices.len() == rows.len()
                    && scratch
                        .new_to_old
                        .iter()
                        .enumerate()
                        .all(|(i, &old_idx)| old_idx == i);

                if all_in_place {
                    for (pos, &item_idx) in dedup_indices.iter().enumerate() {
                        let next_item = &items[item_idx];
                        let sig = rows[pos].sig;
                        let changed = match compare_eq {
                            Some(eq_fn) => sig.with_untracked(|cur| !eq_fn(cur, next_item)),
                            None => true,
                        };
                        if changed {
                            let _ = sig.try_set(next_item.clone());
                        }
                    }
                    return;
                }

                // Compute LIS on matched indices (minimal move set).
                compute_lis_mask(
                    &scratch.new_to_old,
                    &mut scratch.tails,
                    &mut scratch.tail_idx,
                    &mut scratch.preds,
                    &mut scratch.in_lis,
                );

                // Extract old rows into Option slots so matched ones move with 0 cloning of scopes.
                let mut old_slots: Vec<Option<ForRow<T, K>>> =
                    rows.drain(..).map(Some).collect();

                // Dispose removed rows in deterministic old order (never iterating FxHashMap).
                for (old_idx, used) in scratch.used_old.iter().enumerate() {
                    if !*used
                        && let Some(removed) = old_slots[old_idx].take()
                    {
                        cx.dispose_scope(removed.scope);
                        cx.regions.free_region_subtree(removed.region);
                    }
                }

                scratch.next_children.clear();
                for (pos, &item_idx) in dedup_indices.iter().enumerate() {
                    let next_item = &items[item_idx];
                    let old_idx = scratch.new_to_old[pos];
                    if old_idx != usize::MAX
                        && let Some(row) = old_slots[old_idx].take()
                    {
                        let changed = match compare_eq {
                            Some(eq_fn) => row.sig.with_untracked(|cur| !eq_fn(cur, next_item)),
                            None => true,
                        };
                        if changed {
                            let _ = row.sig.try_set(next_item.clone());
                        }
                        scratch.next_children.push(RegionChild::Group(row.region));
                        rows.push(row);
                    } else if let Some(child_scope) = create_child_scope(parent_scope) {
                        let key = (key_fn)(next_item);
                        let row_region = cx.regions.create_detached_group(parent, list_region);
                        let sig = LocalSignal::new_in_scope(child_scope, next_item.clone());
                        let read_sig = sig.read_only();
                        in_scope(child_scope, || {
                            let mut sub = ChildTarget::region(parent, row_region);
                            (render_row)(read_sig).mount(cx, &mut sub);
                        });
                        scratch.next_children.push(RegionChild::Group(row_region));
                        rows.push(ForRow {
                            key,
                            scope: child_scope,
                            region: row_region,
                            sig,
                        });
                    }
                }

                cx.regions
                    .replace_group_children(list_region, &scratch.next_children);
            };

        match each {
            Prop::Static(items) => {
                reconcile_items(cx, &items, &mut rows, &mut scratch);
            }
            reactive_each => {
                create_effect_with_payload_in_scope(parent_scope, move |payload| {
                    reactive_each.with(|items| {
                        let _ = with_mount_cx(payload, |cx| {
                            reconcile_items(cx, items, &mut rows, &mut scratch);
                        });
                    });
                });
            }
        }
    }
}

// ===========================================================================
// ForKeyed (key == item, 0 per-row Signals)
// ===========================================================================

struct KeyedRow<K> {
    key: K,
    scope: ScopeId,
    region: RegionId,
}

/// Zero-per-row-signal keyed list where `key == item` (`K: Eq + Hash + Clone`).
///
/// Ideal for lists of IDs, handles, or virtualized windows (see [`ForKeyed::range`]).
pub struct ForKeyed<K: 'static, VF, V> {
    each: Prop<Vec<K>>,
    render_row: VF,
    _marker: PhantomData<fn() -> V>,
}

impl<K, VF, V> ForKeyed<K, VF, V>
where
    K: Eq + Hash + Clone + 'static,
    VF: Fn(K) -> V + 'static,
    V: View + 'static,
{
    #[inline]
    pub fn new<M>(each: impl IntoProp<Vec<K>, M>, render_row: VF) -> Self {
        Self {
            each: each.into_prop(),
            render_row,
            _marker: PhantomData,
        }
    }
}

impl<VF, V> ForKeyed<usize, VF, V>
where
    VF: Fn(usize) -> V + 'static,
    V: View + 'static,
{
    /// Zero-`Vec` range-based keyed list ideal for `VirtualList` `start..end` windows!
    #[inline]
    pub fn range<M>(
        range: impl IntoProp<Range<usize>, M>,
        render_row: VF,
    ) -> ForKeyedRange<VF, V> {
        ForKeyedRange {
            range: range.into_prop(),
            render_row,
            _marker: PhantomData,
        }
    }
}

impl<K, VF, V> View for ForKeyed<K, VF, V>
where
    K: Eq + Hash + Clone + 'static,
    VF: Fn(K) -> V + 'static,
    V: View + 'static,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent = target.parent();
        let list_region = target.push_group(cx);
        let parent_scope = current_scope_id();
        let each = self.each;
        let render_row = self.render_row;

        let mut rows: Vec<KeyedRow<K>> = Vec::new();
        let mut scratch: ForScratch<K> = ForScratch::default();

        let reconcile_keys =
            move |cx: &mut MountCx<'_>,
                  keys: &[K],
                  rows: &mut Vec<KeyedRow<K>>,
                  scratch: &mut ForScratch<K>| {
                scratch.old_index.clear();
                for (idx, row) in rows.iter().enumerate() {
                    scratch.old_index.insert(row.key.clone(), idx);
                }
                scratch.seen_keys.clear();
                scratch.used_old.clear();
                scratch.used_old.resize(rows.len(), false);
                scratch.new_to_old.clear();

                let mut dedup_indices: smallvec::SmallVec<[usize; 16]> = smallvec::SmallVec::new();
                for (idx, key) in keys.iter().enumerate() {
                    if scratch.seen_keys.insert(key.clone(), ()).is_some() {
                        #[cfg(debug_assertions)]
                        eprintln!(
                            "nativeview-view: duplicate key in `ForKeyed` skipped (index {idx})"
                        );
                        continue;
                    }
                    dedup_indices.push(idx);
                    if let Some(&old_idx) = scratch.old_index.get(key) {
                        scratch.used_old[old_idx] = true;
                        scratch.new_to_old.push(old_idx);
                    } else {
                        scratch.new_to_old.push(usize::MAX);
                    }
                }

                let all_in_place = dedup_indices.len() == rows.len()
                    && scratch
                        .new_to_old
                        .iter()
                        .enumerate()
                        .all(|(i, &old_idx)| old_idx == i);
                if all_in_place {
                    return;
                }

                compute_lis_mask(
                    &scratch.new_to_old,
                    &mut scratch.tails,
                    &mut scratch.tail_idx,
                    &mut scratch.preds,
                    &mut scratch.in_lis,
                );

                let mut old_slots: Vec<Option<KeyedRow<K>>> = rows.drain(..).map(Some).collect();
                for (old_idx, used) in scratch.used_old.iter().enumerate() {
                    if !*used
                        && let Some(removed) = old_slots[old_idx].take()
                    {
                        cx.dispose_scope(removed.scope);
                        cx.regions.free_region_subtree(removed.region);
                    }
                }

                scratch.next_children.clear();
                for (pos, &key_idx) in dedup_indices.iter().enumerate() {
                    let old_idx = scratch.new_to_old[pos];
                    if old_idx != usize::MAX
                        && let Some(row) = old_slots[old_idx].take()
                    {
                        scratch.next_children.push(RegionChild::Group(row.region));
                        rows.push(row);
                    } else if let Some(child_scope) = create_child_scope(parent_scope) {
                        let key = keys[key_idx].clone();
                        let row_region = cx.regions.create_detached_group(parent, list_region);
                        in_scope(child_scope, || {
                            let mut sub = ChildTarget::region(parent, row_region);
                            (render_row)(key.clone()).mount(cx, &mut sub);
                        });
                        scratch.next_children.push(RegionChild::Group(row_region));
                        rows.push(KeyedRow {
                            key,
                            scope: child_scope,
                            region: row_region,
                        });
                    }
                }

                cx.regions
                    .replace_group_children(list_region, &scratch.next_children);
            };

        match each {
            Prop::Static(keys) => {
                reconcile_keys(cx, &keys, &mut rows, &mut scratch);
            }
            reactive_each => {
                create_effect_with_payload_in_scope(parent_scope, move |payload| {
                    reactive_each.with(|keys| {
                        let _ = with_mount_cx(payload, |cx| {
                            reconcile_keys(cx, keys, &mut rows, &mut scratch);
                        });
                    });
                });
            }
        }
    }
}

/// Zero-`Vec`, zero-per-row-signal contiguous `Range<usize>` reconciler returned by
/// [`ForKeyed::range`], ideal for `VirtualList` sliding windows.
pub struct ForKeyedRange<VF, V> {
    range: Prop<Range<usize>>,
    render_row: VF,
    _marker: PhantomData<fn() -> V>,
}

impl<VF, V> View for ForKeyedRange<VF, V>
where
    VF: Fn(usize) -> V + 'static,
    V: View + 'static,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent = target.parent();
        let list_region = target.push_group(cx);
        let parent_scope = current_scope_id();
        let range_prop = self.range;
        let render_row = self.render_row;

        let mut cur_range: Range<usize> = 0..0;
        let mut rows: std::collections::VecDeque<KeyedRow<usize>> =
            std::collections::VecDeque::new();
        let mut next_children: Vec<RegionChild> = Vec::new();

        let reconcile_range = move |cx: &mut MountCx<'_>,
                                    next: Range<usize>,
                                    cur_range: &mut Range<usize>,
                                    rows: &mut std::collections::VecDeque<KeyedRow<usize>>,
                                    next_children: &mut Vec<RegionChild>| {
            let next = if next.start <= next.end {
                next
            } else {
                next.start..next.start
            };
            if *cur_range == next {
                return;
            }

            // Dispose rows before `next.start` or past `next.end`.
            while let Some(front) = rows.front() {
                if front.key < next.start || front.key >= next.end {
                    if let Some(removed) = rows.pop_front() {
                        cx.dispose_scope(removed.scope);
                        cx.regions.free_region_subtree(removed.region);
                    }
                } else {
                    break;
                }
            }
            while let Some(back) = rows.back() {
                if back.key >= next.end || back.key < next.start {
                    if let Some(removed) = rows.pop_back() {
                        cx.dispose_scope(removed.scope);
                        cx.regions.free_region_subtree(removed.region);
                    }
                } else {
                    break;
                }
            }

            if rows.is_empty() {
                for idx in next.start..next.end {
                    if let Some(child_scope) = create_child_scope(parent_scope) {
                        let row_region = cx.regions.create_detached_group(parent, list_region);
                        in_scope(child_scope, || {
                            let mut sub = ChildTarget::region(parent, row_region);
                            (render_row)(idx).mount(cx, &mut sub);
                        });
                        rows.push_back(KeyedRow {
                            key: idx,
                            scope: child_scope,
                            region: row_region,
                        });
                    }
                }
            } else {
                let existing_start = rows.front().map_or(next.end, |r| r.key);
                let existing_end = rows.back().map_or(next.start, |r| r.key + 1);

                // Prepend missing prefix in reverse so front stays ascending.
                for idx in (next.start..existing_start.min(next.end)).rev() {
                    if let Some(child_scope) = create_child_scope(parent_scope) {
                        let row_region = cx.regions.create_detached_group(parent, list_region);
                        in_scope(child_scope, || {
                            let mut sub = ChildTarget::region(parent, row_region);
                            (render_row)(idx).mount(cx, &mut sub);
                        });
                        rows.push_front(KeyedRow {
                            key: idx,
                            scope: child_scope,
                            region: row_region,
                        });
                    }
                }

                // Append missing suffix.
                for idx in existing_end.max(next.start)..next.end {
                    if let Some(child_scope) = create_child_scope(parent_scope) {
                        let row_region = cx.regions.create_detached_group(parent, list_region);
                        in_scope(child_scope, || {
                            let mut sub = ChildTarget::region(parent, row_region);
                            (render_row)(idx).mount(cx, &mut sub);
                        });
                        rows.push_back(KeyedRow {
                            key: idx,
                            scope: child_scope,
                            region: row_region,
                        });
                    }
                }
            }

            *cur_range = next;
            next_children.clear();
            for row in rows.iter() {
                next_children.push(RegionChild::Group(row.region));
            }
            cx.regions.replace_group_children(list_region, next_children);
        };

        match range_prop {
            Prop::Static(r) => {
                reconcile_range(cx, r, &mut cur_range, &mut rows, &mut next_children);
            }
            reactive_range => {
                create_effect_with_payload_in_scope(parent_scope, move |payload| {
                    let next = reactive_range.get();
                    let _ = with_mount_cx(payload, |cx| {
                        reconcile_range(cx, next, &mut cur_range, &mut rows, &mut next_children);
                    });
                });
            }
        }
    }
}
