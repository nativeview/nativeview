//! Owner-thread `SharedAtomBridge`, FFI-safe `WakeBridge::set_sink` routing, and reactive handles.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use nativeview_abi::SurfaceId;
use nativeview_engine::{WakeBridge, WakeCallback};

use crate::executor::{SurfaceWaker, register_drain_hook};
use crate::ids::ScopeId;
use crate::runtime::{current_surface_waker, try_with_runtime};
use crate::scope::{on_cleanup, provide_context_in_scope};
use crate::signal::Trigger;

use super::{SharedAtom, SharedReadGuard, SharedSignal};

/// Stack capacity for owner-thread trigger fan-out (0 heap allocs for `<= 16` dirty atoms).
const INLINE_TRIGGER_CAP: usize = 16;

pub(crate) struct SharedWakeInner {
    surface_id: SurfaceId,
    dirty: AtomicBool,
    surface_waker: RwLock<Option<SurfaceWaker>>,
    wake_bridge: Arc<WakeBridge>,
}

impl SharedWakeInner {
    fn new(surface_id: SurfaceId) -> Self {
        Self {
            surface_id,
            dirty: AtomicBool::new(false),
            surface_waker: RwLock::new(None),
            wake_bridge: Arc::new(WakeBridge::new()),
        }
    }

    #[inline]
    pub(crate) fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::SeqCst);
    }

    #[inline]
    pub(crate) fn mark_dirty_and_fire(&self) {
        self.dirty.store(true, Ordering::SeqCst);
        self.fire_wake_only();
    }

    #[inline]
    pub(crate) fn fire_wake_only(&self) {
        let sw = self
            .surface_waker
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(w) = sw {
            w.wake();
        }
        // Routes cdylib wakes through `WakeBridge` (holding `sink.read()` across invoke!).
        self.wake_bridge.trigger();
    }
}

struct BridgeSlot {
    atom_key: usize,
    refcount: usize,
    pending_gen: Arc<AtomicU64>,
    last_seen_gen: u64,
    trigger: Trigger,
    unsub: Option<Box<dyn FnOnce()>>,
}

/// Per-surface bridge connecting cross-thread [`SharedAtom<T>`] and [`SharedSignal<T>`] writes
/// to this surface's [`SurfaceWaker`], [`WakeBridge`], and deduplicated local [`Trigger`]s.
#[derive(Clone)]
pub struct SharedAtomBridge {
    wake: Arc<SharedWakeInner>,
    /// Owner-thread-only deduplicated slots (never locked from background threads!).
    slots: Rc<RefCell<Vec<BridgeSlot>>>,
}

impl SharedAtomBridge {
    /// Creates a new per-surface [`SharedAtomBridge`] bound to `surface_id`.
    pub fn new(surface_id: SurfaceId) -> Self {
        Self {
            wake: Arc::new(SharedWakeInner::new(surface_id)),
            slots: Rc::new(RefCell::new(Vec::new())),
        }
    }

