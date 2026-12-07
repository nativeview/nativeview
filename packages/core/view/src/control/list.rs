//! Keyed list reconcilers ([`For`], [`ForKeyed`], [`ForKeyedRange`]) with duplicate-key
//! deduplication, reusable zero-alloc steady-state scratch buffers, and panic/fault-safe row
//! mounting.

use core::hash::Hash;
use core::marker::PhantomData;
use core::ops::Range;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id, in_scope,
    is_scope_faulted, try_use_context, untrack, ErrorContext, LocalSignal, ReadSignal, ScopeId,
};
use rustc_hash::FxHashMap;

use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::prop::{IntoProp, Prop};
use crate::region::{RegionChild, RegionId};
use crate::view::View;

use super::range::ForKeyedRange;

struct ForRow<T: 'static, K> {
    key: K,
    scope: ScopeId,
    region: RegionId,
    sig: LocalSignal<T>,
}

struct ForScratch<K, Row> {
    old_index: FxHashMap<K, usize>,
    seen_keys: FxHashMap<K, ()>,
    used_old: Vec<bool>,
    new_to_old: Vec<usize>,
    dedup_indices: Vec<usize>,
    dedup_keys: Vec<Option<K>>,
    old_slots: Vec<Option<Row>>,
    next_children: Vec<RegionChild>,
}

impl<K, Row> Default for ForScratch<K, Row> {
    fn default() -> Self {
        Self {
            old_index: FxHashMap::default(),
            seen_keys: FxHashMap::default(),
            used_old: Vec::new(),
            new_to_old: Vec::new(),
            dedup_indices: Vec::new(),
            dedup_keys: Vec::new(),
            old_slots: Vec::new(),
            next_children: Vec::new(),
        }
    }
}

#[inline]
pub(super) fn row_faulted_or_boundary_tripped(
    child_scope: ScopeId,
    enclosing_error: &Option<ErrorContext>,
) -> bool {
    is_scope_faulted(child_scope)
        || enclosing_error
            .as_ref()
            .is_some_and(ErrorContext::is_tripped_untracked)
}

/// Restores any remaining live rows from `scratch.old_slots` back into `rows` and commits
/// `list_region` so neither scopes nor regions leak or dangle on mid-loop panic/fault.
fn restore_remaining_and_commit<K, Row>(
    cx: &mut MountCx<'_>,
    list_region: RegionId,
    rows: &mut Vec<Row>,
    scratch: &mut ForScratch<K, Row>,
    region_of: fn(&Row) -> RegionId,
) {
    for slot in &mut scratch.old_slots {
        if let Some(rem) = slot.take() {
            scratch
                .next_children
                .push(RegionChild::Group(region_of(&rem)));
            rows.push(rem);
        }
    }
    cx.regions
        .replace_group_children(list_region, &scratch.next_children);
}


