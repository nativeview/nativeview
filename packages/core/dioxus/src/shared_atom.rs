//! Cross-surface reactive state ([`SharedAtom<T>`] and [`use_shared_atom`]) bridging independent
//! [`crate::DioxusSurface`] `VirtualDom`s inside one shared [`nve_engine::NveAppModule`] with
//! O(subscribers) [`WakeBridge`] notification, zero polling timers, zero cross-VDOM lock hazards,
//! and zero heap allocations on steady-state wake dispatch (`[INV:cross-surface-reactive-wake]`).

use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock, RwLockReadGuard, Weak};

use dioxus_core::{ScopeId, use_drop, use_hook};
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nve_abi::SurfaceId;
use nve_engine::WakeBridge;

/// Stack capacity for wake-bridge fan-out before spilling to heap: up to 32 surfaces can subscribe
/// to a single [`SharedAtom`] with **0 heap allocations** on `set` / `with_mut`.
const INLINE_WAKE_CAP: usize = 32;

static NEXT_SUBSCRIBER_ID: AtomicU64 = AtomicU64::new(1);

struct AtomSubscriber {
    id: u64,
    /// Weak reference to the subscribed surface's [`WakeBridge`] (installed lazily when
    /// `DioxusRuntimeApp::install_wake_bridge` runs or directly on `SharedAtomBridge`).
    bridge: Weak<SharedAtomBridgeInner>,
    /// Per-subscription atomic generation mirror updated on mutation so the target surface's
    /// owner thread can bump its local `Signal<u64>` cleanly without touching foreign VDOM state.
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
/// [`WakeBridge`] in O(subscribers) time with zero polling timers and zero cross-VDOM lock hazards
/// (`[INV:cross-surface-reactive-wake]`).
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

    /// Replaces the stored value and wakes every subscribed surface via its [`WakeBridge`].
    pub fn set(&self, next: T) -> u64 {
        let inner = self.inner();
        {
            let mut val = inner.value.write().unwrap_or_else(PoisonError::into_inner);
            *val = next;
        }
        let next_gen = inner.generation.fetch_add(1, Ordering::AcqRel) + 1;
        Self::notify_subscribers(inner, next_gen);
        next_gen
    }

    /// Mutates the stored value in place and wakes every subscribed surface via its [`WakeBridge`].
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
    pub fn subscribe_bridge(
        &self,
        bridge: &SharedAtomBridge,
        pending_gen: Arc<AtomicU64>,
    ) -> u64 {
        let inner = self.inner();
        let cur_gen = inner.generation.load(Ordering::Acquire);
        pending_gen.store(cur_gen, Ordering::Release);
        let id = NEXT_SUBSCRIBER_ID.fetch_add(1, Ordering::Relaxed);
        let mut subs = inner
            .subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        subs.push(AtomSubscriber {
            id,
            bridge: Arc::downgrade(&bridge.inner),
            pending_gen,
        });
        id
    }

    /// Removes subscriber `sub_id` (O(subscribers), called on component unmount).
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

    /// Zero-allocation (up to `INLINE_WAKE_CAP` subscribers) fan-out that marks each subscribed
    /// surface's bridge dirty and triggers its [`WakeBridge`] strictly OUTSIDE the subscriber lock.
    fn notify_subscribers(inner: &AtomInner<T>, next_gen: u64) {
        let mut stack_wakes: [Option<Arc<WakeBridge>>; INLINE_WAKE_CAP] =
            [const { None }; INLINE_WAKE_CAP];
        let mut stack_len = 0usize;
        let mut overflow_wakes: Option<Vec<Arc<WakeBridge>>> = None;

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
                subs[i].pending_gen.store(next_gen, Ordering::Release);
                bridge.dirty.store(true, Ordering::Release);
                if let Some(wake) = bridge.wake_clone() {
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
                wake.trigger();
            }
        }
        if let Some(extra) = overflow_wakes {
            for wake in extra {
                wake.trigger();
            }
        }
    }
}

struct BridgeSlot {
    entry_id: u64,
    pending_gen: Arc<AtomicU64>,
    signal: Signal<u64>,
}

