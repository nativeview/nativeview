//! Shared keyed-row reconciler behind [`super::For`] and [`super::ForKeyed`]: duplicate-key
//! deduplication, reusable zero-alloc steady-state scratch buffers, panic/fault-safe row
//! mounting, and optional retention of rows that leave the list.

use core::hash::Hash;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use nativeview_abi::MemoryPressureLevel;
use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id, in_scope,
    is_scope_faulted, try_use_context, untrack, with_scope_snapshot, ErrorContext, ScopeId,
};
use nativeview_store::{NodeId, TokenPaletteId};
use rustc_hash::FxHashMap;

use super::retain::{KeepAlive, RetainPolicy, RetainSet, RetainSlot};
use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::prop::Prop;
use crate::region::{RegionChild, RegionId};
use crate::view::View;

/// One mounted list row: its key, scope, region, and per-list `extra` state.
pub(super) struct Row<K, X = ()> {
    pub(super) key: K,
    pub(super) scope: ScopeId,
    pub(super) region: RegionId,
    pub(super) extra: X,
}

impl<K, X> RetainSlot for Row<K, X> {
    #[inline]
    fn scope(&self) -> ScopeId {
        self.scope
    }

    #[inline]
    fn region(&self) -> RegionId {
        self.region
    }
}

/// How a list builds, renders, and reuses its rows.
pub(super) trait RowHooks<K, Item> {
    /// Per-row state created in the row scope before rendering.
    type Extra;
    /// Row view.
    type View: View;
    /// Creates the row state for a newly mounted row.
    fn prepare(&self, scope: ScopeId, item: Item) -> Self::Extra;
    /// Renders the row view.
    fn render(&self, key: &K, extra: &Self::Extra) -> Self::View;
    /// Updates a retained row re-entering the list with its current `item`.
    fn reuse(&self, extra: &Self::Extra, item: Item);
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

/// Outcome of [`KeyedRows::stage`] for one source item.
pub(super) enum Staged {
    /// Key already seen in this batch; the item is skipped.
    Duplicate,
    /// Key matches the live row at this index (update it in place).
    Matched(usize),
    /// Key is new to the list.
    New,
}

/// Rows of one keyed list plus the scratch buffers of its two-phase reconciliation.
///
/// Phase 1 ([`Self::begin_plan`] / [`Self::stage`]) runs while the source slice is borrowed and
/// stages only new items. Phase 2 ([`Self::commit`]) runs after the source borrow is released, so
/// row cleanup and rendering may write back to the source signal.
pub(super) struct KeyedRows<K, Item, X> {
    rows: Vec<Row<K, X>>,
    old_index: FxHashMap<K, usize>,
    seen_keys: FxHashMap<K, ()>,
    used_old: Vec<bool>,
    new_to_old: Vec<usize>,
    new_keys: Vec<Option<K>>,
    new_items: Vec<Option<Item>>,
    old_slots: Vec<Option<Row<K, X>>>,
    next_children: Vec<RegionChild>,
    retain: Option<RetainSet<K, Row<K, X>>>,
    pressure: Option<MemoryPressureLevel>,
    parent: NodeId,
    token_palette: Option<TokenPaletteId>,
    list_region: RegionId,
    parent_scope: ScopeId,
    enclosing_error: Option<ErrorContext>,
}

impl<K: Eq + Hash + Clone + 'static, Item, X> KeyedRows<K, Item, X> {
    /// Allocates the list region under `target`. With `retain`, the list sits in the active
    /// branch of a switch whose inactive branch parks hidden rows.
    pub(super) fn new(
        cx: &mut MountCx<'_>,
        target: &mut ChildTarget<'_>,
        retain: Option<RetainPolicy>,
    ) -> Self {
        let parent_scope = current_scope_id();
        let (list_region, retain) = match retain {
            Some(policy) => {
                let (_, [list_region, pool]) = target.push_switch(cx, 0);
                let set = RetainSet::new(parent_scope, policy).pooled(pool);
                (list_region, Some(set))
            }
            None => (target.push_group(cx), None),
        };
        Self {
            rows: Vec::new(),
            old_index: FxHashMap::default(),
            seen_keys: FxHashMap::default(),
            used_old: Vec::new(),
            new_to_old: Vec::new(),
            new_keys: Vec::new(),
            new_items: Vec::new(),
            old_slots: Vec::new(),
            next_children: Vec::new(),
            retain,
            pressure: None,
            parent: target.parent(),
            token_palette: target.token_palette(),
            list_region,
            parent_scope,
            enclosing_error: try_use_context::<ErrorContext>(),
        }
    }

