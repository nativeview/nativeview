//! [`RetainSet`]: bounded LRU of hidden, suspended slots shared by every retaining container.

use core::hash::Hash;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::MemoryPressureLevel;
use nativeview_reactive::{dump_scope_subtree, set_scope_activity, ScopeActivity, ScopeId, Trigger};

use super::lru::LruMap;
use super::{KeepAlive, MemoryPressurePolicy, RetainPolicy};
use crate::context::MountCx;
use crate::region::{RegionChild, RegionId};
use crate::surface::on_memory_pressure_in_scope;

/// A mounted view a [`RetainSet`] can hide, suspend, show, and dispose.
pub trait RetainSlot {
    /// Scope suspended while hidden; its subtree is the snapshot root on eviction.
    fn scope(&self) -> ScopeId;
    /// Scope disposed on eviction (an ancestor of or equal to [`Self::scope`]).
    fn owner_scope(&self) -> ScopeId {
        self.scope()
    }
    /// Region holding the slot's nodes (freed on eviction).
    fn region(&self) -> RegionId;
    /// Presentation toggle run before suspending and after re-activating (wrapper styles).
    fn set_hidden(&self, _hidden: bool) {}
    /// Keep a background subscription live while retaining the same nodes and LRU rules.
    fn suspend_when_hidden(&self) -> bool {
        true
    }
}

/// Hidden slots of one container, keyed by `K`.
///
/// Hiding suspends a slot's scope; showing re-activates it, which runs every effect that became
/// dirty while hidden once. [`Self::trim`] evicts the least recently hidden slots beyond
/// [`RetainPolicy::max_hidden`] and on OS memory pressure; an evicted slot is disposed after its
/// `StateSlab` subtree is saved, and a slot mounted again under that key resumes from it via
/// [`Self::take_snapshot`].
///
/// With a pool region ([`Self::pooled`]) hidden slots are detached from the tree: their regions
/// sit in the inactive branch of a [`crate::region::Region::Switch`], which owns them (so they are
/// freed with the container) but contributes no nodes to the parent. Without a pool the container
/// keeps hidden slots in its children and hides them via [`RetainSlot::set_hidden`].
pub struct RetainSet<K, S> {
    policy: RetainPolicy,
    hidden: LruMap<K, S>,
    snapshots: LruMap<K, Vec<u8>>,
    pool: Option<RegionId>,
    pool_dirty: bool,
    pool_children: Vec<RegionChild>,
    pressure: Option<(Rc<Cell<Option<MemoryPressureLevel>>>, Trigger)>,
}