/// Keyed list reconciler creating one [`LocalSignal<T>`] per live key and passing a `Copy`
/// [`ReadSignal<T>`] to `render_row`.
///
/// - [`For::new`] updates live rows via `set_if_changed` (requires `T: PartialEq`).
/// - [`For::new_uncompared`] updates live rows via `set` unconditionally (no `PartialEq` bound).
/// - Duplicate keys in a batch are deduplicated (first wins; debug-warned in debug builds).
/// - Reorders reuse scratch buffers with zero steady-state allocations and commit via batched
///   `ChildGroup` slices; identical-order updates skip `ChildGroup` replacement.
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

        let enclosing_error = try_use_context::<ErrorContext>();
        let mut rows: Vec<ForRow<T, K>> = Vec::new();
        let mut scratch: ForScratch<K, ForRow<T, K>> = ForScratch::default();

        let reconcile_items =
            move |cx: &mut MountCx<'_>,
                  items: &[T],
                  rows: &mut Vec<ForRow<T, K>>,
                  scratch: &mut ForScratch<K, ForRow<T, K>>| {
                scratch.old_index.clear();
                for (idx, row) in rows.iter().enumerate() {
                    scratch.old_index.insert(row.key.clone(), idx);
                }
                scratch.seen_keys.clear();
                scratch.used_old.clear();
                scratch.used_old.resize(rows.len(), false);
                scratch.new_to_old.clear();
                scratch.dedup_indices.clear();
                scratch.dedup_keys.clear();

                // Deduplicate incoming keys in deterministic input order and cache keys so
                // `key_fn` is called strictly once per item.
                for (item_idx, item) in items.iter().enumerate() {
                    let key = (key_fn)(item);
                    if scratch.seen_keys.insert(key.clone(), ()).is_some() {
                        #[cfg(debug_assertions)]
                        eprintln!(
                            "nativeview-view: duplicate key in `For` skipped (index {item_idx})"
                        );
                        continue;
                    }
                    if let Some(&old_idx) = scratch.old_index.get(&key) {
                        scratch.used_old[old_idx] = true;
                        scratch.new_to_old.push(old_idx);
                    } else {
                        scratch.new_to_old.push(usize::MAX);
                    }
                    scratch.dedup_indices.push(item_idx);
                    scratch.dedup_keys.push(Some(key));
                }

                // Fast path: identical length and every row stays in exact same slot.
                let all_in_place = scratch.dedup_indices.len() == rows.len()
                    && scratch
                        .new_to_old
                        .iter()
                        .enumerate()
                        .all(|(i, &old_idx)| old_idx == i);

                if all_in_place {
                    for (pos, &item_idx) in scratch.dedup_indices.iter().enumerate() {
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

                // Move old rows into reusable `Option` slots (0 heap allocations in steady state).
                scratch.old_slots.clear();
                scratch.old_slots.extend(rows.drain(..).map(Some));

                // Dispose removed rows in deterministic old order (never iterating FxHashMap).
                for (old_idx, used) in scratch.used_old.iter().enumerate() {
                    if !*used
                        && let Some(removed) = scratch.old_slots[old_idx].take()
                    {
                        cx.dispose_scope(removed.scope);
                        cx.regions.free_region_subtree(removed.region);
                    }
                }

                scratch.next_children.clear();
                let count = scratch.dedup_indices.len();
                for pos in 0..count {
                    let item_idx = scratch.dedup_indices[pos];
                    let next_item = &items[item_idx];
                    let old_idx = scratch.new_to_old[pos];
                    if old_idx != usize::MAX
                        && let Some(row) = scratch.old_slots[old_idx].take()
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
                        let key = scratch.dedup_keys[pos]
                            .take()
                            .unwrap_or_else(|| (key_fn)(next_item));
                        let row_region = cx.regions.create_detached_group(parent, list_region);
                        let sig = LocalSignal::new_in_scope(child_scope, next_item.clone());
                        let read_sig = sig.read_only();
                        let outcome = catch_unwind(AssertUnwindSafe(|| {
                            in_scope(child_scope, || {
                                let mut sub = ChildTarget::region(parent, row_region);
                                (render_row)(read_sig).mount(cx, &mut sub);
                            });
                        }));
                        if let Err(panic_payload) = outcome {
                            cx.dispose_scope(child_scope);
                            cx.regions.free_region_subtree(row_region);
                            restore_remaining_and_commit(
                                cx,
                                list_region,
                                rows,
                                scratch,
                                |r| r.region,
                            );
                            resume_unwind(panic_payload);
                        }
                        scratch.next_children.push(RegionChild::Group(row_region));
                        rows.push(ForRow {
                            key,
                            scope: child_scope,
                            region: row_region,
                            sig,
                        });
                        if row_faulted_or_boundary_tripped(child_scope, &enclosing_error) {
                            restore_remaining_and_commit(
                                cx,
                                list_region,
                                rows,
                                scratch,
                                |r| r.region,
                            );
                            return;
                        }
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
                let mut items_buf: Vec<T> = Vec::new();
                create_effect_with_payload_in_scope(parent_scope, move |payload| {
                    items_buf.clear();
                    reactive_each.with(|items| items_buf.extend_from_slice(items));
                    untrack(|| {
                        let _ = with_mount_cx(payload, |cx| {
                            reconcile_items(cx, &items_buf, &mut rows, &mut scratch);
                        });
                    });
                    items_buf.clear();
                });
            }
        }
    }
}

// ===========================================================================
// ForKeyed (key == item, 0 per-row Signals)
// ===========================================================================

pub(super) struct KeyedRow<K> {
    pub(super) key: K,
    pub(super) scope: ScopeId,
    pub(super) region: RegionId,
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
    /// Creates a keyed list reconciler mounting `render_row(key)` once per unique key in `each`.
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

