//! Unified cross-surface reactive state (`SharedAtom<T>` and owned `SharedSignal<T>`).

mod bridge;

use core::fmt;
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock, RwLockReadGuard, Weak};

use bridge::SharedWakeInner;
pub use bridge::{
    SharedAtomBridge, SharedAtomHandle, SharedSignalHandle, use_shared_atom, use_shared_signal,
};

/// Stack capacity for cross-surface wake fan-out (0 heap allocs for `<= 32` surfaces).
const INLINE_WAKE_CAP: usize = 32;

static NEXT_SUBSCRIBER_ID: AtomicU64 = AtomicU64::new(1);

struct AtomSubscriber {
    id: u64,
    wake: Weak<SharedWakeInner>,
    pending_gen: Arc<AtomicU64>,
}

/// Unified thread-safe storage backing both `static SharedAtom<T>` and owned `SharedSignal<T>`.
pub(crate) struct AtomInner<T: Send + Sync + 'static> {
    value: RwLock<T>,
    generation: AtomicU64,
    subscribers: Mutex<Vec<AtomSubscriber>>,
}

impl<T: Send + Sync + 'static> AtomInner<T> {
    fn new(initial: T) -> Self {
        Self {
            value: RwLock::new(initial),
            generation: AtomicU64::new(1),
            subscribers: Mutex::new(Vec::new()),
        }
    }

    #[inline]
    pub(crate) fn read(&self) -> SharedReadGuard<'_, T> {
        SharedReadGuard {
            guard: self.value.read().unwrap_or_else(PoisonError::into_inner),
        }
    }

    #[inline]
    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub(crate) fn subscriber_count(&self) -> usize {
        self.subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    pub(crate) fn set(&self, next: T) -> u64 {
        self.set_skip(next, None)
    }

    pub(crate) fn set_skip(&self, next: T, skip: Option<&Arc<SharedWakeInner>>) -> u64 {
        let old = {
            let mut val = self.value.write().unwrap_or_else(PoisonError::into_inner);
            core::mem::replace(&mut *val, next)
        };
        drop(old);
        let next_gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.notify_subscribers(next_gen, skip);
        next_gen
    }

    pub(crate) fn with_mut_gen<R>(&self, f: impl FnOnce(&mut T) -> R) -> (R, u64) {
        self.with_mut_gen_skip(None, f)
    }

    pub(crate) fn with_mut_gen_skip<R>(
        &self,
        skip: Option<&Arc<SharedWakeInner>>,
        f: impl FnOnce(&mut T) -> R,
    ) -> (R, u64) {
        let out = {
            let mut val = self.value.write().unwrap_or_else(PoisonError::into_inner);
            f(&mut val)
        };
        let next_gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.notify_subscribers(next_gen, skip);
        (out, next_gen)
    }

    pub(crate) fn with_mut<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        self.with_mut_gen(f).0
    }

    pub(crate) fn update_if(&self, f: impl FnOnce(&mut T) -> bool) -> bool {
        let changed = {
            let mut val = self.value.write().unwrap_or_else(PoisonError::into_inner);
            f(&mut val)
        };
        if changed {
            let next_gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
            self.notify_subscribers(next_gen, None);
        }
        changed
    }

    pub(crate) fn subscribe(
        &self,
        wake: &Arc<SharedWakeInner>,
        pending_gen: Arc<AtomicU64>,
    ) -> u64 {
        let before_gen = self.generation.load(Ordering::Acquire);
        pending_gen.fetch_max(before_gen, Ordering::AcqRel);
        let id = NEXT_SUBSCRIBER_ID.fetch_add(1, Ordering::Relaxed);
        {
            let mut subs = self
                .subscribers
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            subs.push(AtomSubscriber {
                id,
                wake: Arc::downgrade(wake),
                pending_gen: Arc::clone(&pending_gen),
            });
        }
        let after_gen = self.generation.load(Ordering::Acquire);
        if after_gen > before_gen {
            pending_gen.fetch_max(after_gen, Ordering::AcqRel);
            wake.mark_dirty_and_fire();
        }
        id
    }

    pub(crate) fn unsubscribe(&self, sub_id: u64) {
        let mut subs = self
            .subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        subs.retain(|s| s.id != sub_id);
    }

    fn notify_subscribers(&self, next_gen: u64, skip: Option<&Arc<SharedWakeInner>>) {
        let mut stack_wakes: [Option<Arc<SharedWakeInner>>; INLINE_WAKE_CAP] =
            [const { None }; INLINE_WAKE_CAP];
        let mut stack_len = 0usize;
        let mut overflow_wakes: Option<Vec<Arc<SharedWakeInner>>> = None;

        {
            let mut subs = self
                .subscribers
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut i = 0usize;
            while i < subs.len() {
                let Some(wake) = subs[i].wake.upgrade() else {
                    subs.swap_remove(i);
                    continue;
                };
                // The writer's own bridge still records the generation (so `sync_dirty()` stays in
                // step with `mark_owner_write_seen`) but is not woken: its graph was notified inline.
                subs[i].pending_gen.fetch_max(next_gen, Ordering::AcqRel);
                if skip.is_some_and(|s| Arc::ptr_eq(&wake, s)) {
                    i += 1;
                    continue;
                }
                wake.mark_dirty();
                if stack_len < INLINE_WAKE_CAP {
                    stack_wakes[stack_len] = Some(wake);
                    stack_len += 1;
                } else {
                    overflow_wakes.get_or_insert_with(Vec::new).push(wake);
                }
                i += 1;
            }
        }

        for slot in &mut stack_wakes[..stack_len] {
            if let Some(wake) = slot.take() {
                wake.fire_wake_only();
            }
        }
        if let Some(extra) = overflow_wakes {
            for wake in extra {
                wake.fire_wake_only();
            }
        }
    }
}