    /// Returns the [`SurfaceId`] associated with this bridge.
    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.wake.surface_id
    }

    /// Borrows the internal coalesced [`WakeBridge`] signaled on cross-thread writes.
    #[inline]
    pub fn wake_bridge(&self) -> &Arc<WakeBridge> {
        &self.wake.wake_bridge
    }

    /// Installs a host wake callback triggered when background threads mutate subscribed atoms.
    #[inline]
    pub fn set_wake_sink(&self, cb: WakeCallback) {
        self.wake.wake_bridge.set_sink(cb);
    }

    /// Clears the installed host wake callback.
    #[inline]
    pub fn clear_wake_sink(&self) {
        self.wake.wake_bridge.clear_sink();
    }

    /// Attaches or clears the owning runtime's [`SurfaceWaker`].
    pub fn set_surface_waker(&self, waker: Option<SurfaceWaker>) {
        *self
            .wake
            .surface_waker
            .write()
            .unwrap_or_else(PoisonError::into_inner) = waker;
    }

    /// Provides this bridge in `scope`, binds the current runtime's [`SurfaceWaker`], and
    /// registers a pre-poll drain hook so `poll_work` syncs dirty atoms automatically.
    pub fn install_in_scope(&self, scope: ScopeId) {
        self.set_surface_waker(Some(current_surface_waker()));
        provide_context_in_scope(scope, self.clone());
        let bridge_for_hook = self.clone();
        let _ = register_drain_hook(scope, move || {
            bridge_for_hook.sync_dirty();
        });
    }

    /// Returns `true` if any subscribed shared atom has changed since the last [`Self::sync_dirty`].
    #[inline]
    pub fn has_dirty(&self) -> bool {
        self.wake.dirty.load(Ordering::Acquire)
    }

    /// Returns the number of deduplicated subscribed atom/signal slots currently active.
    #[inline]
    pub fn active_slot_count(&self) -> usize {
        self.slots.borrow().len()
    }

    /// Owner-thread fast-path sync:
    /// - Clean tick: re-arms `WakeBridge` + 1 atomic `swap`, **0 borrows, 0 locks, 0 heap allocs**!
    /// - Dirty tick: updates `last_seen_gen`, collects changed [`Trigger`]s, **releases `RefCell`
    ///   borrow**, then calls `trigger.notify()`!
    pub fn sync_dirty(&self) -> bool {
        // Re-arm `WakeBridge::pending` BEFORE clearing `dirty` so subsequent background FFI/cdylib
        // writes fire the wake sink again with zero lost wakes.
        let _ = self.wake.wake_bridge.take_pending();
        if !self.wake.dirty.swap(false, Ordering::SeqCst) {
            return false;
        }
        let mut inline_triggers: [Option<Trigger>; INLINE_TRIGGER_CAP] = [None; INLINE_TRIGGER_CAP];
        let mut inline_len = 0usize;
        let mut overflow_triggers: Option<Vec<Trigger>> = None;

        {
            let mut slots = self.slots.borrow_mut();
            for slot in slots.iter_mut() {
                let latest = slot.pending_gen.load(Ordering::Acquire);
                if latest != slot.last_seen_gen {
                    slot.last_seen_gen = latest;
                    if inline_len < INLINE_TRIGGER_CAP {
                        inline_triggers[inline_len] = Some(slot.trigger);
                        inline_len += 1;
                    } else {
                        overflow_triggers
                            .get_or_insert_with(Vec::new)
                            .push(slot.trigger);
                    }
                }
            }
        }

        let mut any_changed = inline_len > 0;
        for t in &mut inline_triggers[..inline_len] {
            if let Some(trig) = t.take() {
                trig.notify();
            }
        }
        if let Some(extra) = overflow_triggers {
            any_changed = true;
            for trig in extra {
                trig.notify();
            }
        }
        any_changed
    }

    fn acquire_static<T: Send + Sync + 'static>(&self, atom: &'static SharedAtom<T>) -> Trigger {
        let atom_key = core::ptr::from_ref(atom) as usize;
        {
            let mut slots = self.slots.borrow_mut();
            if let Some(slot) = slots.iter_mut().find(|s| s.atom_key == atom_key) {
                slot.refcount += 1;
                return slot.trigger;
            }
        }
        let initial_gen = atom.generation();
        let trigger = Trigger::new_detached();
        let pending_gen = Arc::new(AtomicU64::new(initial_gen));
        let sub_id = atom.inner().subscribe(&self.wake, Arc::clone(&pending_gen));
        let latest = pending_gen.load(Ordering::Acquire);
        self.slots.borrow_mut().push(BridgeSlot {
            atom_key,
            refcount: 1,
            pending_gen,
            last_seen_gen: latest,
            trigger,
            unsub: Some(Box::new(move || atom.inner().unsubscribe(sub_id))),
        });
        if latest != initial_gen {
            trigger.notify();
        }
        trigger
    }

    fn acquire_owned<T: Send + Sync + 'static>(&self, sig: &SharedSignal<T>) -> Trigger {
        let atom_key = Arc::as_ptr(&sig.inner) as usize;
        {
            let mut slots = self.slots.borrow_mut();
            if let Some(slot) = slots.iter_mut().find(|s| s.atom_key == atom_key) {
                slot.refcount += 1;
                return slot.trigger;
            }
        }
        let initial_gen = sig.generation();
        let trigger = Trigger::new_detached();
        let pending_gen = Arc::new(AtomicU64::new(initial_gen));
        let sub_id = sig.inner.subscribe(&self.wake, Arc::clone(&pending_gen));
        let latest = pending_gen.load(Ordering::Acquire);
        let weak_inner = Arc::downgrade(&sig.inner);
        self.slots.borrow_mut().push(BridgeSlot {
            atom_key,
            refcount: 1,
            pending_gen,
            last_seen_gen: latest,
            trigger,
            unsub: Some(Box::new(move || {
                if let Some(inner) = weak_inner.upgrade() {
                    inner.unsubscribe(sub_id);
                }
            })),
        });
        if latest != initial_gen {
            trigger.notify();
        }
        trigger
    }

    fn release_slot(&self, atom_key: usize) {
        let removed = {
            let mut slots = self.slots.borrow_mut();
            if let Some(pos) = slots.iter().position(|s| s.atom_key == atom_key) {
                slots[pos].refcount = slots[pos].refcount.saturating_sub(1);
                if slots[pos].refcount == 0 {
                    Some(slots.swap_remove(pos))
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(mut slot) = removed {
            slot.trigger.dispose();
            if let Some(unsub) = slot.unsub.take() {
                unsub();
            }
        }
    }

    /// Advances `last_seen_gen` for `atom_key` on an owner-thread write so the next `sync_dirty()`
    /// does not double-notify the same trigger (while still catching newer background writes).
    fn mark_owner_write_seen(&self, atom_key: usize, written_gen: u64) {
        let mut slots = self.slots.borrow_mut();
        if let Some(slot) = slots.iter_mut().find(|s| s.atom_key == atom_key)
            && written_gen > slot.last_seen_gen
        {
            slot.last_seen_gen = written_gen;
        }
    }

    /// Clears wake targets, disposes triggers, and unsubscribes all slots before surface drop.
    pub fn clear_for_drop(&self) {
        self.set_surface_waker(None);
        self.clear_wake_sink();
        let drained = core::mem::take(&mut *self.slots.borrow_mut());
        for mut slot in drained {
            slot.trigger.dispose();
            if let Some(unsub) = slot.unsub.take() {
                unsub();
            }
        }
    }
}

fn find_bridge_in_scope(scope: Option<ScopeId>) -> Option<SharedAtomBridge> {
    let sid = scope?;
    try_with_runtime(|rt| {
        let core = rt.core.borrow();
        core.scopes
            .find_context::<SharedAtomBridge>(sid)
            .map(|rc| (*rc).clone())
    })
    .ok()
    .flatten()
}

fn find_current_bridge_with_scope() -> Option<(ScopeId, SharedAtomBridge)> {
    try_with_runtime(|rt| {
        let sid = rt.current_scope.get();
        let core = rt.core.borrow();
        core.scopes
            .find_context_matching::<SharedAtomBridge, (ScopeId, SharedAtomBridge)>(
                sid,
                |found_scope, bridge| Some((found_scope, bridge.clone())),
            )
    })
    .ok()
    .flatten()
}

/// `Copy` reactive component handle bound to a `static` [`SharedAtom<T>`].
pub struct SharedAtomHandle<T: Send + Sync + 'static> {
    atom: &'static SharedAtom<T>,
    trigger: Trigger,
    bridge_scope: Option<ScopeId>,
}

impl<T: Send + Sync + 'static> Clone for SharedAtomHandle<T> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Send + Sync + 'static> Copy for SharedAtomHandle<T> {}

impl<T: Send + Sync + 'static> SharedAtomHandle<T> {
    /// Tracks this atom on the active observer and returns a shared read guard.
    #[track_caller]
    #[inline]
    pub fn read(&self) -> SharedReadGuard<'_, T> {
        self.trigger.track();
        self.atom.read()
    }

    /// Tracks this atom and borrows `&T` inside `f`.
    #[track_caller]
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.trigger.track();
        self.atom.with(f)
    }

    /// Tracks this atom and returns a clone of its current value.
    #[track_caller]
    #[inline]
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.trigger.track();
        self.atom.get()
    }

    /// Updates the atom from the owner thread, notifying local triggers and sibling surfaces.
    #[inline]
    pub fn set(&self, value: T) -> u64 {
        let bridge = find_bridge_in_scope(self.bridge_scope);
        let next_gen = self
            .atom
            .inner()
            .set_skip(value, bridge.as_ref().map(|b| &b.wake));
        if let Some(bridge) = bridge {
            bridge.mark_owner_write_seen(core::ptr::from_ref(self.atom) as usize, next_gen);
        }
        self.trigger.notify();
        next_gen
    }

    /// Mutates the atom in place from the owner thread, notifying local triggers and sibling surfaces.
    #[inline]
    pub fn with_mut<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let bridge = find_bridge_in_scope(self.bridge_scope);
        let (out, next_gen) = self
            .atom
            .inner()
            .with_mut_gen_skip(bridge.as_ref().map(|b| &b.wake), f);
        if let Some(bridge) = bridge {
            bridge.mark_owner_write_seen(core::ptr::from_ref(self.atom) as usize, next_gen);
        }
        self.trigger.notify();
        out
    }

    /// Tracks this atom and returns its monotonic generation counter.
    #[track_caller]
    #[inline]
    pub fn generation(&self) -> u64 {
        self.trigger.track();
        self.atom.generation()
    }
}

