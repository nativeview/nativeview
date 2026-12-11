//! Keyed list reconcilers ([`For`], [`ForKeyed`], [`ForKeyedRange`]) with duplicate-key
//! deduplication, reusable zero-alloc steady-state scratch buffers, and panic/fault-safe row
//! mounting.

use core::hash::Hash;
use core::marker::PhantomData;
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

use super::lis::LisScratch;

struct ForRow<T: 'static, K> {
    key: K,
    scope: ScopeId,
    region: RegionId,
    sig: LocalSignal<T>,
}

pub(super) struct ForScratch<K, Row, Item = ()> {
    pub(super) old_index: FxHashMap<K, usize>,
    pub(super) seen_keys: FxHashMap<K, ()>,
    pub(super) used_old: Vec<bool>,
    pub(super) new_to_old: Vec<usize>,
    pub(super) dedup_indices: Vec<usize>,
    pub(super) dedup_keys: Vec<Option<K>>,
    pub(super) new_items: Vec<Option<Item>>,
    pub(super) old_slots: Vec<Option<Row>>,
    pub(super) next_children: Vec<RegionChild>,
    pub(super) lis: LisScratch,
}

impl<K, Row, Item> Default for ForScratch<K, Row, Item> {
    fn default() -> Self {
        Self {
            old_index: FxHashMap::default(),
            seen_keys: FxHashMap::default(),
            used_old: Vec::new(),
            new_to_old: Vec::new(),
            dedup_indices: Vec::new(),
            dedup_keys: Vec::new(),
            new_items: Vec::new(),
            old_slots: Vec::new(),
            next_children: Vec::new(),
            lis: LisScratch::default(),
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

#[inline]
fn update_row_signal<T: Clone + 'static>(
    sig: LocalSignal<T>,
    next_item: &T,
    compare_eq: Option<fn(&T, &T) -> bool>,
) {
    let changed = match compare_eq {
        Some(eq_fn) => sig.with_untracked(|cur| !eq_fn(cur, next_item)),
        None => true,
    };
    if changed {
        let _ = sig.try_set(next_item.clone());
    }
}

/// Mounts `view_fn()` inside `child_scope` and `row_region`, disposing both on panic and running
/// `on_panic(cx)` before resuming unwind.
#[inline]
pub(super) fn mount_detached_row<V: View>(
    cx: &mut MountCx<'_>,
    parent: nativeview_store::NodeId,
    list_region: RegionId,
    child_scope: ScopeId,
    view_fn: impl FnOnce() -> V,
    on_panic: impl FnOnce(&mut MountCx<'_>),
) -> RegionId {
    let row_region = cx.regions.create_detached_group(parent, list_region);
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        in_scope(child_scope, || {
            let mut sub = ChildTarget::region(parent, row_region);
            view_fn().mount(cx, &mut sub);
        });
    }));
    if let Err(panic_payload) = outcome {
        cx.dispose_scope(child_scope);
        cx.regions.free_region_subtree(row_region);
        on_panic(cx);
        resume_unwind(panic_payload);
    }
    row_region
}

