//! Cross-surface reactive state ([`SharedAtom<T>`] and [`use_shared_atom`]) bridging independent
//! [`crate::DioxusSurface`] `VirtualDom`s inside one shared [`nativeview_engine::NvAppModule`] with
//! O(subscribers) [`WakeBridge`] / `NvHostCallbacks` notification, zero polling timers, zero
//! cross-VDOM lock hazards, and zero heap allocations on steady-state wake dispatch
//! (`[INV:cross-surface-reactive-wake]`).

use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock, RwLockReadGuard, Weak};

use dioxus_core::{use_drop, use_hook, ScopeId};
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nativeview_abi::{
    NvBufferSlice, NvHostCallbacks, SurfaceId, METHOD_WINDOW_REQUEST_FRAME, SERVICE_WINDOW,
};
use nativeview_engine::WakeBridge;

/// Stack capacity for wake fan-out before spilling to heap: up to 32 surfaces can subscribe
/// to a single [`SharedAtom`] with **0 heap allocations** on `set` / `with_mut`.
const INLINE_WAKE_CAP: usize = 32;

static NEXT_SUBSCRIBER_ID: AtomicU64 = AtomicU64::new(1);

enum PendingWake {
    Bridge(Arc<WakeBridge>),
    Host(NvHostCallbacks),
}

impl PendingWake {
    #[inline]
    fn fire(self) {
        match self {
            Self::Bridge(wake) => wake.trigger(),
            Self::Host(cb) => {
                if let Some(invoke) = cb.invoke {
                    let mut out_len = 0usize;
                    // SAFETY: `NvHostCallbacks` is cleared on `bind_host(None)` and surface drop;
                    // `SERVICE_WINDOW::METHOD_WINDOW_REQUEST_FRAME` takes an empty buffer and wakes
                    // the target surface's `WakeBridge` thread-safely with zero allocations.
                    unsafe {
                        let _ = invoke(
                            cb.host_ctx,
                            SERVICE_WINDOW,
                            METHOD_WINDOW_REQUEST_FRAME,
                            0,
                            NvBufferSlice::EMPTY,
                            std::ptr::null_mut(),
                            0,
                            &mut out_len,
                        );
                    }
                }
            }
        }
    }
}

struct AtomSubscriber {
    id: u64,
    /// Weak reference to the subscribed surface's bridge.
    bridge: Weak<SharedAtomBridgeInner>,
    /// Per-subscription monotonic atomic generation mirror updated on mutation so the target
    /// surface's owner thread can bump its local `Signal<u64>` cleanly without touching foreign
    /// VDOM state.
    pending_gen: Arc<AtomicU64>,
}

struct AtomInner<T> {
    value: RwLock<T>,
    generation: AtomicU64,
    subscribers: Mutex<Vec<AtomSubscriber>>,
}

enum AtomInit<T> {
    Fn(fn() -> T),
    AlreadyInit,
}

/// Process-wide / module-shared reactive state cell usable as a `static` item (`const fn new`)
/// and observed across any number of independent [`crate::DioxusSurface`] instances.
///
/// Mutating a [`SharedAtom`] from `SurfaceId(A)` (or any background thread) updates the stored
/// value, increments its monotonic generation, and triggers each subscribed surface's
/// [`WakeBridge`] (or `NvHostCallbacks` frame request across `cdylib` FFI) in O(subscribers) time
/// with zero polling timers and zero cross-VDOM lock hazards (`[INV:cross-surface-reactive-wake]`).
pub struct SharedAtom<T: Send + Sync + 'static> {
    init: AtomInit<T>,
    inner: OnceLock<AtomInner<T>>,
}

/// Read guard borrowing the current value of a [`SharedAtom<T>`].
pub struct SharedAtomReadGuard<'a, T: Send + Sync + 'static> {
    guard: RwLockReadGuard<'a, T>,
}

impl<T: Send + Sync + 'static> Deref for SharedAtomReadGuard<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