/// Reactive handle bound to an owned [`SharedSignal<T>`].
#[derive(Clone)]
pub struct SharedSignalHandle<T: Send + Sync + 'static> {
    signal: SharedSignal<T>,
    trigger: Trigger,
    bridge_scope: Option<ScopeId>,
}

impl<T: Send + Sync + 'static> SharedSignalHandle<T> {
    /// Tracks this signal on the active observer and returns a shared read guard.
    #[track_caller]
    #[inline]
    pub fn read(&self) -> SharedReadGuard<'_, T> {
        self.trigger.track();
        self.signal.read()
    }

    /// Tracks this signal and borrows `&T` inside `f`.
    #[track_caller]
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.trigger.track();
        self.signal.with(f)
    }

    /// Tracks this signal and returns a clone of its current value.
    #[track_caller]
    #[inline]
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.trigger.track();
        self.signal.get()
    }

    /// Updates the signal from the owner thread, notifying local triggers and sibling surfaces.
    #[inline]
    pub fn set(&self, value: T) -> u64 {
        let bridge = find_bridge_in_scope(self.bridge_scope);
        let next_gen = self
            .signal
            .inner
            .set_skip(value, bridge.as_ref().map(|b| &b.wake));
        if let Some(bridge) = bridge {
            bridge.mark_owner_write_seen(Arc::as_ptr(&self.signal.inner) as usize, next_gen);
        }
        self.trigger.notify();
        next_gen
    }

    /// Mutates the signal in place from the owner thread, notifying local triggers and sibling surfaces.
    #[inline]
    pub fn with_mut<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let bridge = find_bridge_in_scope(self.bridge_scope);
        let (out, next_gen) = self
            .signal
            .inner
            .with_mut_gen_skip(bridge.as_ref().map(|b| &b.wake), f);
        if let Some(bridge) = bridge {
            bridge.mark_owner_write_seen(Arc::as_ptr(&self.signal.inner) as usize, next_gen);
        }
        self.trigger.notify();
        out
    }

    /// Tracks this signal and returns its monotonic generation counter.
    #[track_caller]
    #[inline]
    pub fn generation(&self) -> u64 {
        self.trigger.track();
        self.signal.generation()
    }
}