/// Restores any remaining live rows from `scratch.old_slots` back into `rows` and commits
/// `list_region` so neither scopes nor regions leak or dangle on mid-loop panic/fault.
pub(super) fn restore_remaining_and_commit<K, Row, Item>(
    cx: &mut MountCx<'_>,
    list_region: RegionId,
    rows: &mut Vec<Row>,
    scratch: &mut ForScratch<K, Row, Item>,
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

    /// Creates a keyed list directly backed by a [`ReadSignal<Vec<T>>`] (or `Signal<Vec<T>>`),
    /// borrowing `&[T]` during reconciliation with zero `Vec<T>` cloning.
    #[inline]
    pub fn from_signal(
        each: impl Into<ReadSignal<Vec<T>>>,
        key_fn: KF,
        render_row: VF,
    ) -> Self {
        Self {
            each: Prop::Signal(each.into()),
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

    /// Signal-backed variant of [`Self::new_uncompared`] borrowing `&[T]` with zero `Vec<T>` clone.
    #[inline]
    pub fn from_signal_uncompared(
        each: impl Into<ReadSignal<Vec<T>>>,
        key_fn: KF,
        render_row: VF,
    ) -> Self {
        Self {
            each: Prop::Signal(each.into()),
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
        let mut scratch: ForScratch<K, ForRow<T, K>, T> = ForScratch::default();

        // Phase 1 (runs while borrowing `&[T]` from the source signal): deduplicate keys, match
        // existing rows, update changed row signals in place (0 clones for unchanged items), and
        // stage ONLY newly inserted items into `scratch.new_items`. Returns `true` when all rows
        // stayed in place and Phase 2 can be skipped completely.
        let plan_items = move |items: &[T],
                               rows: &[ForRow<T, K>],
                               scratch: &mut ForScratch<K, ForRow<T, K>, T>|
              -> bool {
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
            scratch.new_items.clear();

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
                    update_row_signal(rows[old_idx].sig, item, compare_eq);
                    scratch.new_items.push(None);
                } else {
                    scratch.new_to_old.push(usize::MAX);
                    scratch.new_items.push(Some(item.clone()));
                }
                scratch.dedup_indices.push(item_idx);
                scratch.dedup_keys.push(Some(key));
            }

            let old_len = rows.len();
            scratch.dedup_indices.len() == old_len
                && scratch
                    .new_to_old
                    .iter()
                    .enumerate()
                    .all(|(i, &old_idx)| old_idx == i)
        };

        // Phase 2 (runs AFTER dropping the source signal's ReadGuard so `on_cleanup` /
        // `render_row` may freely write back to the source signal without `BorrowConflict`).
        let commit_items =
            move |cx: &mut MountCx<'_>,
                  rows: &mut Vec<ForRow<T, K>>,
                  scratch: &mut ForScratch<K, ForRow<T, K>, T>| {
                let old_len = rows.len();
                let count = scratch.dedup_indices.len();
                let pure_append = count > old_len
                    && scratch.new_to_old[..old_len]
                        .iter()
                        .enumerate()
                        .all(|(i, &old_idx)| old_idx == i);

                // Fast path: pure append (existing rows stay at `0..old_len`, mount only tail).
                if pure_append {
                    scratch.next_children.clear();
                    for pos in old_len..count {
                        let Some(next_item) = scratch.new_items[pos].take() else {
                            continue;
                        };
                        if let Some(child_scope) = create_child_scope(parent_scope) {
                            let Some(key) = scratch.dedup_keys[pos].take() else {
                                cx.dispose_scope(child_scope);
                                continue;
                            };
                            let sig = LocalSignal::new_in_scope(child_scope, next_item);
                            let read_sig = sig.read_only();
                            let row_region = mount_detached_row(
                                cx,
                                parent,
                                list_region,
                                child_scope,
                                || (render_row)(read_sig),
                                |cx| {
                                    cx.regions
                                        .append_group_children(list_region, &scratch.next_children);
                                },
                            );
                            scratch.next_children.push(RegionChild::Group(row_region));
                            rows.push(ForRow {
                                key,
                                scope: child_scope,
                                region: row_region,
                                sig,
                            });
                            if row_faulted_or_boundary_tripped(child_scope, &enclosing_error) {
                                cx.regions
                                    .append_group_children(list_region, &scratch.next_children);
                                return;
                            }
                        }
                    }
                    cx.regions
                        .append_group_children(list_region, &scratch.next_children);
                    return;
                }

                // General path: compute O(K log K) LIS anchors on matched old indices (zero alloc).
                let _lis_len = scratch.lis.compute(&scratch.new_to_old);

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
                for pos in 0..count {
                    let old_idx = scratch.new_to_old[pos];
                    if old_idx != usize::MAX
                        && let Some(row) = scratch.old_slots[old_idx].take()
                    {
                        scratch.next_children.push(RegionChild::Group(row.region));
                        rows.push(row);
                    } else if let Some(next_item) = scratch.new_items[pos].take()
                        && let Some(child_scope) = create_child_scope(parent_scope)
                    {
                        let Some(key) = scratch.dedup_keys[pos].take() else {
                            cx.dispose_scope(child_scope);
                            continue;
                        };
                        let sig = LocalSignal::new_in_scope(child_scope, next_item);
                        let read_sig = sig.read_only();
                        let row_region = mount_detached_row(
                            cx,
                            parent,
                            list_region,
                            child_scope,
                            || (render_row)(read_sig),
                            |cx| {
                                restore_remaining_and_commit(
                                    cx,
                                    list_region,
                                    rows,
                                    scratch,
                                    |r| r.region,
                                );
                            },
                        );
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
                if !plan_items(&items, &rows, &mut scratch) {
                    commit_items(cx, &mut rows, &mut scratch);
                }
            }
            reactive_each => {
                create_effect_with_payload_in_scope(parent_scope, move |payload| {
                    let all_in_place =
                        reactive_each.with(|items| plan_items(items, &rows, &mut scratch));
                    if !all_in_place {
                        untrack(|| {
                            let _ = with_mount_cx(payload, |cx| {
                                commit_items(cx, &mut rows, &mut scratch);
                            });
                        });
                    }
                    scratch.new_items.clear();
                });
            }
        }
    }
}

