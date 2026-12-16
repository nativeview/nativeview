//! Stable-slot, priority-ordered, deadline-aware [`FrameTickRegistry`].

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_abi::{NvLayoutRect, NvScrollContainer, NvScrollOffset};
use nativeview_store::{ChangeSet, NodeStore, Transaction};

use super::slots::{HookSlot, MonotonicMs, OverflowState, SlotBitMask};
use super::{FrameTickHook, FrameWaker, SlotWaker, TickDemand, TickHookId, TickPriority};

/// Stable-slot, priority-ordered registry of [`FrameTickHook`] participants with O(1) idle and
/// future-deadline checks and zero steady-state allocations.
///
/// Slot indices are monotonically assigned and never shifted on priority insert or removal so
/// external [`SlotWaker`] handles always address their exact slot (wakes for removed slots are
/// masked out via `live_mask`).
pub struct FrameTickRegistry {
    pub(super) slots: Vec<Option<HookSlot>>,
    /// Live slot indices sorted by `(priority ASC, id ASC)`.
    pub(super) order: Vec<usize>,
    next_id: TickHookId,
    /// Bit `i` (`i < 64`) is set iff `slots[i]` holds a live hook.
    live_mask: SlotBitMask,
    /// Bit `i` (`i < 64`) is set while slot `i` demands [`TickDemand::NextFrame`].
    active_mask: SlotBitMask,
    /// Bit `i` (`i < 64`) is set while slot `i` is waiting on `deadlines_ms[i]`.
    timed_mask: SlotBitMask,
    /// Monotonic deadlines (`now_ms.saturating_add(delay_ms)`) for timed slots `< 64`.
    deadlines_ms: [MonotonicMs; 64],
    /// Minimum deadline across all timed slots (`< 64` and overflow); `None` when no timed slot is armed.
    earliest_deadline_ms: Option<MonotonicMs>,
    /// Per-slot scheduling state for slots `>= 64` (`slots[64 + i]`); empty unless `slots.len() > 64`.
    overflow: Vec<OverflowState>,
    /// Number of live overflow slots (`>= 64`) currently demanding `NextFrame`.
    overflow_active_count: usize,
    /// Number of live overflow slots (`>= 64`).
    overflow_live_count: usize,
    /// Last monotonic timestamp observed by `refresh_active`, `has_due`, `next_demand`, or `tick_active`.
    last_now_ms: Option<MonotonicMs>,
    /// External wakeups for slots `0..64` from [`FrameWaker`].
    woken_mask: Arc<AtomicU64>,
    /// External wakeups for overflow slots `>= 64` from [`FrameWaker`].
    woken_overflow: Arc<AtomicBool>,
    /// Optional host wake callback attached to every [`FrameWaker`] / [`SlotWaker`] handed out.
    on_wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Default for FrameTickRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameTickRegistry {
    /// Creates an empty registry.
    #[inline]
    pub fn new() -> Self {
        Self::with_optional_on_wake(None)
    }

    /// Creates an empty registry whose [`Self::waker`] and [`Self::slot_waker`] invoke `on_wake`.
    #[inline]
    pub fn with_on_wake(on_wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::with_optional_on_wake(Some(on_wake))
    }

    #[inline]
    fn with_optional_on_wake(on_wake: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        Self {
            slots: Vec::new(),
            order: Vec::new(),
            next_id: TickHookId::new(1),
            live_mask: SlotBitMask::EMPTY,
            active_mask: SlotBitMask::EMPTY,
            timed_mask: SlotBitMask::EMPTY,
            deadlines_ms: [MonotonicMs::NEVER; 64],
            earliest_deadline_ms: None,
            overflow: Vec::new(),
            overflow_active_count: 0,
            overflow_live_count: 0,
            last_now_ms: None,
            woken_mask: Arc::new(AtomicU64::new(0)),
            woken_overflow: Arc::new(AtomicBool::new(false)),
            on_wake,
        }
    }

    /// Creates a registry from `hooks` registered at [`TickPriority::NORMAL`].
    pub fn from_hooks(hooks: Vec<Box<dyn FrameTickHook>>) -> Self {
        let mut reg = Self::new();
        reg.slots.reserve(hooks.len());
        reg.order.reserve(hooks.len());
        for hook in hooks {
            reg.push(hook);
        }
        reg
    }

    /// Creates a registry from `(priority, hook)` pairs with a bound `on_wake` callback.
    pub fn from_entries_with_on_wake(
        entries: Vec<(TickPriority, Box<dyn FrameTickHook>)>,
        on_wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let mut reg = Self::with_on_wake(on_wake);
        reg.slots.reserve(entries.len());
        reg.order.reserve(entries.len());
        for (priority, hook) in entries {
            reg.push_with_priority(priority, hook);
        }
        reg
    }

    /// Returns a thread-safe [`FrameWaker`] for waking slots from outside `tick()`.
    #[inline]
    pub fn waker(&self) -> FrameWaker {
        FrameWaker {
            woken_mask: Arc::clone(&self.woken_mask),
            woken_overflow: Arc::clone(&self.woken_overflow),
            on_wake: self.on_wake.as_ref().map(Arc::clone),
        }
    }

    /// Returns a thread-safe, zero-alloc [`SlotWaker`] bound to `slot`.
    #[inline]
    pub fn slot_waker(&self, slot: usize) -> SlotWaker {
        SlotWaker::new(self.waker(), slot)
    }

    /// Number of live registered hooks.
    #[inline]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Returns `true` when no live hooks are registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Returns the last monotonic timestamp observed by this registry, if any.
    #[inline]
    pub fn last_now_ms(&self) -> Option<u64> {
        self.last_now_ms.map(MonotonicMs::raw)
    }

    /// Registers a hook at [`TickPriority::NORMAL`], returning `(id, stable_slot, initial_demand)`.
    pub fn push(&mut self, hook: Box<dyn FrameTickHook>) -> (TickHookId, usize, TickDemand) {
        self.push_with_priority(TickPriority::NORMAL, hook)
    }

    /// Registers a hook at `priority` without shifting any existing slot index, returning
    /// `(id, stable_slot, initial_demand)`.
    pub fn push_with_priority(
        &mut self,
        priority: TickPriority,
        hook: Box<dyn FrameTickHook>,
    ) -> (TickHookId, usize, TickDemand) {
        let base_ms = self.last_now_ms.map_or(0, MonotonicMs::raw);
        self.push_with_priority_impl(priority, hook, base_ms)
    }

    /// Registers a hook at `priority` anchoring any initial [`TickDemand::AfterMs`] deadline to
    /// monotonic `now_ms` (and advancing `last_now_ms` monotonically).
    pub fn push_with_priority_at(&mut self, priority: TickPriority, hook: Box<dyn FrameTickHook>, now_ms: u64) -> (TickHookId, usize, TickDemand) {
        let base_ms = self.last_now_ms.map_or(now_ms, |prev| prev.raw().max(now_ms));
        self.last_now_ms = Some(MonotonicMs(base_ms));
        self.push_with_priority_impl(priority, hook, base_ms)
    }

    /// Every registration path hands the hook its slot's waker (`FrameTickHook::bind_waker`).
    fn push_with_priority_impl(
        &mut self,
        priority: TickPriority,
        mut hook: Box<dyn FrameTickHook>,
        base_ms: u64,
    ) -> (TickHookId, usize, TickDemand) {
        let slot = self.slots.len();
        hook.bind_waker(self.slot_waker(slot));
        let id = self.next_id;
        self.next_id = TickHookId::new(self.next_id.raw().wrapping_add(1).max(1));
        let demand = hook.demand().normalize();
        self.slots.push(Some(HookSlot { id, priority, hook }));

        let pos = self
            .order
            .partition_point(|&existing_slot| {
                let Some(entry) = self.slots[existing_slot].as_ref() else {
                    return false;
                };
                (entry.priority, entry.id) < (priority, id)
            });
        self.order.insert(pos, slot);

        if slot < 64 {
            self.live_mask.set(slot);
            self.deadlines_ms[slot] = MonotonicMs::NEVER;
        } else {
            self.overflow.push(OverflowState {
                active: false,
                timed: false,
                deadline_ms: MonotonicMs::NEVER,
            });
            self.overflow_live_count += 1;
        }

        self.set_slot_demand(slot, demand, base_ms);
        if let TickDemand::AfterMs(_) = demand {
            self.recompute_earliest_deadline();
        }
        (id, slot, demand)
    }

    /// Merges `extra` demand into an existing registered `slot` (anchoring `AfterMs` to
    /// `last_now_ms`) and updates `earliest_deadline_ms`.
    pub fn merge_slot_demand(&mut self, slot: usize, extra: TickDemand) {
        let extra = extra.normalize();
        if extra.is_idle() || slot >= self.slots.len() || self.slots[slot].is_none() {
            return;
        }
        let now_ms = self.last_now_ms.map_or(0, MonotonicMs::raw);
        let current = if slot < 64 {
            if self.active_mask.contains(slot) {
                TickDemand::NextFrame
            } else if self.timed_mask.contains(slot) {
                let rem = self.deadlines_ms[slot]
                    .raw()
                    .saturating_sub(now_ms)
                    .min(u64::from(u32::MAX)) as u32;
                TickDemand::AfterMs(rem).normalize()
            } else {
                TickDemand::Idle
            }
        } else {
            let ov = &self.overflow[slot - 64];
            if ov.active {
                TickDemand::NextFrame
            } else if ov.timed {
                let rem = ov
                    .deadline_ms
                    .raw()
                    .saturating_sub(now_ms)
                    .min(u64::from(u32::MAX)) as u32;
                TickDemand::AfterMs(rem).normalize()
            } else {
                TickDemand::Idle
            }
        };
        let merged = current.merge(extra);
        self.set_slot_demand(slot, merged, now_ms);
        if matches!(merged, TickDemand::AfterMs(_)) {
            self.recompute_earliest_deadline();
        }
    }

    /// Removes the hook identified by `id` without shifting any other slot's index.
    pub fn remove(&mut self, id: TickHookId) -> bool {
        let Some(order_pos) = self.order.iter().position(|&slot| {
            self.slots[slot]
                .as_ref()
                .is_some_and(|entry| entry.id == id)
        }) else {
            return false;
        };
        let slot = self.order.remove(order_pos);
        self.slots[slot] = None;
        if slot < 64 {
            let bit = 1u64 << slot;
            self.live_mask.clear(slot);
            self.active_mask.clear(slot);
            self.timed_mask.clear(slot);
            self.deadlines_ms[slot] = MonotonicMs::NEVER;
            self.woken_mask.fetch_and(!bit, Ordering::AcqRel);
        } else {
            let ov = &mut self.overflow[slot - 64];
            if ov.active {
                self.overflow_active_count -= 1;
            }
            *ov = OverflowState {
                active: false,
                timed: false,
                deadline_ms: MonotonicMs::NEVER,
            };
            self.overflow_live_count -= 1;
            if self.overflow_live_count == 0 {
                self.woken_overflow.store(false, Ordering::Release);
            }
        }
        self.recompute_earliest_deadline();
        true
    }

    #[inline]
    fn set_slot_demand(&mut self, slot: usize, demand: TickDemand, now_ms: u64) {
        if slot < 64 {
            match demand {
                TickDemand::Idle => {
                    self.active_mask.clear(slot);
                    self.timed_mask.clear(slot);
                    self.deadlines_ms[slot] = MonotonicMs::NEVER;
                }
                TickDemand::NextFrame => {
                    self.active_mask.set(slot);
                    self.timed_mask.clear(slot);
                    self.deadlines_ms[slot] = MonotonicMs::NEVER;
                }
                TickDemand::AfterMs(ms) => {
                    let deadline = MonotonicMs(now_ms.saturating_add(u64::from(ms)));
                    self.active_mask.clear(slot);
                    self.timed_mask.set(slot);
                    self.deadlines_ms[slot] = deadline;
                }
            }
        } else {
            let ov = &mut self.overflow[slot - 64];
            let was_active = ov.active;
            match demand {
                TickDemand::Idle => {
                    ov.active = false;
                    ov.timed = false;
                    ov.deadline_ms = MonotonicMs::NEVER;
                }
                TickDemand::NextFrame => {
                    ov.active = true;
                    ov.timed = false;
                    ov.deadline_ms = MonotonicMs::NEVER;
                }
                TickDemand::AfterMs(ms) => {
                    ov.active = false;
                    ov.timed = true;
                    ov.deadline_ms = MonotonicMs(now_ms.saturating_add(u64::from(ms)));
                }
            }
            match (was_active, ov.active) {
                (false, true) => self.overflow_active_count += 1,
                (true, false) => self.overflow_active_count -= 1,
                _ => {}
            }
        }
    }

    /// Sticky merge used by `refresh_active`: promotes `Idle` -> `AfterMs`/`NextFrame` and
    /// tightens an existing deadline, never dropping previously woken/active slots or pushing
    /// existing deadlines forward.
    #[inline]
    fn merge_slot_demand_sticky(&mut self, slot: usize, demand: TickDemand, now_ms: u64) -> bool {
        match demand {
            TickDemand::Idle => false,
            TickDemand::NextFrame => {
                if slot < 64 {
                    let was_timed = self.timed_mask.contains(slot);
                    self.active_mask.set(slot);
                    self.timed_mask.clear(slot);
                    self.deadlines_ms[slot] = MonotonicMs::NEVER;
                    was_timed
                } else {
                    let ov = &mut self.overflow[slot - 64];
                    let was_timed = ov.timed;
                    if !ov.active {
                        ov.active = true;
                        self.overflow_active_count += 1;
                    }
                    ov.timed = false;
                    ov.deadline_ms = MonotonicMs::NEVER;
                    was_timed
                }
            }
            TickDemand::AfterMs(ms) => {
                let cand = MonotonicMs(now_ms.saturating_add(u64::from(ms)));
                if slot < 64 {
                    if self.active_mask.contains(slot) {
                        return false;
                    }
                    if self.timed_mask.contains(slot) {
                        if cand < self.deadlines_ms[slot] {
                            self.deadlines_ms[slot] = cand;
                            return true;
                        }
                        return false;
                    }
                    self.timed_mask.set(slot);
                    self.deadlines_ms[slot] = cand;
                    true
                } else {
                    let ov = &mut self.overflow[slot - 64];
                    if ov.active {
                        return false;
                    }
                    if ov.timed {
                        if cand < ov.deadline_ms {
                            ov.deadline_ms = cand;
                            return true;
                        }
                        return false;
                    }
                    ov.timed = true;
                    ov.deadline_ms = cand;
                    true
                }
            }
        }
    }

    #[inline]
    fn recompute_earliest_deadline(&mut self) {
        let mut earliest: Option<MonotonicMs> = None;
        let mut tm = self.timed_mask.raw();
        while tm != 0 {
            let slot = tm.trailing_zeros() as usize;
            tm &= tm - 1;
            let d = self.deadlines_ms[slot];
            earliest = Some(earliest.map_or(d, |cur| cur.min(d)));
        }
        if self.overflow_live_count > 0 {
            for ov in &self.overflow {
                if ov.timed {
                    earliest = Some(earliest.map_or(ov.deadline_ms, |cur| cur.min(ov.deadline_ms)));
                }
            }
        }
        self.earliest_deadline_ms = earliest;
    }

    #[inline]
    fn drain_woken(&mut self) {
        let mut timed_changed = false;
        let woken = self.woken_mask.swap(0, Ordering::AcqRel);
        let live_woken = woken & self.live_mask.raw();
        if live_woken != 0 {
            self.active_mask.union_raw(live_woken);
            let cleared_timed = self.timed_mask.raw() & live_woken;
            if cleared_timed != 0 {
                self.timed_mask.clear_raw(live_woken);
                let mut m = cleared_timed;
                while m != 0 {
                    let slot = m.trailing_zeros() as usize;
                    m &= m - 1;
                    self.deadlines_ms[slot] = MonotonicMs::NEVER;
                }
                timed_changed = true;
            }
        }
        if self.woken_overflow.swap(false, Ordering::AcqRel) && self.overflow_live_count > 0 {
            for (off, ov) in self.overflow.iter_mut().enumerate() {
                if self.slots[64 + off].is_some() {
                    if !ov.active {
                        ov.active = true;
                        self.overflow_active_count += 1;
                    }
                    if ov.timed {
                        ov.timed = false;
                        ov.deadline_ms = MonotonicMs::NEVER;
                        timed_changed = true;
                    }
                }
            }
        }
        if timed_changed {
            self.recompute_earliest_deadline();
        }
    }

    #[inline]
    fn drain_woken_if_pending(&mut self) {
        if self.woken_mask.load(Ordering::Acquire) != 0
            || self.woken_overflow.load(Ordering::Acquire)
        {
            self.drain_woken();
        }
    }

    /// Returns `true` if a [`FrameWaker`] woke a live slot since the last drain.
    #[inline]
    pub fn has_pending_wakes(&self) -> bool {
        (self.woken_mask.load(Ordering::Acquire) & self.live_mask.raw()) != 0
            || (self.overflow_live_count > 0 && self.woken_overflow.load(Ordering::Acquire))
    }

    #[inline]
    fn notify_all_sticky(
        &mut self,
        now_ms: u64,
        mut f: impl FnMut(&mut dyn FrameTickHook) -> TickDemand,
    ) {
        self.last_now_ms = Some(MonotonicMs(now_ms));
        if self.order.is_empty() {
            return;
        }
        let mut timed_changed = false;
        for i in 0..self.order.len() {
            let slot = self.order[i];
            let Some(entry) = self.slots[slot].as_mut() else {
                continue;
            };
            let demand = f(entry.hook.as_mut()).normalize();
            timed_changed |= self.merge_slot_demand_sticky(slot, demand, now_ms);
        }
        if timed_changed {
            self.recompute_earliest_deadline();
        }
    }

    /// Notifies every live hook of an OS `prefers-reduced-motion` change and merges any resulting
    /// scheduling demand sticky into the schedule (zero allocations).
    #[inline]
    pub fn set_reduced_motion(&mut self, reduced: bool, now_ms: u64) {
        self.notify_all_sticky(now_ms, |h| h.set_reduced_motion(reduced));
    }

    /// Notifies every live hook of the host's [`nativeview_abi::NvCompositorAnimCaps`] bitmask
    /// and merges any resulting scheduling demand sticky into the schedule (zero allocations).
    #[inline]
    pub fn set_compositor_anim_caps(&mut self, caps: u32, now_ms: u64) {
        self.notify_all_sticky(now_ms, |h| h.set_compositor_anim_caps(caps));
    }

    /// Queries every live hook's [`FrameTickHook::demand`] after a store commit and merges any
    /// newly active/timed demands into the schedule (sticky: never clears woken slots or pushes
    /// existing deadlines forward).
    #[inline]
    pub fn refresh_active(&mut self, now_ms: u64) {
        self.notify_all_sticky(now_ms, |h| h.demand());
    }

    /// Store-aware variant of [`Self::refresh_active`] calling [`FrameTickHook::on_commit`]
    /// so stateful and store-scanning hooks skip unrelated commits with zero allocations.
    #[inline]
    pub fn refresh_active_with_store(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        now_ms: u64,
    ) {
        self.notify_all_sticky(now_ms, |h| h.on_commit(store, changes));
    }

    /// Notifies every live hook of fresh post-layout `rects`, effective laid-out `box_kinds`, and
    /// `flags` (`NV_LAYOUT_FLAG_*`) immediately before `collect_publish_overrides`, merging any
    /// resulting demand sticky into the schedule (0-alloc).
    #[inline]
    pub fn notify_layout(
        &mut self,
        store: &NodeStore,
        rects: &[NvLayoutRect],
        box_kinds: &[u8],
        flags: u32,
        now_ms: u64,
    ) {
        self.notify_all_sticky(now_ms, |h| h.on_layout(store, rects, box_kinds, flags));
    }

    /// Notifies every live hook of the surface's current logical scroll offsets and cascaded
    /// scroll containers (both sorted ascending by `node_id`) immediately before
    /// `collect_publish_overrides`, merging any resulting demand sticky into the schedule (0-alloc).
    #[inline]
    pub fn notify_scroll(&mut self, store: &NodeStore, scroll_offsets: &[NvScrollOffset], scroll_containers: &[NvScrollContainer], now_ms: u64) {
        self.notify_all_sticky(now_ms, |h| h.on_scroll(store, scroll_offsets, scroll_containers));
    }

    /// Returns `true` if any live hook is due at `now_ms` (O(1) fast path when idle or waiting
    /// on a future deadline).
    #[inline]
    pub fn has_due(&mut self, now_ms: u64) -> bool {
        let now = MonotonicMs(now_ms);
        self.last_now_ms = Some(now);
        if self.order.is_empty() {
            return false;
        }
        self.drain_woken_if_pending();
        !self.active_mask.is_empty()
            || self.overflow_active_count > 0
            || self.earliest_deadline_ms.is_some_and(|d| d <= now)
    }

    /// Returns the aggregate [`TickDemand`] across all live hooks at `now_ms` in O(1) time with
    /// zero allocations.
    #[inline]
    pub fn next_demand(&mut self, now_ms: u64) -> TickDemand {
        let now = MonotonicMs(now_ms);
        self.last_now_ms = Some(now);
        if self.order.is_empty() {
            return TickDemand::Idle;
        }
        self.drain_woken_if_pending();
        if !self.active_mask.is_empty() || self.overflow_active_count > 0 {
            return TickDemand::NextFrame;
        }
        match self.earliest_deadline_ms {
            None => TickDemand::Idle,
            Some(d) if d <= now => TickDemand::NextFrame,
            Some(d) => TickDemand::AfterMs((d.raw() - now_ms).min(u64::from(u32::MAX)) as u32),
        }
    }

    /// Ticks all due hooks in strict `(priority ASC, id ASC)` order and returns the merged
    /// [`TickDemand`] across ALL live hooks (including non-due timed hooks).
    pub fn tick_active(
        &mut self,
        tx: &mut Transaction<'_>,
        dt_s: f32,
        now_ms: u64,
    ) -> TickDemand {
        let now = MonotonicMs(now_ms);
        self.last_now_ms = Some(now);
        if self.order.is_empty() {
            return TickDemand::Idle;
        }
        self.drain_woken_if_pending();

        let mut due_low = self.active_mask.raw();
        if !self.timed_mask.is_empty() && self.earliest_deadline_ms.is_some_and(|d| d <= now) {
            let mut tm = self.timed_mask.raw();
            while tm != 0 {
                let slot = tm.trailing_zeros() as usize;
                tm &= tm - 1;
                if self.deadlines_ms[slot] <= now {
                    due_low |= 1u64 << slot;
                }
            }
        }

        if due_low == 0
            && self.overflow_active_count == 0
            && self.earliest_deadline_ms.is_none_or(|d| d > now)
        {
            return self.next_demand(now_ms);
        }

        for i in 0..self.order.len() {
            let slot = self.order[i];
            let is_due = if slot < 64 {
                (due_low & (1u64 << slot)) != 0
            } else {
                let ov = &self.overflow[slot - 64];
                ov.active || (ov.timed && ov.deadline_ms <= now)
            };
            if !is_due {
                continue;
            }
            let demand = self.slots[slot]
                .as_mut()
                .expect("order only indexes live slots")
                .hook
                .tick(tx, dt_s, now_ms)
                .normalize();
            self.set_slot_demand(slot, demand, now_ms);
        }

        self.recompute_earliest_deadline();
        self.next_demand(now_ms)
    }
}