struct SharedAtomBridgeInner {
    surface_id: SurfaceId,
    dirty: AtomicBool,
    wake: RwLock<Option<Arc<WakeBridge>>>,
    /// Local `Signal<u64>` slots owned by this surface's `VirtualDom` (only mutated on the
    /// surface's owner thread inside `ScopeId::ROOT`).
    slots: Mutex<Vec<BridgeSlot>>,
}

// SAFETY: `Signal<u64>` is a copyable `generational_box` handle that is ONLY read/written on the
// surface's owner thread inside `sync_dirty_signals` / `clear_all`. Background threads only touch
// `dirty: AtomicBool` and `wake: RwLock<Option<Arc<WakeBridge>>>`.
unsafe impl Send for SharedAtomBridgeInner {}
// SAFETY: As above.
unsafe impl Sync for SharedAtomBridgeInner {}

impl SharedAtomBridgeInner {
    #[inline]
    fn wake_clone(&self) -> Option<Arc<WakeBridge>> {
        self.wake
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(Arc::clone)
    }
}

/// Per-surface bridge provided in `ScopeId::ROOT` by [`crate::DioxusSurface`] that connects
/// module-level [`SharedAtom<T>`] mutations to this surface's [`WakeBridge`] and local
/// `Signal<u64>` invalidation slots with zero cross-VDOM locking.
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
                slots: Mutex::new(Vec::new()),
            }),
        }
    }

    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.inner.surface_id
    }

    /// Installs or replaces this surface's [`WakeBridge`].
    pub fn set_wake_bridge(&self, wake: Option<Arc<WakeBridge>>) {
        let mut guard = self
            .inner
            .wake
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *guard = wake;
    }

    /// Returns `true` when any subscribed [`SharedAtom`] mutated since the last sync.
    #[inline]
    pub fn has_dirty(&self) -> bool {
        self.inner.dirty.load(Ordering::Acquire)
    }

    fn register_signal(&self, pending_gen: Arc<AtomicU64>, signal: Signal<u64>) -> u64 {
        let entry_id = NEXT_SUBSCRIBER_ID.fetch_add(1, Ordering::Relaxed);
        let mut slots = self
            .inner
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        slots.push(BridgeSlot {
            entry_id,
            pending_gen,
            signal,
        });
        entry_id
    }

    fn unregister_signal(&self, entry_id: u64) {
        let mut slots = self
            .inner
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        slots.retain(|s| s.entry_id != entry_id);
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

    /// Clears all local signal handles and detaches the wake bridge strictly before `VirtualDom` drops.
    pub fn clear_for_drop(&self) {
        self.set_wake_bridge(None);
        let mut slots = self
            .inner
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        slots.clear();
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

    /// Replaces the atom's value, updating this surface and waking every other subscribed surface.
    #[inline]
    pub fn set(&self, value: T) -> u64 {
        let next_gen = self.atom.set(value);
        let mut rev = self.rev;
        rev.set(next_gen);
        next_gen
    }

    /// Mutates the atom's value in place, updating this surface and waking every other subscribed surface.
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
/// Registers once on mount against the current surface's [`SharedAtomBridge`] + a local
/// `Signal<u64>`, and automatically unsubscribes on component unmount.
pub fn use_shared_atom<T: Send + Sync + 'static>(
    atom: &'static SharedAtom<T>,
) -> SharedAtomHandle<T> {
    let (rev, bridge_opt, sub_id, slot_id) = use_hook(|| {
        let initial_gen = atom.generation();
        let rev = Signal::new_in_scope(initial_gen, ScopeId::ROOT);
        let bridge_opt = dioxus_core::try_consume_context::<SharedAtomBridge>();
        if let Some(ref bridge) = bridge_opt {
            let pending_gen = Arc::new(AtomicU64::new(initial_gen));
            let sub_id = atom.subscribe_bridge(bridge, Arc::clone(&pending_gen));
            let slot_id = bridge.register_signal(pending_gen, rev);
            (rev, Some(bridge.clone()), Some(sub_id), Some(slot_id))
        } else {
            (rev, None, None, None)
        }
    });

    use_drop(move || {
        if let Some(id) = sub_id {
            atom.unsubscribe(id);
        }
        if let (Some(bridge), Some(id)) = (bridge_opt, slot_id) {
            bridge.unregister_signal(id);
        }
    });

    SharedAtomHandle { atom, rev }
}