impl<T: Send + Sync + 'static> SharedAtom<T> {
    /// Declares a lazily initialized [`SharedAtom`] suitable for `static` items:
    ///
    /// ```ignore
    /// static SYNC_STATE: SharedAtom<SyncSnapshot> = SharedAtom::new(SyncSnapshot::idle);
    /// ```
    pub const fn new(init: fn() -> T) -> Self {
        Self {
            init: AtomInit::Fn(init),
            inner: OnceLock::new(),
        }
    }

    /// Creates an eagerly initialized [`SharedAtom`] from an initial value.
    pub fn from_value(value: T) -> Self {
        let cell = OnceLock::new();
        let _ = cell.set(AtomInner {
            value: RwLock::new(value),
            generation: AtomicU64::new(1),
            subscribers: Mutex::new(Vec::new()),
        });
        Self {
            init: AtomInit::AlreadyInit,
            inner: cell,
        }
    }

    #[inline]
    fn inner(&self) -> &AtomInner<T> {
        self.inner.get_or_init(|| {
            let initial = match self.init {
                AtomInit::Fn(f) => f(),
                AtomInit::AlreadyInit => unreachable!("from_value already initialized OnceLock"),
            };
            AtomInner {
                value: RwLock::new(initial),
                generation: AtomicU64::new(1),
                subscribers: Mutex::new(Vec::new()),
            }
        })
    }

    /// Borrows the current value under a shared read lock (zero clone).
    #[inline]
    pub fn read(&self) -> SharedAtomReadGuard<'_, T> {
        SharedAtomReadGuard {
            guard: self.inner().value.read().unwrap_or_else(PoisonError::into_inner),
        }
    }

    /// Returns a cloned copy of the current value.
    #[inline]
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.read().clone()
    }

    /// Current monotonic mutation generation (`>= 1`).
    #[inline]
    pub fn generation(&self) -> u64 {
        self.inner().generation.load(Ordering::Acquire)
    }

    /// Number of currently registered surface subscriptions.
    pub fn subscriber_count(&self) -> usize {
        self.inner()
            .subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Replaces the stored value and wakes every subscribed surface.
    ///
    /// Uses `mem::replace` so the previous `T` is dropped strictly outside the `RwLock` write
    /// guard (preventing re-entrant `T::drop` deadlocks).
    pub fn set(&self, next: T) -> u64 {
        let inner = self.inner();
        let old = {
            let mut val = inner.value.write().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut *val, next)
        };
        drop(old);
        let next_gen = inner.generation.fetch_add(1, Ordering::AcqRel) + 1;
        Self::notify_subscribers(inner, next_gen);
        next_gen
    }

    /// Mutates the stored value in place and wakes every subscribed surface.
    pub fn with_mut<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let inner = self.inner();
        let out = {
            let mut val = inner.value.write().unwrap_or_else(PoisonError::into_inner);
            f(&mut val)
        };
        let next_gen = inner.generation.fetch_add(1, Ordering::AcqRel) + 1;
        Self::notify_subscribers(inner, next_gen);
        out
    }

    /// Mutates the stored value in place only when `f` returns `true`, waking subscribers iff changed.
    pub fn update_if(&self, f: impl FnOnce(&mut T) -> bool) -> bool {
        let inner = self.inner();
        let changed = {
            let mut val = inner.value.write().unwrap_or_else(PoisonError::into_inner);
            f(&mut val)
        };
        if changed {
            let next_gen = inner.generation.fetch_add(1, Ordering::AcqRel) + 1;
            Self::notify_subscribers(inner, next_gen);
        }
        changed
    }

    /// Registers a surface bridge subscriber directly (returns subscription ID for unsubscribe).
    ///
    /// Re-checks the atom's generation after registration so concurrent writes between the
    /// initial read and subscription insertion are never lost.
    pub fn subscribe_bridge(
        &self,
        bridge: &SharedAtomBridge,
        pending_gen: Arc<AtomicU64>,
    ) -> u64 {
        let inner = self.inner();
        let before_gen = inner.generation.load(Ordering::Acquire);
        pending_gen.fetch_max(before_gen, Ordering::AcqRel);
        let id = NEXT_SUBSCRIBER_ID.fetch_add(1, Ordering::Relaxed);
        let pending_clone = Arc::clone(&pending_gen);
        {
            let mut subs = inner
                .subscribers
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            subs.push(AtomSubscriber {
                id,
                bridge: Arc::downgrade(&bridge.inner),
                pending_gen: pending_clone,
            });
        }
        // Close the subscribe race window: if a writer incremented `generation` between
        // `before_gen` and pushing into `subs`, advance `pending_gen` and mark the bridge dirty.
        let after_gen = inner.generation.load(Ordering::Acquire);
        if after_gen > before_gen {
            pending_gen.fetch_max(after_gen, Ordering::AcqRel);
            bridge.inner.dirty.store(true, Ordering::Release);
            if let Some(wake) = bridge.inner.pending_wake() {
                wake.fire();
            }
        }
        id
    }

    /// Removes subscriber `sub_id` (O(subscribers), called when the last component on a surface
    /// unsubscribes or the surface drops).
    pub fn unsubscribe(&self, sub_id: u64) {
        let Some(inner) = self.inner.get() else {
            return;
        };
        let mut subs = inner
            .subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        subs.retain(|s| s.id != sub_id);
    }

    /// Type-erased unsubscribe trampoline for `SharedAtomBridge::clear_for_drop`.
    fn unsubscribe_erased(atom_key: usize, sub_id: u64) {
        // SAFETY: `atom_key` came from `std::ptr::from_ref(atom) as usize` on a `&'static SharedAtom<T>`.
        let atom = unsafe { &*(atom_key as *const Self) };
        atom.unsubscribe(sub_id);
    }

    /// Zero-allocation (up to `INLINE_WAKE_CAP` subscribers) fan-out that advances each
    /// subscribed surface's `pending_gen` monotonically (`fetch_max`), marks its bridge dirty,
    /// and triggers its wake target strictly OUTSIDE the subscriber lock.
    fn notify_subscribers(inner: &AtomInner<T>, next_gen: u64) {
        let mut stack_wakes: [Option<PendingWake>; INLINE_WAKE_CAP] =
            [const { None }; INLINE_WAKE_CAP];
        let mut stack_len = 0usize;
        let mut overflow_wakes: Option<Vec<PendingWake>> = None;

        {
            let mut subs = inner
                .subscribers
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut i = 0usize;
            while i < subs.len() {
                let Some(bridge) = subs[i].bridge.upgrade() else {
                    subs.swap_remove(i);
                    continue;
                };
                subs[i].pending_gen.fetch_max(next_gen, Ordering::AcqRel);
                bridge.dirty.store(true, Ordering::Release);
                if let Some(wake) = bridge.pending_wake() {
                    if stack_len < INLINE_WAKE_CAP {
                        stack_wakes[stack_len] = Some(wake);
                        stack_len += 1;
                    } else {
                        overflow_wakes.get_or_insert_with(Vec::new).push(wake);
                    }
                }
                i += 1;
            }
        }

        for slot in &mut stack_wakes[..stack_len] {
            if let Some(wake) = slot.take() {
                wake.fire();
            }
        }
        if let Some(extra) = overflow_wakes {
            for wake in extra {
                wake.fire();
            }
        }
    }
}