/// Subscribes the current scope to a module-shared `static` [`SharedAtom<T>`].
pub fn use_shared_atom<T: Send + Sync + 'static>(
    atom: &'static SharedAtom<T>,
) -> SharedAtomHandle<T> {
    let atom_key = core::ptr::from_ref(atom) as usize;
    let (trigger, bridge_scope) = if let Some((scope, bridge)) = find_current_bridge_with_scope() {
        let trig = bridge.acquire_static(atom);
        on_cleanup(move || bridge.release_slot(atom_key));
        (trig, Some(scope))
    } else {
        (Trigger::new(), None)
    };
    SharedAtomHandle {
        atom,
        trigger,
        bridge_scope,
    }
}

/// Subscribes the current scope to an owned [`SharedSignal<T>`].
pub fn use_shared_signal<T: Send + Sync + 'static>(
    signal: &SharedSignal<T>,
) -> SharedSignalHandle<T> {
    let atom_key = Arc::as_ptr(&signal.inner) as usize;
    let (trigger, bridge_scope) = if let Some((scope, bridge)) = find_current_bridge_with_scope() {
        let trig = bridge.acquire_owned(signal);
        on_cleanup(move || bridge.release_slot(atom_key));
        (trig, Some(scope))
    } else {
        (Trigger::new(), None)
    };
    SharedSignalHandle {
        signal: signal.clone(),
        trigger,
        bridge_scope,
    }
}
