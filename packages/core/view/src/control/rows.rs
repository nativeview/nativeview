//! Shared keyed-row reconciler behind [`super::For`] and [`super::ForKeyed`]: duplicate-key
//! deduplication, reusable zero-alloc steady-state scratch buffers, panic/fault-safe row
//! mounting, and opt-in retention of rows that leave the list (never instantiated for
//! non-retaining lists).

use core::hash::Hash;
use core::panic::Location;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use nativeview_abi::MemoryPressureLevel;
use nativeview_reactive::{
    ErrorContext, ScopeId, create_child_scope_at, create_effect_with_payload_in_scope,
    create_keyed_child_scope, current_scope_id, in_scope, is_scope_faulted, try_use_context,
    untrack, with_scope_snapshot,
};
use nativeview_store::TokenPaletteId;
use rustc_hash::FxHashMap;

use super::hash_scope_key;
use super::retain::{KeepAlive, RetainPolicy, RetainSet, RetainSlot};
use crate::context::{ChildTarget, MountCx, with_mount_cx};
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

/// Type-erased retention store constructed ONLY when `.retain(policy)` is called, so the 99% of
/// keyed lists without retention never monomorphize `RetainSet` or `LruMap`.
pub(super) trait ErasedRowRetain<K, X> {
    fn track_pressure(&self) -> Option<MemoryPressureLevel>;
    fn show(&mut self, key: &K) -> Option<Row<K, X>>;
    fn take_snapshot(&mut self, key: &K) -> Option<Vec<u8>>;
    fn hide(&mut self, cx: &mut MountCx<'_>, key: K, row: Row<K, X>);
    fn trim(&mut self, cx: &mut MountCx<'_>, pressure: Option<MemoryPressureLevel>);
}

impl<K: Eq + Hash + Clone + 'static, X> ErasedRowRetain<K, X> for RetainSet<K, Row<K, X>> {
    fn track_pressure(&self) -> Option<MemoryPressureLevel> {
        RetainSet::track_pressure(self)
    }

    fn show(&mut self, key: &K) -> Option<Row<K, X>> {
        RetainSet::show(self, key)
    }

    fn take_snapshot(&mut self, key: &K) -> Option<Vec<u8>> {
        RetainSet::take_snapshot(self, key)
    }

    fn hide(&mut self, cx: &mut MountCx<'_>, key: K, row: Row<K, X>) {
        RetainSet::hide(self, cx, key, row, KeepAlive::Inherit);
    }

    fn trim(&mut self, cx: &mut MountCx<'_>, pressure: Option<MemoryPressureLevel>) {
        RetainSet::trim(self, cx, pressure);
    }
}

/// Lazy factory creating a boxed [`ErasedRowRetain`] when `.retain(policy)` was configured.
pub(super) type RetainFactory<K, X> =
    Box<dyn FnOnce(ScopeId, RegionId) -> Box<dyn ErasedRowRetain<K, X>>>;

/// Constructs a [`RetainFactory`] for `policy` (called only from `.retain(policy)`).
pub(super) fn make_retain_factory<K: Eq + Hash + Clone + 'static, X: 'static>(
    policy: RetainPolicy,
) -> RetainFactory<K, X> {
    Box::new(move |parent_scope, pool| {
        Box::new(RetainSet::<K, Row<K, X>>::new(parent_scope, policy).pooled(pool))
    })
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

/// Non-generic core state & reconciliation driver shared by every [`KeyedRows<K, Item, X>`].
struct KeyedCore {
    used_old: Vec<bool>,
    new_to_old: Vec<usize>,
    next_children: Vec<RegionChild>,
    pressure: Option<MemoryPressureLevel>,
    token_palette: Option<TokenPaletteId>,
    list_region: RegionId,
    list_scope: ScopeId,
    enclosing_error: Option<ErrorContext>,
}

/// Type-erased row operations bridging typed `KeyedRows` storage to non-generic [`KeyedCore::commit`].
trait CommitOps {
    fn old_len(&self) -> usize;
    fn move_live_to_old_slots(&mut self);
    fn release_old_slot(&mut self, cx: &mut MountCx<'_>, old_idx: usize);
    fn take_old_slot_to_live(&mut self, old_idx: usize) -> Option<RegionId>;
    fn restore_remaining(&mut self, next_children: &mut Vec<RegionChild>);
    fn try_reuse_retained(&mut self, pos: usize) -> Option<RegionId>;
    fn has_staged(&self, pos: usize) -> bool;
    fn staged_key_hash(&self, pos: usize) -> Option<u64>;
    fn take_snapshot(&mut self, pos: usize) -> Option<Vec<u8>>;
    fn prepare_and_mount(
        &mut self,
        cx: &mut MountCx<'_>,
        pos: usize,
        scope: ScopeId,
        region: RegionId,
        palette: Option<TokenPaletteId>,
        snapshot: Option<Vec<u8>>,
    ) -> Result<bool, Box<dyn core::any::Any + Send>>;
    fn finish_retain(&mut self, cx: &mut MountCx<'_>, pressure: Option<MemoryPressureLevel>);
}

impl KeyedCore {
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    fn new(
        cx: &mut MountCx<'_>,
        target: &mut ChildTarget<'_>,
        place: &'static Location<'static>,
        has_retain: bool,
    ) -> Option<(Self, Option<RegionId>)> {
        let parent_scope = current_scope_id();
        let list_scope = create_child_scope_at(parent_scope, place)?;
        let (list_region, pool) = if has_retain {
            let (_, [list_region, pool]) = target.push_switch(cx, 0);
            (list_region, Some(pool))
        } else {
            (target.push_group(cx), None)
        };
        Some((
            Self {
                used_old: Vec::new(),
                new_to_old: Vec::new(),
                next_children: Vec::new(),
                pressure: None,
                token_palette: target.token_palette(),
                list_region,
                list_scope,
                enclosing_error: try_use_context::<ErrorContext>(),
            },
            pool,
        ))
    }

    #[cfg_attr(target_arch = "wasm32", inline(never))]
    fn begin_plan(&mut self, row_count: usize) {
        self.used_old.clear();
        self.used_old.resize(row_count, false);
        self.new_to_old.clear();
    }

    #[cfg_attr(target_arch = "wasm32", inline(never))]
    fn in_place(&self, row_count: usize) -> bool {
        self.new_to_old.len() == row_count
            && self.new_to_old.iter().enumerate().all(|(i, &old)| old == i)
    }

    #[cfg_attr(target_arch = "wasm32", inline(never))]
    fn commit(&mut self, cx: &mut MountCx<'_>, ops: &mut dyn CommitOps) {
        let old_len = ops.old_len();
        let count = self.new_to_old.len();
        let pure_append = count > old_len
            && self.new_to_old[..old_len]
                .iter()
                .enumerate()
                .all(|(i, &old)| old == i);
        self.next_children.clear();

        if pure_append {
            for pos in old_len..count {
                let Some((region, faulted)) = self.acquire(cx, pos, ops, true) else {
                    continue;
                };
                self.next_children.push(RegionChild::Group(region));
                if faulted {
                    break;
                }
            }
            cx.regions
                .append_group_children(self.list_region, &self.next_children);
            self.finish(cx, ops);
            return;
        }

        ops.move_live_to_old_slots();

        for (old_idx, &used) in self.used_old.iter().enumerate() {
            if !used {
                ops.release_old_slot(cx, old_idx);
            }
        }

        for pos in 0..count {
            let old_idx = self.new_to_old[pos];
            if old_idx != usize::MAX
                && let Some(region) = ops.take_old_slot_to_live(old_idx)
            {
                self.next_children.push(RegionChild::Group(region));
            } else if let Some((region, faulted)) = self.acquire(cx, pos, ops, false) {
                self.next_children.push(RegionChild::Group(region));
                if faulted {
                    ops.restore_remaining(&mut self.next_children);
                    break;
                }
            }
        }

        cx.regions
            .replace_group_children(self.list_region, &self.next_children);
        self.finish(cx, ops);
    }

    fn acquire(
        &mut self,
        cx: &mut MountCx<'_>,
        pos: usize,
        ops: &mut dyn CommitOps,
        appending: bool,
    ) -> Option<(RegionId, bool)> {
        if !ops.has_staged(pos) {
            return None;
        }
        if let Some(region) = ops.try_reuse_retained(pos) {
            return Some((region, false));
        }
        let snapshot = ops.take_snapshot(pos);
        let key_hash = ops.staged_key_hash(pos)?;
        let scope = create_keyed_child_scope(self.list_scope, key_hash)?;
        let region = cx.regions.create_detached_group(self.list_region);
        match ops.prepare_and_mount(cx, pos, scope, region, self.token_palette, snapshot) {
            Ok(_) => {
                let faulted = row_faulted_or_boundary_tripped(scope, &self.enclosing_error);
                Some((region, faulted))
            }
            Err(panic_payload) => {
                cx.dispose_scope(scope);
                cx.regions.free_region_subtree(region);
                if appending {
                    cx.regions
                        .append_group_children(self.list_region, &self.next_children);
                } else {
                    ops.restore_remaining(&mut self.next_children);
                    cx.regions
                        .replace_group_children(self.list_region, &self.next_children);
                }
                self.finish(cx, ops);
                resume_unwind(panic_payload);
            }
        }
    }

    fn finish(&mut self, cx: &mut MountCx<'_>, ops: &mut dyn CommitOps) {
        let pressure = self.pressure.take();
        ops.finish_retain(cx, pressure);
    }
}

/// Typed storage for [`KeyedRows`], separated from [`KeyedCore`] so `CommitOps` can borrow both
/// cleanly without duplicating reconciliation code.
struct KeyedStorage<K, Item, X> {
    rows: Vec<Row<K, X>>,
    old_index: FxHashMap<K, usize>,
    seen_keys: FxHashMap<K, ()>,
    new_keys: Vec<Option<K>>,
    new_items: Vec<Option<Item>>,
    old_slots: Vec<Option<Row<K, X>>>,
    retain: Option<Box<dyn ErasedRowRetain<K, X>>>,
}

struct TypedCommitOps<'a, K, Item, X, H> {
    storage: &'a mut KeyedStorage<K, Item, X>,
    hooks: &'a H,
}

impl<K, Item, X, H> CommitOps for TypedCommitOps<'_, K, Item, X, H>
where
    K: Eq + Hash + Clone + 'static,
    H: RowHooks<K, Item, Extra = X>,
{
    fn old_len(&self) -> usize {
        self.storage.rows.len()
    }

    fn move_live_to_old_slots(&mut self) {
        self.storage.old_slots.clear();
        self.storage
            .old_slots
            .extend(self.storage.rows.drain(..).map(Some));
    }

    fn release_old_slot(&mut self, cx: &mut MountCx<'_>, old_idx: usize) {
        if let Some(removed) = self.storage.old_slots[old_idx].take() {
            match self.storage.retain.as_mut() {
                Some(retain) => retain.hide(cx, removed.key.clone(), removed),
                None => {
                    cx.dispose_scope(removed.scope);
                    cx.regions.free_region_subtree(removed.region);
                }
            }
        }
    }

    fn take_old_slot_to_live(&mut self, old_idx: usize) -> Option<RegionId> {
        let row = self.storage.old_slots[old_idx].take()?;
        let region = row.region;
        self.storage.rows.push(row);
        Some(region)
    }

    fn restore_remaining(&mut self, next_children: &mut Vec<RegionChild>) {
        for slot in &mut self.storage.old_slots {
            if let Some(rem) = slot.take() {
                next_children.push(RegionChild::Group(rem.region));
                self.storage.rows.push(rem);
            }
        }
    }

    fn has_staged(&self, pos: usize) -> bool {
        self.storage.new_keys[pos].is_some() && self.storage.new_items[pos].is_some()
    }

    fn staged_key_hash(&self, pos: usize) -> Option<u64> {
        self.storage.new_keys[pos].as_ref().map(hash_scope_key)
    }

    fn try_reuse_retained(&mut self, pos: usize) -> Option<RegionId> {
        let retain = self.storage.retain.as_mut()?;
        let key_ref = self.storage.new_keys[pos].as_ref()?;
        let row = retain.show(key_ref)?;
        let _ = self.storage.new_keys[pos].take();
        if let Some(item) = self.storage.new_items[pos].take() {
            self.hooks.reuse(&row.extra, item);
        }
        let region = row.region;
        self.storage.rows.push(row);
        Some(region)
    }

    fn take_snapshot(&mut self, pos: usize) -> Option<Vec<u8>> {
        let retain = self.storage.retain.as_mut()?;
        let key_ref = self.storage.new_keys[pos].as_ref()?;
        retain.take_snapshot(key_ref)
    }

    fn prepare_and_mount(
        &mut self,
        cx: &mut MountCx<'_>,
        pos: usize,
        scope: ScopeId,
        region: RegionId,
        palette: Option<TokenPaletteId>,
        snapshot: Option<Vec<u8>>,
    ) -> Result<bool, Box<dyn core::any::Any + Send>> {
        let key = self.storage.new_keys[pos].take().expect("staged key");
        let item = self.storage.new_items[pos].take().expect("staged item");
        let extra = self.hooks.prepare(scope, item);
        let hooks = self.hooks;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mount = || {
                let mut sub = ChildTarget::region(region, palette);
                hooks.render(&key, &extra).mount(cx, &mut sub);
            };
            match snapshot {
                Some(bytes) => {
                    let _ = with_scope_snapshot(scope, &bytes, mount);
                }
                None => in_scope(scope, mount),
            }
        }));
        outcome?;
        self.storage.rows.push(Row {
            key,
            scope,
            region,
            extra,
        });
        Ok(true)
    }