    /// Live row at `idx` (in list order).
    #[inline]
    pub(super) fn row(&self, idx: usize) -> &Row<K, X> {
        &self.rows[idx]
    }

    /// Resets the scratch buffers and indexes the live rows by key.
    pub(super) fn begin_plan(&mut self) {
        self.old_index.clear();
        for (idx, row) in self.rows.iter().enumerate() {
            self.old_index.insert(row.key.clone(), idx);
        }
        self.seen_keys.clear();
        self.used_old.clear();
        self.used_old.resize(self.rows.len(), false);
        self.new_to_old.clear();
        self.new_keys.clear();
        self.new_items.clear();
    }

    /// Stages the source item at `item_idx` with `key`, cloning it via `item` only when new.
    pub(super) fn stage(&mut self, item_idx: usize, key: K, item: impl FnOnce() -> Item) -> Staged {
        if self.seen_keys.insert(key.clone(), ()).is_some() {
            #[cfg(debug_assertions)]
            eprintln!("nativeview-view: duplicate key in keyed list skipped (index {item_idx})");
            #[cfg(not(debug_assertions))]
            let _ = item_idx;
            return Staged::Duplicate;
        }
        if let Some(&old_idx) = self.old_index.get(&key) {
            self.used_old[old_idx] = true;
            self.new_to_old.push(old_idx);
            self.new_keys.push(None);
            self.new_items.push(None);
            Staged::Matched(old_idx)
        } else {
            self.new_to_old.push(usize::MAX);
            self.new_keys.push(Some(key));
            self.new_items.push(Some(item()));
            Staged::New
        }
    }

    /// Whether the staged batch keeps every live row at its index (Phase 2 can be skipped).
    pub(super) fn in_place(&self) -> bool {
        self.new_to_old.len() == self.rows.len()
            && self.new_to_old.iter().enumerate().all(|(i, &old)| old == i)
    }