impl<K: Eq + Hash + Clone + 'static, S: RetainSlot> RetainSet<K, S> {
    /// Creates an empty set bounded by `policy`, subscribing `owner` to memory-pressure
    /// notifications unless the policy ignores them.
    pub fn new(owner: ScopeId, policy: RetainPolicy) -> Self {
        let pressure = (policy.memory_pressure != MemoryPressurePolicy::Ignore).then(|| {
            let pending = Rc::new(Cell::new(None::<MemoryPressureLevel>));
            let trigger = Trigger::new_in_scope(owner);
            let pending_cb = Rc::clone(&pending);
            on_memory_pressure_in_scope(owner, move |level| {
                let worst = match pending_cb.get() {
                    Some(prev) if (prev as u8) >= (level as u8) => prev,
                    _ => level,
                };
                pending_cb.set(Some(worst));
                trigger.notify();
            });
            (pending, trigger)
        });
        Self {
            policy,
            hidden: LruMap::new(),
            snapshots: LruMap::new(),
            pool: None,
            pool_dirty: false,
            pool_children: Vec::new(),
            pressure,
        }
    }

    /// Parks hidden slot regions in `pool` (an inactive switch branch) so they leave the tree.
    #[must_use]
    pub fn pooled(mut self, pool: RegionId) -> Self {
        self.pool = Some(pool);
        self
    }

    /// The policy bounding this set.
    #[inline]
    pub fn policy(&self) -> RetainPolicy {
        self.policy
    }

    /// Number of hidden slots.
    #[inline]
    pub fn len(&self) -> usize {
        self.hidden.len()
    }

    /// Whether no slot is hidden.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.hidden.len() == 0
    }

    /// Whether `key` is hidden here.
    #[inline]
    pub fn contains(&self, key: &K) -> bool {
        self.hidden.contains(key)
    }

    /// Hidden slots, least recently hidden first, pinned slots last.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &S)> {
        self.hidden.iter()
    }

    /// Hides and suspends `slot` under `key`, or disposes it at once for [`KeepAlive::Unmount`].
    /// Capacity is enforced by the next [`Self::trim`].
    pub fn hide(&mut self, cx: &mut MountCx<'_>, key: K, slot: S, keep: KeepAlive) {
        if keep == KeepAlive::Unmount {
            self.dispose(cx, key, slot);
            return;
        }
        slot.set_hidden(true);
        if slot.suspend_when_hidden() {
            set_scope_activity(slot.scope(), ScopeActivity::Suspended);
        }
        self.pool_dirty |= self.pool.is_some();
        if let Some(stale) = self.hidden.insert(key, slot, keep == KeepAlive::Pin) {
            self.discard(cx, stale);
        }
    }

    /// Removes the slot hidden under `key`, re-activating it.
    pub fn show(&mut self, key: &K) -> Option<S> {
        let slot = self.hidden.remove(key)?;
        self.pool_dirty |= self.pool.is_some();
        if slot.suspend_when_hidden() {
            set_scope_activity(slot.scope(), ScopeActivity::Active);
        }
        slot.set_hidden(false);
        Some(slot)
    }

    /// Takes the snapshot saved when the slot of `key` was evicted.
    #[inline]
    pub fn take_snapshot(&mut self, key: &K) -> Option<Vec<u8>> {
        if self.snapshots.len() == 0 {
            return None;
        }
        self.snapshots.remove(key)
    }

    /// Reads the snapshot saved for `key` without consuming it.
    #[inline]
    pub fn snapshot(&self, key: &K) -> Option<&[u8]> {
        self.snapshots.get(key).map(Vec::as_slice)
    }

    /// Saves `slot`'s `StateSlab` subtree under `key` (when the policy keeps snapshots) and
    /// disposes it.
    pub fn dispose(&mut self, cx: &mut MountCx<'_>, key: K, slot: S) {
        let cap = self.policy.max_snapshots;
        if cap > 0 {
            self.snapshots.insert(key, dump_scope_subtree(slot.scope()), false);
            while self.snapshots.len() > cap {
                self.snapshots.pop_oldest();
            }
        }
        self.discard(cx, slot);
    }

    /// Disposes `slot` without saving a snapshot.
    pub fn discard(&mut self, cx: &mut MountCx<'_>, slot: S) {
        cx.dispose_scope(slot.owner_scope());
        cx.regions_mut().free_region_subtree(slot.region());
    }

    /// Subscribes the running effect to memory-pressure notifications and returns the worst
    /// level received since the last call.
    #[inline]
    pub fn track_pressure(&self) -> Option<MemoryPressureLevel> {
        let (pending, trigger) = self.pressure.as_ref()?;
        trigger.track();
        pending.take()
    }

    /// Disposes hidden slots for which `keep` returns `false`.
    pub fn evict_where(&mut self, cx: &mut MountCx<'_>, keep: impl FnMut(&K, &S) -> bool) {
        let mut doomed = Vec::new();
        self.hidden.drain_where(keep, &mut doomed);
        if doomed.is_empty() {
            return;
        }
        self.pool_dirty |= self.pool.is_some();
        for (key, slot) in doomed {
            self.dispose(cx, key, slot);
        }
    }

    /// Evicts the least recently hidden slots beyond [`RetainPolicy::max_hidden`], then the share
    /// `pressure` calls for, and re-parks hidden regions in the pool.
    pub fn trim(&mut self, cx: &mut MountCx<'_>, pressure: Option<MemoryPressureLevel>) {
        let over = self.hidden.unpinned().saturating_sub(self.policy.max_hidden);
        let relieve = pressure.map_or(0, |level| {
            let left = self.hidden.unpinned() - over;
            self.policy.memory_pressure.evict_count(level, left)
        });
        for _ in 0..over + relieve {
            let Some((key, slot)) = self.hidden.pop_oldest() else {
                break;
            };
            self.pool_dirty |= self.pool.is_some();
            self.dispose(cx, key, slot);
        }
        self.sync_pool(cx);
    }

    /// Re-parks every hidden region in the pool after slots were hidden, shown, or evicted.
    pub fn sync_pool(&mut self, cx: &mut MountCx<'_>) {
        let Some(pool) = self.pool else { return };
        if !self.pool_dirty {
            return;
        }
        self.pool_dirty = false;
        self.pool_children.clear();
        self.pool_children
            .extend(self.hidden.iter().map(|(_, slot)| RegionChild::Group(slot.region())));
        cx.regions_mut().replace_group_children(pool, &self.pool_children);
    }
}