    fn finish_retain(&mut self, cx: &mut MountCx<'_>, pressure: Option<MemoryPressureLevel>) {
        if let Some(retain) = self.storage.retain.as_mut() {
            retain.trim(cx, pressure);
        }
    }
}

/// Rows of one keyed list plus the scratch buffers of its two-phase reconciliation.
pub(super) struct KeyedRows<K, Item, X> {
    core: KeyedCore,
    storage: KeyedStorage<K, Item, X>,
}

impl<K: Eq + Hash + Clone + 'static, Item, X> KeyedRows<K, Item, X> {
    pub(super) fn new(
        cx: &mut MountCx<'_>,
        target: &mut ChildTarget<'_>,
        place: &'static Location<'static>,
        retain_factory: Option<RetainFactory<K, X>>,
    ) -> Option<Self> {
        let (core, pool) = KeyedCore::new(cx, target, place, retain_factory.is_some())?;
        let retain = match (retain_factory, pool) {
            (Some(factory), Some(pool)) => Some(factory(core.list_scope, pool)),
            _ => None,
        };
        Some(Self {
            core,
            storage: KeyedStorage {
                rows: Vec::new(),
                old_index: FxHashMap::default(),
                seen_keys: FxHashMap::default(),
                new_keys: Vec::new(),
                new_items: Vec::new(),
                old_slots: Vec::new(),
                retain,
            },
        })
    }

    #[inline]
    pub(super) fn row(&self, idx: usize) -> &Row<K, X> {
        &self.storage.rows[idx]
    }

    pub(super) fn begin_plan(&mut self) {
        self.storage.old_index.clear();
        for (idx, row) in self.storage.rows.iter().enumerate() {
            self.storage.old_index.insert(row.key.clone(), idx);
        }
        self.storage.seen_keys.clear();
        self.storage.new_keys.clear();
        self.storage.new_items.clear();
        self.core.begin_plan(self.storage.rows.len());
    }

    pub(super) fn stage(&mut self, item_idx: usize, key: K, item: impl FnOnce() -> Item) -> Staged {
        if self.storage.seen_keys.insert(key.clone(), ()).is_some() {
            #[cfg(debug_assertions)]
            eprintln!("nativeview-view: duplicate key in keyed list skipped (index {item_idx})");
            #[cfg(not(debug_assertions))]
            let _ = item_idx;
            return Staged::Duplicate;
        }
        if let Some(&old_idx) = self.storage.old_index.get(&key) {
            self.core.used_old[old_idx] = true;
            self.core.new_to_old.push(old_idx);
            self.storage.new_keys.push(None);
            self.storage.new_items.push(None);
            Staged::Matched(old_idx)
        } else {
            self.core.new_to_old.push(usize::MAX);
            self.storage.new_keys.push(Some(key));
            self.storage.new_items.push(Some(item()));
            Staged::New
        }
    }

    #[inline]
    pub(super) fn in_place(&self) -> bool {
        self.core.in_place(self.storage.rows.len())
    }

    pub(super) fn commit<H>(&mut self, cx: &mut MountCx<'_>, hooks: &H)
    where
        H: RowHooks<K, Item, Extra = X>,
    {
        let mut ops = TypedCommitOps {
            storage: &mut self.storage,
            hooks,
        };
        self.core.commit(cx, &mut ops);
    }

    fn finish<H>(&mut self, cx: &mut MountCx<'_>, hooks: &H)
    where
        H: RowHooks<K, Item, Extra = X>,
    {
        let mut ops = TypedCommitOps {
            storage: &mut self.storage,
            hooks,
        };
        self.core.finish(cx, &mut ops);
    }
}

/// Mounts a keyed list over `each`: `plan` stages the current items (Phase 1, while the source
/// is borrowed) and `hooks` build rows in Phase 2.
pub(super) fn mount_keyed<T, K, Item, H>(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    place: &'static Location<'static>,
    each: Prop<Vec<T>>,
    retain: Option<RetainFactory<K, H::Extra>>,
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
            let Some(mut rows) = KeyedRows::new(cx, target, place, None) else {
                return;
            };
            rows.begin_plan();
            plan(&mut rows, &items);
            if !rows.in_place() {
                rows.commit(cx, &hooks);
            }
        }
        reactive_each => {
            let Some(mut rows) = KeyedRows::new(cx, target, place, retain) else {
                return;
            };
            let list_scope = rows.core.list_scope;
            create_effect_with_payload_in_scope(list_scope, move |payload| {
                rows.core.pressure = rows
                    .storage
                    .retain
                    .as_ref()
                    .and_then(|r| r.track_pressure());
                let in_place = reactive_each.with(|items| {
                    rows.begin_plan();
                    plan(&mut rows, items);
                    rows.in_place()
                });
                if !in_place || rows.core.pressure.is_some() {
                    untrack(|| {
                        let _ = with_mount_cx(payload, |cx| {
                            if in_place {
                                rows.finish(cx, &hooks);
                            } else {
                                rows.commit(cx, &hooks);
                            }
                        });
                    });
                }
                rows.storage.new_items.clear();
            });
        }
    }
}