struct BridgeSlot {
    atom_key: usize,
    refcount: usize,
    sub_id: u64,
    unsub_fn: fn(usize, u64),
    pending_gen: Arc<AtomicU64>,
    signal: Signal<u64>,
}

struct SharedAtomBridgeInner {
    surface_id: SurfaceId,
    dirty: AtomicBool,
    wake: RwLock<Option<Arc<WakeBridge>>>,
    host_callbacks: RwLock<Option<NvHostCallbacks>>,
    /// Deduplicated per-`(surface, atom_ptr)` `Signal<u64>` slots owned by this surface's
    /// `VirtualDom` (only mutated on the surface's owner thread inside `ScopeId::ROOT`).
    slots: Mutex<Vec<BridgeSlot>>,
}

// SAFETY: `Signal<u64>` is a copyable `generational_box` handle that is ONLY read/written/dropped
// on the surface's owner thread. Background threads only touch `dirty: AtomicBool`,
// `wake: RwLock<Option<Arc<WakeBridge>>>`, and `host_callbacks: RwLock<Option<NvHostCallbacks>>`.
unsafe impl Send for SharedAtomBridgeInner {}
// SAFETY: As above.
unsafe impl Sync for SharedAtomBridgeInner {}

impl SharedAtomBridgeInner {
    #[inline]
    fn pending_wake(&self) -> Option<PendingWake> {
        if let Some(wake) = self
            .wake
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(Arc::clone)
        {
            return Some(PendingWake::Bridge(wake));
        }
        self.host_callbacks
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .copied()
            .map(PendingWake::Host)
    }
}