        let enclosing_error = try_use_context::<ErrorContext>();
        let mut rows: Vec<KeyedRow<K>> = Vec::new();
        let mut scratch: ForScratch<K, KeyedRow<K>> = ForScratch::default();

        let reconcile_keys =
            move |cx: &mut MountCx<'_>,
                  keys: &[K],
                  rows: &mut Vec<KeyedRow<K>>,
                  scratch: &mut ForScratch<K, KeyedRow<K>>| {
                scratch.old_index.clear();
                for (idx, row) in rows.iter().enumerate() {
                    scratch.old_index.insert(row.key.clone(), idx);
                }
                scratch.seen_keys.clear();
                scratch.used_old.clear();
                scratch.used_old.resize(rows.len(), false);
                scratch.new_to_old.clear();
                scratch.dedup_indices.clear();

                for (idx, key) in keys.iter().enumerate() {
                    if scratch.seen_keys.insert(key.clone(), ()).is_some() {
                        #[cfg(debug_assertions)]
                        eprintln!(
                            "nativeview-view: duplicate key in `ForKeyed` skipped (index {idx})"
                        );
                        continue;
                    }
                    scratch.dedup_indices.push(idx);
                    if let Some(&old_idx) = scratch.old_index.get(key) {
                        scratch.used_old[old_idx] = true;
                        scratch.new_to_old.push(old_idx);
                    } else {
                        scratch.new_to_old.push(usize::MAX);
                    }
                }

                let all_in_place = scratch.dedup_indices.len() == rows.len()
                    && scratch
                        .new_to_old
                        .iter()
                        .enumerate()
                        .all(|(i, &old_idx)| old_idx == i);
                if all_in_place {
                    return;
                }

                scratch.old_slots.clear();
                scratch.old_slots.extend(rows.drain(..).map(Some));
                for (old_idx, used) in scratch.used_old.iter().enumerate() {
                    if !*used
                        && let Some(removed) = scratch.old_slots[old_idx].take()
                    {
                        cx.dispose_scope(removed.scope);
                        cx.regions.free_region_subtree(removed.region);
                    }
                }

                scratch.next_children.clear();
                let count = scratch.dedup_indices.len();
                for pos in 0..count {
                    let key_idx = scratch.dedup_indices[pos];
                    let old_idx = scratch.new_to_old[pos];
                    if old_idx != usize::MAX
                        && let Some(row) = scratch.old_slots[old_idx].take()
                    {
                        scratch.next_children.push(RegionChild::Group(row.region));
                        rows.push(row);
                    } else if let Some(child_scope) = create_child_scope(parent_scope) {
                        let key = keys[key_idx].clone();
                        let row_region = cx.regions.create_detached_group(parent, list_region);
                        let outcome = catch_unwind(AssertUnwindSafe(|| {
                            in_scope(child_scope, || {
                                let mut sub = ChildTarget::region(parent, row_region);
                                (render_row)(key.clone()).mount(cx, &mut sub);
                            });
                        }));
                        if let Err(panic_payload) = outcome {
                            cx.dispose_scope(child_scope);
                            cx.regions.free_region_subtree(row_region);
                            restore_remaining_and_commit(
                                cx,
                                list_region,
                                rows,
                                scratch,
                                |r| r.region,
                            );
                            resume_unwind(panic_payload);
                        }
                        scratch.next_children.push(RegionChild::Group(row_region));
                        rows.push(KeyedRow {
                            key,
                            scope: child_scope,
                            region: row_region,
                        });
                        if row_faulted_or_boundary_tripped(child_scope, &enclosing_error) {
                            restore_remaining_and_commit(
                                cx,
                                list_region,
                                rows,
                                scratch,
                                |r| r.region,
                            );
                            return;
                        }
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
                let mut keys_buf: Vec<K> = Vec::new();
                create_effect_with_payload_in_scope(parent_scope, move |payload| {
                    keys_buf.clear();
                    reactive_each.with(|keys| keys_buf.extend_from_slice(keys));
                    untrack(|| {
                        let _ = with_mount_cx(payload, |cx| {
                            reconcile_keys(cx, &keys_buf, &mut rows, &mut scratch);
                        });
                    });
                    keys_buf.clear();
                });
            }
        }
    }
}

