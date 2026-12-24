//! `OwnerBinding` tokens and re-entrancy-safe `CallbacksSlot` cross-thread drain
//! for [`super::RuntimeHostRouter`].

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};

use nativeview_abi::{NvHostCallbacks, NvHostEventCallbackFn};

use super::tokens::TokenTable;
use super::HostRouterShared;

static OWNER_BINDINGS: LazyLock<TokenTable<Arc<OwnerBinding>>> = LazyLock::new(TokenTable::new);

/// Per-attach owner binding stored in [`OWNER_BINDINGS`].
///
/// `NvHostCallbacks::host_ctx` carries only the opaque non-zero generational `token` (never a raw
/// pointer to heap memory), so even a stale worker thread invoking a copied `NvHostCallbacks`
/// after `detach_app` or `SurfaceRuntime::drop` can never cause use-after-free.
pub(crate) struct OwnerBinding {
    pub(super) owner_tag: u64,
    token: usize,
    pub(super) active: AtomicBool,
    pub(super) frame_requested: AtomicBool,
    pub(super) shared: Arc<HostRouterShared>,
}

/// Owned handle to one registered [`OwnerBinding`]; dropping it deactivates and unregisters the
/// token even during stack unwinding.
pub(crate) struct OwnerBindingHandle {
    inner: Arc<OwnerBinding>,
}

impl OwnerBindingHandle {
    pub(super) fn register(owner_tag: u64, shared: Arc<HostRouterShared>) -> Self {
        let mut inner = None;
        OWNER_BINDINGS.insert_with(|token| {
            let binding = Arc::new(OwnerBinding {
                owner_tag,
                token,
                active: AtomicBool::new(true),
                frame_requested: AtomicBool::new(false),
                shared,
            });
            inner = Some(Arc::clone(&binding));
            binding
        });
        Self { inner: inner.expect("insert_with builds the binding") }
    }

    #[inline]
    pub(crate) fn owner_tag(&self) -> u64 {
        self.inner.owner_tag
    }

    #[inline]
    pub(crate) fn take_frame_requested(&self) -> bool {
        self.inner.frame_requested.swap(false, Ordering::AcqRel)
    }

    /// Marks the binding inactive and removes its entry from [`OWNER_BINDINGS`] so no future
    /// FFI calls can resolve it (idempotent).
    pub(crate) fn deactivate(&self) {
        self.inner.active.store(false, Ordering::Release);
        drop(OWNER_BINDINGS.remove(self.inner.token));
    }

    /// Returns the C-ABI [`NvHostCallbacks`] carrying the opaque non-zero generational token.
    pub(crate) fn callbacks(&self) -> NvHostCallbacks {
        NvHostCallbacks {
            host_ctx: std::ptr::without_provenance_mut(self.inner.token),
            invoke: Some(super::router_invoke),
            channel_publish: Some(super::router_channel_publish),
        }
    }
}

impl Drop for OwnerBindingHandle {
    fn drop(&mut self) {
        self.deactivate();
    }
}

#[inline]
pub(super) fn lookup_owner_binding(host_ctx: *mut c_void) -> Option<Arc<OwnerBinding>> {
    OWNER_BINDINGS.with(host_ctx.addr(), Arc::clone)
}

const TLS_INLINE_SLOTS: usize = 8;

struct ActiveThreadSlots {
    inline: [(usize, usize); TLS_INLINE_SLOTS],
    overflow: Vec<(usize, usize)>,
}

impl ActiveThreadSlots {
    const fn new() -> Self {
        Self {
            inline: [(0, 0); TLS_INLINE_SLOTS],
            overflow: Vec::new(),
        }
    }

    fn inc(&mut self, addr: usize) {
        let mut free: Option<usize> = None;
        for (i, entry) in self.inline.iter_mut().enumerate() {
            if entry.0 == addr {
                entry.1 += 1;
                return;
            }
            if entry.1 == 0 && free.is_none() {
                free = Some(i);
            }
        }
        if let Some(entry) = self.overflow.iter_mut().find(|e| e.0 == addr) {
            entry.1 += 1;
            return;
        }
        if let Some(i) = free {
            self.inline[i] = (addr, 1);
        } else {
            self.overflow.push((addr, 1));
        }
    }

    fn dec(&mut self, addr: usize) {
        for entry in &mut self.inline {
            if entry.0 == addr && entry.1 > 0 {
                entry.1 -= 1;
                if entry.1 == 0 {
                    entry.0 = 0;
                }
                return;
            }
        }
        if let Some(pos) = self.overflow.iter().position(|e| e.0 == addr) {
            if self.overflow[pos].1 > 1 {
                self.overflow[pos].1 -= 1;
            } else {
                self.overflow.swap_remove(pos);
            }
        }
    }