/// Per-surface bridge provided in `ScopeId::ROOT` by [`crate::DioxusSurface`] that connects
/// module-level [`SharedAtom<T>`] mutations to this surface's [`WakeBridge`] / `NvHostCallbacks`
/// and deduplicated local `Signal<u64>` invalidation slots with zero cross-VDOM locking.
#[derive(Clone)]
pub struct SharedAtomBridge {
    inner: Arc<SharedAtomBridgeInner>,
}

impl SharedAtomBridge {
    pub fn new(surface_id: SurfaceId) -> Self {
        Self {
            inner: Arc::new(SharedAtomBridgeInner {
                surface_id,
                dirty: AtomicBool::new(false),
                wake: RwLock::new(None),
                host_callbacks: RwLock::new(None),
                slots: Mutex::new(Vec::new()),
            }),
        }
    }

    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.inner.surface_id
    }

    /// Installs or replaces this surface's in-process [`WakeBridge`].
    pub fn set_wake_bridge(&self, wake: Option<Arc<WakeBridge>>) {
        let mut guard = self
            .inner
            .wake
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *guard = wake;
    }

    /// Installs or clears host C-ABI callbacks (`NV_IFACE_HOST = 5`) so `cdylib`
    /// (`CAbiAppAdapter`) surfaces wake their host via `SERVICE_WINDOW::METHOD_WINDOW_REQUEST_FRAME`.
    pub fn set_host_callbacks(&self, callbacks: Option<NvHostCallbacks>) {
        let mut guard = self
            .inner
            .host_callbacks
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *guard = callbacks;
    }

    /// Returns `true` when any subscribed [`SharedAtom`] mutated since the last sync.
    #[inline]
    pub fn has_dirty(&self) -> bool {
        self.inner.dirty.load(Ordering::Acquire)
    }

    /// Number of distinct deduplicated atom slots currently held by this surface.
    pub fn active_slot_count(&self) -> usize {
        self.inner
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Acquires or creates the deduplicated `Signal<u64>` for `atom` on this surface (owner
    /// thread only, inside Dioxus runtime).
    fn acquire_slot<T: Send + Sync + 'static>(&self, atom: &'static SharedAtom<T>) -> Signal<u64> {
        let atom_key = std::ptr::from_ref(atom) as usize;
        {
            let mut slots = self
                .inner
                .slots
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(slot) = slots.iter_mut().find(|s| s.atom_key == atom_key) {
                slot.refcount += 1;
                return slot.signal;
            }
        }

        let initial_gen = atom.generation();
        let signal = Signal::new_in_scope(initial_gen, ScopeId::ROOT);
        let pending_gen = Arc::new(AtomicU64::new(initial_gen));
        let sub_id = atom.subscribe_bridge(self, Arc::clone(&pending_gen));
        // If a write raced before/during subscribe_bridge, mirror it onto the new signal right away.
        let latest = pending_gen.load(Ordering::Acquire);
        if latest != initial_gen {
            let mut sig = signal;
            sig.set(latest);
        }

        let mut slots = self
            .inner
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        slots.push(BridgeSlot {
            atom_key,
            refcount: 1,
            sub_id,
            unsub_fn: SharedAtom::<T>::unsubscribe_erased,
            pending_gen,
            signal,
        });
        signal
    }

    /// Releases one component's reference to `atom_key`, unsubscribing from the atom and freeing
    /// the `ScopeId::ROOT` `generational_box` slot via `manually_drop()` when `refcount` hits 0.
    fn release_slot(&self, atom_key: usize) {
        let removed = {
            let mut slots = self
                .inner
                .slots
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(pos) = slots.iter().position(|s| s.atom_key == atom_key) {
                slots[pos].refcount -= 1;
                if slots[pos].refcount == 0 {
                    Some(slots.swap_remove(pos))
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(slot) = removed {
            (slot.unsub_fn)(slot.atom_key, slot.sub_id);
            slot.signal.manually_drop();
        }
    }

    /// Owner-thread only (called inside `ScopeId::ROOT`): flushes any dirty atom generations into
    /// their local `Signal<u64>`s so Dioxus re-renders ONLY the subscribed components.
    ///
    /// Fast path on clean ticks: 1 atomic `swap`, 0 locks, 0 allocations.
    pub fn sync_dirty_signals_in_root_scope(&self) -> bool {
        if !self.inner.dirty.swap(false, Ordering::AcqRel) {
            return false;
        }
        let mut any_changed = false;
        let slots = self
            .inner
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for slot in slots.iter() {
            let latest = slot.pending_gen.load(Ordering::Acquire);
            let mut sig = slot.signal;
            if *sig.peek() != latest {
                sig.set(latest);
                any_changed = true;
            }
        }
        any_changed
    }

    /// Clears all wake targets, unsubscribes every remaining atom slot, and drops local
    /// `ScopeId::ROOT` signal handles strictly before `VirtualDom` drops.
    pub fn clear_for_drop(&self) {
        self.set_wake_bridge(None);
        self.set_host_callbacks(None);
        let drained: Vec<BridgeSlot> = {
            let mut slots = self
                .inner
                .slots
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *slots)
        };
        for slot in drained {
            (slot.unsub_fn)(slot.atom_key, slot.sub_id);
            slot.signal.manually_drop();
        }
    }
}

/// Reactive component handle returned by [`use_shared_atom`].
pub struct SharedAtomHandle<T: Send + Sync + 'static> {
    atom: &'static SharedAtom<T>,
    rev: Signal<u64>,
}

impl<T: Send + Sync + 'static> Clone for SharedAtomHandle<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for SharedAtomHandle<T> {}

impl<T: Send + Sync + 'static> SharedAtomHandle<T> {
    /// Subscribes the current Dioxus component scope to changes on this atom and borrows its value.
    #[inline]
    pub fn read(&self) -> SharedAtomReadGuard<'_, T> {
        let _ = *self.rev.read();
        self.atom.read()
    }

    /// Subscribes the current Dioxus component scope and returns a cloned copy of the value.
    #[inline]
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        let _ = *self.rev.read();
        self.atom.get()
    }

    /// Replaces the atom's value, updating this surface (including all sibling components bound to
    /// the same atom) and waking every other subscribed surface.
    #[inline]
    pub fn set(&self, value: T) -> u64 {
        let next_gen = self.atom.set(value);
        let mut rev = self.rev;
        rev.set(next_gen);
        next_gen
    }

    /// Mutates the atom's value in place, updating this surface and waking every other subscribed
    /// surface.
    #[inline]
    pub fn with_mut<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let out = self.atom.with_mut(f);
        let next_gen = self.atom.generation();
        let mut rev = self.rev;
        rev.set(next_gen);
        out
    }

    /// Current observed generation.
    #[inline]
    pub fn generation(&self) -> u64 {
        *self.rev.read()
    }
}

