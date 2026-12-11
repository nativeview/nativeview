//! Zero-per-row-signal keyed list reconciler ([`ForKeyed`]) with O(K log K) LIS anchors,
//! pure-append fast path, and zero-`Vec`-clone reactive slice borrowing.

use core::hash::Hash;
use core::marker::PhantomData;
use core::ops::Range;

use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id, try_use_context,
    untrack, ErrorContext, ReadSignal, ScopeId,
};

use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::prop::{IntoProp, Prop};
use crate::region::{RegionChild, RegionId};
use crate::view::View;

use super::list::{
    mount_detached_row, restore_remaining_and_commit, row_faulted_or_boundary_tripped, ForScratch,
};
use super::range::ForKeyedRange;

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

    /// Signal-backed variant borrowing `&[K]` with zero `Vec<K>` clone during reconciliation.
    #[inline]
    pub fn from_signal(each: impl Into<ReadSignal<Vec<K>>>, render_row: VF) -> Self {
        Self {
            each: Prop::Signal(each.into()),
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

        // Phase 1 (borrowing `&[K]`): deduplicate keys, match old rows, and stage ONLY newly
        // inserted keys in `scratch.dedup_keys` before releasing the source signal's `ReadGuard`.
        let plan_keys = move |keys: &[K],
                              rows: &[KeyedRow<K>],
                              scratch: &mut ForScratch<K, KeyedRow<K>>|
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
                    scratch.dedup_keys.push(None);
                } else {
                    scratch.new_to_old.push(usize::MAX);
                    scratch.dedup_keys.push(Some(key.clone()));
                }
            }

            let old_len = rows.len();
            scratch.dedup_indices.len() == old_len
                && scratch
                    .new_to_old
                    .iter()
                    .enumerate()
                    .all(|(i, &old_idx)| old_idx == i)
        };

        // Phase 2 (after `ReadGuard` drop): dispose/mount/reorder with zero `BorrowConflict`.
        let commit_keys =
            move |cx: &mut MountCx<'_>,
                  rows: &mut Vec<KeyedRow<K>>,
                  scratch: &mut ForScratch<K, KeyedRow<K>>| {
                let old_len = rows.len();
                let count = scratch.dedup_indices.len();
                let pure_append = count > old_len
                    && scratch.new_to_old[..old_len]
                        .iter()
                        .enumerate()
                        .all(|(i, &old_idx)| old_idx == i);
                if pure_append {
                    scratch.next_children.clear();
                    for pos in old_len..count {
                        let Some(key) = scratch.dedup_keys[pos].take() else {
                            continue;
                        };
                        if let Some(child_scope) = create_child_scope(parent_scope) {
                            let row_region = mount_detached_row(
                                cx,
                                parent,
                                list_region,
                                child_scope,
                                || (render_row)(key.clone()),
                                |cx| {
                                    cx.regions
                                        .append_group_children(list_region, &scratch.next_children);
                                },
                            );
                            scratch.next_children.push(RegionChild::Group(row_region));
                            rows.push(KeyedRow {
                                key,
                                scope: child_scope,
                                region: row_region,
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

                let _lis_len = scratch.lis.compute(&scratch.new_to_old);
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
                for pos in 0..count {
                    let old_idx = scratch.new_to_old[pos];
                    if old_idx != usize::MAX
                        && let Some(row) = scratch.old_slots[old_idx].take()
                    {
                        scratch.next_children.push(RegionChild::Group(row.region));
                        rows.push(row);
                    } else if let Some(key) = scratch.dedup_keys[pos].take()
                        && let Some(child_scope) = create_child_scope(parent_scope)
                    {
                        let row_region = mount_detached_row(
                            cx,
                            parent,
                            list_region,
                            child_scope,
                            || (render_row)(key.clone()),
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
                if !plan_keys(&keys, &rows, &mut scratch) {
                    commit_keys(cx, &mut rows, &mut scratch);
                }
            }
            reactive_each => {
                create_effect_with_payload_in_scope(parent_scope, move |payload| {
                    let all_in_place =
                        reactive_each.with(|keys| plan_keys(keys, &rows, &mut scratch));
                    if !all_in_place {
                        untrack(|| {
                            let _ = with_mount_cx(payload, |cx| {
                                commit_keys(cx, &mut rows, &mut scratch);
                            });
                        });
                    }
                });
            }
        }
    }
}