/// Shared read guard borrowing the current value of a [`SharedAtom<T>`] or [`SharedSignal<T>`].
pub struct SharedReadGuard<'a, T: Send + Sync + 'static> {
    guard: RwLockReadGuard<'a, T>,
}

impl<T: Send + Sync + 'static> Deref for SharedReadGuard<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

enum AtomInit<T> {
    Fn(fn() -> T),
    AlreadyInit,
}

/// Process-wide / module-shared reactive state cell usable as a `static` item (`const fn new`).
pub struct SharedAtom<T: Send + Sync + 'static> {
    init: AtomInit<T>,
    inner: OnceLock<AtomInner<T>>,
}

impl<T: Send + Sync + 'static> SharedAtom<T> {
    /// Declares a lazily initialized `static`-compatible [`SharedAtom`] using `init`.
    pub const fn new(init: fn() -> T) -> Self {
        Self {
            init: AtomInit::Fn(init),
            inner: OnceLock::new(),
        }
    }

    /// Creates an eagerly initialized [`SharedAtom`] holding `value`.
    pub fn from_value(value: T) -> Self {
        let cell = OnceLock::new();
        let _ = cell.set(AtomInner::new(value));
        Self {
            init: AtomInit::AlreadyInit,
            inner: cell,
        }
    }

    #[inline]
    pub(crate) fn inner(&self) -> &AtomInner<T> {
        self.inner.get_or_init(|| {
            let initial = match self.init {
                AtomInit::Fn(f) => f(),
                AtomInit::AlreadyInit => {
                    unreachable!("from_value already initialized SharedAtom OnceLock")
                }
            };
            AtomInner::new(initial)
        })
    }

    /// Acquires a shared read guard borrowing the current value.
    #[inline]
    pub fn read(&self) -> SharedReadGuard<'_, T> {
        self.inner().read()
    }

    /// Borrows `&T` under a shared read guard and runs `f`.
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let g = self.read();
        f(&g)
    }

    /// Returns a clone of the current value.
    #[inline]
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.read().clone()
    }

    /// Returns the monotonic write generation counter for this atom.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.inner().generation()
    }

    /// Returns the number of currently subscribed surface bridges.
    #[inline]
    pub fn subscriber_count(&self) -> usize {
        self.inner().subscriber_count()
    }

    /// Replaces the atom's value, notifies all subscribed surfaces, and returns the new generation.
    #[inline]
    pub fn set(&self, next: T) -> u64 {
        self.inner().set(next)
    }

    /// Mutates the atom's value in place under a write lock and notifies all subscribed surfaces.
    #[inline]
    pub fn with_mut<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        self.inner().with_mut(f)
    }

    /// Mutates the value and notifies subscribers only if `f` returns `true`.
    #[inline]
    pub fn update_if(&self, f: impl FnOnce(&mut T) -> bool) -> bool {
        self.inner().update_if(f)
    }
}

/// Owned, `Clone + Send + Sync` cross-surface / cross-thread reactive signal sharing atomic backing state.
pub struct SharedSignal<T: Send + Sync + 'static> {
    pub(crate) inner: Arc<AtomInner<T>>,
}

impl<T: Send + Sync + 'static> Clone for SharedSignal<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T: Send + Sync + 'static> PartialEq for SharedSignal<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl<T: Send + Sync + 'static> Eq for SharedSignal<T> {}

impl<T: Send + Sync + 'static> fmt::Debug for SharedSignal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedSignal")
            .field("generation", &self.generation())
            .finish()
    }
}

impl<T: Send + Sync + 'static> SharedSignal<T> {
    /// Creates a new cross-thread [`SharedSignal`] initialized to `initial`.
    pub fn new(initial: T) -> Self {
        Self {
            inner: Arc::new(AtomInner::new(initial)),
        }
    }

    /// Acquires a shared read guard borrowing the current value.
    #[inline]
    pub fn read(&self) -> SharedReadGuard<'_, T> {
        self.inner.read()
    }

    /// Borrows `&T` under a shared read guard and runs `f`.
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let g = self.read();
        f(&g)
    }

    /// Returns a clone of the current value.
    #[inline]
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.read().clone()
    }

    /// Returns the monotonic write generation counter for this signal.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.inner.generation()
    }

    /// Returns the number of currently subscribed surface bridges.
    #[inline]
    pub fn subscriber_count(&self) -> usize {
        self.inner.subscriber_count()
    }

    /// Replaces the signal's value, notifies subscribed surfaces, and returns the new generation.
    #[inline]
    pub fn set(&self, next: T) -> u64 {
        self.inner.set(next)
    }

    /// Mutates the value in place under a write lock and notifies subscribed surfaces.
    #[inline]
    pub fn with_mut<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        self.inner.with_mut(f)
    }

    /// Mutates the value and notifies subscribers only if `f` returns `true`.
    #[inline]
    pub fn update_if(&self, f: impl FnOnce(&mut T) -> bool) -> bool {
        self.inner.update_if(f)
    }

    /// Binds this owned [`SharedSignal<T>`] to the current surface's [`SharedAtomBridge`].
    pub fn subscribe(&self) -> SharedSignalHandle<T> {
        use_shared_signal(self)
    }
}