    /// Mounts, reuses, moves, hides, and disposes rows to match the staged batch.
    pub(super) fn commit<H>(&mut self, cx: &mut MountCx<'_>, hooks: &H)
    where
        H: RowHooks<K, Item, Extra = X>,
    {
        let old_len = self.rows.len();
        let count = self.new_to_old.len();
        let pure_append = count > old_len
            && self.new_to_old[..old_len]
                .iter()
                .enumerate()
                .all(|(i, &old)| old == i);
        self.next_children.clear();

        if pure_append {
            // Existing rows stay at `0..old_len`; only the tail is added.
            for pos in old_len..count {
                let Some((row, faulted)) = self.acquire(cx, pos, hooks, true) else {
                    continue;
                };
                self.next_children.push(RegionChild::Group(row.region));
                self.rows.push(row);
                if faulted {
                    break;
                }
            }
            cx.regions
                .append_group_children(self.list_region, &self.next_children);
            self.finish(cx);
            return;
        }

        // Move old rows into reusable `Option` slots (0 heap allocations in steady state).
        self.old_slots.clear();
        self.old_slots.extend(self.rows.drain(..).map(Some));

        // Release removed rows in deterministic old order (never iterating the hash map).
        for old_idx in 0..self.used_old.len() {
            if !self.used_old[old_idx]
                && let Some(removed) = self.old_slots[old_idx].take()
            {
                self.release(cx, removed);
            }
        }

        for pos in 0..count {
            let old_idx = self.new_to_old[pos];
            if old_idx != usize::MAX
                && let Some(row) = self.old_slots[old_idx].take()
            {
                self.next_children.push(RegionChild::Group(row.region));
                self.rows.push(row);
            } else if let Some((row, faulted)) = self.acquire(cx, pos, hooks, false) {
                self.next_children.push(RegionChild::Group(row.region));
                self.rows.push(row);
                if faulted {
                    self.restore_remaining();
                    break;
                }
            }
        }

        cx.regions
            .replace_group_children(self.list_region, &self.next_children);
        self.finish(cx);
    }

    /// Re-shows the retained row of staged position `pos` or mounts a new one. Returns the row
    /// and whether mounting it faulted or tripped the enclosing error boundary.
    fn acquire<H>(
        &mut self,
        cx: &mut MountCx<'_>,
        pos: usize,
        hooks: &H,
        appending: bool,
    ) -> Option<(Row<K, X>, bool)>
    where
        H: RowHooks<K, Item, Extra = X>,
    {
        let key = self.new_keys[pos].take()?;
        let item = self.new_items[pos].take()?;
        let snapshot = match self.retain.as_mut() {
            Some(retain) => {
                if let Some(row) = retain.show(&key) {
                    hooks.reuse(&row.extra, item);
                    return Some((row, false));
                }
                retain.take_snapshot(&key)
            }
            None => None,
        };

        let scope = create_child_scope(self.parent_scope)?;
        let extra = hooks.prepare(scope, item);
        let region = cx.regions.create_detached_group(self.parent, self.list_region);
        let parent = self.parent;
        let palette = self.token_palette;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mount = || {
                let mut sub = ChildTarget::region(parent, region, palette);
                hooks.render(&key, &extra).mount(cx, &mut sub);
            };
            match snapshot {
                Some(bytes) => {
                    let _ = with_scope_snapshot(scope, &bytes, mount);
                }
                None => in_scope(scope, mount),
            }
        }));
        if let Err(panic_payload) = outcome {
            cx.dispose_scope(scope);
            cx.regions.free_region_subtree(region);
            if appending {
                cx.regions
                    .append_group_children(self.list_region, &self.next_children);
            } else {
                self.restore_remaining();
                cx.regions
                    .replace_group_children(self.list_region, &self.next_children);
            }
            self.finish(cx);
            resume_unwind(panic_payload);
        }
        let faulted = row_faulted_or_boundary_tripped(scope, &self.enclosing_error);
        Some((
            Row {
                key,
                scope,
                region,
                extra,
            },
            faulted,
        ))
    }

    /// Hides (with retention) or disposes a row that left the list.
    fn release(&mut self, cx: &mut MountCx<'_>, row: Row<K, X>) {
        match self.retain.as_mut() {
            Some(retain) => retain.hide(cx, row.key.clone(), row, KeepAlive::Inherit),
            None => {
                cx.dispose_scope(row.scope);
                cx.regions.free_region_subtree(row.region);
            }
        }
    }

    /// Moves rows still parked in `old_slots` back into `rows` after a mid-loop fault or panic
    /// so neither scopes nor regions leak or dangle.
    fn restore_remaining(&mut self) {
        for slot in &mut self.old_slots {
            if let Some(rem) = slot.take() {
                self.next_children.push(RegionChild::Group(rem.region));
                self.rows.push(rem);
            }
        }
    }

    /// Enforces the retention bounds (including pending memory pressure) after a commit.
    fn finish(&mut self, cx: &mut MountCx<'_>) {
        let pressure = self.pressure.take();
        if let Some(retain) = self.retain.as_mut() {
            retain.trim(cx, pressure);
        }
    }
}

/// Mounts a keyed list over `each`: `plan` stages the current items (Phase 1, while the source
/// is borrowed) and `hooks` build rows in Phase 2. Static sources reconcile once; reactive ones
/// re-run on every change (and on memory pressure while retaining).
pub(super) fn mount_keyed<T, K, Item, H>(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    each: Prop<Vec<T>>,
    retain: Option<RetainPolicy>,
    mut plan: impl FnMut(&mut KeyedRows<K, Item, H::Extra>, &[T]) + 'static,
    hooks: H,
) where
    T: 'static,
    K: Eq + Hash + Clone + 'static,
    Item: 'static,
    H: RowHooks<K, Item> + 'static,
    H::Extra: 'static,
{
    match each {
        Prop::Static(items) => {
            let mut rows = KeyedRows::new(cx, target, None);
            rows.begin_plan();
            plan(&mut rows, &items);
            if !rows.in_place() {
                rows.commit(cx, &hooks);
            }
        }
        reactive_each => {
            let mut rows = KeyedRows::new(cx, target, retain);
            let parent_scope = rows.parent_scope;
            create_effect_with_payload_in_scope(parent_scope, move |payload| {
                rows.pressure = rows.retain.as_ref().and_then(|r| r.track_pressure());
                let in_place = reactive_each.with(|items| {
                    rows.begin_plan();
                    plan(&mut rows, items);
                    rows.in_place()
                });
                if !in_place || rows.pressure.is_some() {
                    untrack(|| {
                        let _ = with_mount_cx(payload, |cx| {
                            if in_place {
                                rows.finish(cx);
                            } else {
                                rows.commit(cx, &hooks);
                            }
                        });
                    });
                }
                rows.new_items.clear();
            });
        }
    }
}