/// Provides a [`SharedAtomBridge`] in `ScopeId::ROOT` (called automatically by [`crate::DioxusSurface`]).
pub(crate) fn provide_root_shared_atom_bridge(bridge: SharedAtomBridge) {
    dioxus_core::provide_context(bridge);
}

/// Subscribes the calling component to a module-shared [`SharedAtom<T>`].
///
/// Shares one deduplicated `Signal<u64>` per `(surface, atom)` inside [`SharedAtomBridge`] with
/// reference counting, automatically unsubscribing and releasing the `ScopeId::ROOT` signal box
/// when the last subscribed component on the surface unmounts.
pub fn use_shared_atom<T: Send + Sync + 'static>(
    atom: &'static SharedAtom<T>,
) -> SharedAtomHandle<T> {
    let atom_key = std::ptr::from_ref(atom) as usize;
    let (rev, bridge_opt) = use_hook(|| {
        if let Some(bridge) = dioxus_core::try_consume_context::<SharedAtomBridge>() {
            let rev = bridge.acquire_slot(atom);
            (rev, Some(bridge))
        } else {
            // Standalone fallback without a `SharedAtomBridge`: component-scoped so it drops with
            // this component and never leaks in `ScopeId::ROOT`.
            (Signal::new(atom.generation()), None)
        }
    });

    use_drop(move || {
        if let Some(bridge) = bridge_opt {
            bridge.release_slot(atom_key);
        }
    });

    SharedAtomHandle { atom, rev }
}