    fn count(&self, addr: usize) -> usize {
        for entry in &self.inline {
            if entry.0 == addr {
                return entry.1;
            }
        }
        self.overflow
            .iter()
            .find(|e| e.0 == addr)
            .map_or(0, |e| e.1)
    }
}

thread_local! {
    static ACTIVE_CB_SLOTS: RefCell<ActiveThreadSlots> = const { RefCell::new(ActiveThreadSlots::new()) };
}

fn current_thread_slot_count(addr: usize) -> usize {
    ACTIVE_CB_SLOTS
        .try_with(|cell| cell.borrow().count(addr))
        .unwrap_or(0)
}

/// Ref-counted host C-callback slot supporting lock-free hot entry, same-thread re-entrant
/// replacement without self-deadlock, and synchronous cross-thread drain on clear/destroy so hosts
/// can safely free callback context pointers.
pub(super) struct DrainingSlot<T: Copy> {
    value: T,
    in_flight: AtomicUsize,
    waiters: AtomicUsize,
    drain_mu: Mutex<()>,
    drain_cv: Condvar,
}

impl<T: Copy> DrainingSlot<T> {
    pub(super) fn new(value: T) -> Arc<Self> {
        Arc::new(Self {
            value,
            in_flight: AtomicUsize::new(0),
            waiters: AtomicUsize::new(0),
            drain_mu: Mutex::new(()),
            drain_cv: Condvar::new(),
        })
    }

    /// Registers an active call on this slot BEFORE releasing the owning `RwLock` read guard.
    #[inline]
    pub(super) fn enter(self: &Arc<Self>) -> DrainingSlotGuard<T> {
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        let addr = Arc::as_ptr(self) as usize;
        let tls_tracked = ACTIVE_CB_SLOTS
            .try_with(|cell| cell.borrow_mut().inc(addr))
            .is_ok();
        DrainingSlotGuard {
            slot: Arc::clone(self),
            addr,
            tls_tracked,
        }
    }

    /// Waits for all OTHER threads currently executing callbacks on this slot to return, while
    /// returning immediately for any calls active on the current thread (avoiding self-deadlock).
    pub(super) fn drain_other_threads(&self) {
        let addr = std::ptr::from_ref(self) as usize;
        let mine = current_thread_slot_count(addr);
        if self.in_flight.load(Ordering::SeqCst) <= mine {
            return;
        }
        let mut guard = self.drain_mu.lock().unwrap_or_else(|e| e.into_inner());
        self.waiters.fetch_add(1, Ordering::SeqCst);
        while self.in_flight.load(Ordering::SeqCst) > mine {
            guard = self.drain_cv.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
        self.waiters.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) struct DrainingSlotGuard<T: Copy> {
    slot: Arc<DrainingSlot<T>>,
    addr: usize,
    tls_tracked: bool,
}

impl<T: Copy> DrainingSlotGuard<T> {
    #[inline]
    pub(super) fn value(&self) -> T {
        self.slot.value
    }
}

impl<T: Copy> Drop for DrainingSlotGuard<T> {
    fn drop(&mut self) {
        if self.tls_tracked {
            let _ = ACTIVE_CB_SLOTS.try_with(|cell| cell.borrow_mut().dec(self.addr));
        }
        self.slot.in_flight.fetch_sub(1, Ordering::SeqCst);
        if self.slot.waiters.load(Ordering::SeqCst) > 0 {
            let _g = self.slot.drain_mu.lock().unwrap_or_else(|e| e.into_inner());
            self.slot.drain_cv.notify_all();
        }
    }
}

pub(super) type CallbacksSlot = DrainingSlot<NvHostCallbacks>;
pub(super) type SlotCallGuard = DrainingSlotGuard<NvHostCallbacks>;

impl SlotCallGuard {
    #[inline]
    pub(super) fn callbacks(&self) -> NvHostCallbacks {
        self.value()
    }
}

/// Host-side event observer callback + opaque context stored in a [`DrainingSlot`].
#[derive(Clone, Copy)]
pub(super) struct HostEventObserver {
    pub(super) cb: NvHostEventCallbackFn,
    pub(super) ctx: *mut c_void,
}

// SAFETY: Host contract guarantees `cb(ctx, ...)` is thread-safe and valid until cleared & drained.
unsafe impl Send for HostEventObserver {}
// SAFETY: Host contract guarantees `cb(ctx, ...)` is thread-safe and valid until cleared & drained.
unsafe impl Sync for HostEventObserver {}

pub(super) type EventObserverSlot = DrainingSlot<HostEventObserver>;

