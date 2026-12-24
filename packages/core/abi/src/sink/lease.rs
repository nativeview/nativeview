//! Leases on registered host ops: [`HostOpsKeepAlive`] and [`HostOpsLease`] keep a table usable, and
//! [`UnregisteredOps`] waits until nobody holds one any more.

use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use super::owned_ops::OwnedOpsPin;
#[cfg(doc)]
use super::{owned_ops::OwnedHostOps, registry::DirectHostRegistry};
const LEASE_UNREGISTERED_BIT: usize = 1usize << (usize::BITS - 1);
const LEASE_COUNT_MASK: usize = !LEASE_UNREGISTERED_BIT;

/// Single-atomic lease counter + `UNREGISTERED` bit (`state = (unregistered << MSB) | count`)
/// eliminating the two-atomic Dekker store-buffering lost-wakeup race on teardown.
pub(super) struct RegistryLeaseState {
    state: AtomicUsize,
    wait_mu: Mutex<()>,
    wait_cv: Condvar,
}

impl RegistryLeaseState {
    pub(super) fn new() -> Self {
        Self {
            state: AtomicUsize::new(0),
            wait_mu: Mutex::new(()),
            wait_cv: Condvar::new(),
        }
    }

    #[inline]
    pub(super) fn has_active(&self) -> bool {
        (self.state.load(Ordering::Acquire) & LEASE_COUNT_MASK) > 0
    }

    #[inline]
    fn acquire_count(&self) {
        let prev = self.state.fetch_add(1, Ordering::AcqRel);
        debug_assert!((prev & LEASE_COUNT_MASK) < LEASE_COUNT_MASK);
    }

    #[inline]
    fn release_count(&self) {
        let prev = self.state.fetch_sub(1, Ordering::AcqRel);
        if (prev & LEASE_COUNT_MASK) == 1 && (prev & LEASE_UNREGISTERED_BIT) != 0 {
            let _guard = self.wait_mu.lock().unwrap_or_else(|e| e.into_inner());
            self.wait_cv.notify_all();
        }
    }

    #[inline]
    pub(super) fn mark_unregistered(&self) {
        self.state.fetch_or(LEASE_UNREGISTERED_BIT, Ordering::AcqRel);
    }

    /// Waits until every lease of an entry marked by [`Self::mark_unregistered`] is released.
    fn wait_released(&self) {
        if (self.state.load(Ordering::Acquire) & LEASE_COUNT_MASK) == 0 {
            return;
        }
        let mut guard = self.wait_mu.lock().unwrap_or_else(|e| e.into_inner());
        while (self.state.load(Ordering::Acquire) & LEASE_COUNT_MASK) > 0 {
            guard = self.wait_cv.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Ops that [`DirectHostRegistry::begin_unregister`] took out of the registry. Callers that found them
/// before may still hold a lease.
pub struct UnregisteredOps {
    /// Rust-owned ops stay alive with their leases; only the memory of foreign ones must be waited for.
    foreign_lease: Option<Arc<RegistryLeaseState>>,
}

impl UnregisteredOps {
    /// `foreign_lease` is the lease of an entry whose memory belongs to a foreign host.
    pub(super) fn new(foreign_lease: Option<Arc<RegistryLeaseState>>) -> Self {
        Self { foreign_lease }
    }

    /// Returns once no caller uses the ops any more: their memory may be freed.
    pub fn wait(self) {
        if let Some(lease) = self.foreign_lease {
            lease.wait_released();
        }
    }
}

/// Refcounted keep-alive handle pinning a registered `NvMod<Name>HostOps` table (and its
/// `host_ctx`) in memory for the lifetime of a client, surface binding, or in-flight async cancel.
///
/// - For Rust [`OwnedHostOps`] entries: retains an `Arc` keeping both `Box<Ops>` and `host_ctx`
///   alive even after `OwnedHostOps` is dropped and unregistered (100% sound in safe Rust).
/// - For foreign raw entries registered via [`DirectHostRegistry::register`]: tracks active lease
///   count so [`DirectHostRegistry::unregister_and_wait`] quiesces concurrent readers before
///   foreign memory is freed.
pub struct HostOpsKeepAlive {
    pin: Option<Arc<OwnedOpsPin>>,
    lease: Option<Arc<RegistryLeaseState>>,
}

impl HostOpsKeepAlive {
    #[inline]
    pub(super) fn from_owned_pin(pin: Arc<OwnedOpsPin>) -> Self {
        Self {
            pin: Some(pin),
            lease: None,
        }
    }

    #[inline]
    pub(super) fn from_registry_slot(pin: Option<Arc<OwnedOpsPin>>, lease: Arc<RegistryLeaseState>) -> Self {
        lease.acquire_count();
        Self {
            pin,
            lease: Some(lease),
        }
    }
}

impl Clone for HostOpsKeepAlive {
    #[inline]
    fn clone(&self) -> Self {
        if let Some(ref lease) = self.lease {
            lease.acquire_count();
        }
        Self {
            pin: self.pin.as_ref().map(Arc::clone),
            lease: self.lease.as_ref().map(Arc::clone),
        }
    }
}

impl Drop for HostOpsKeepAlive {
    #[inline]
    fn drop(&mut self) {
        if let Some(lease) = self.lease.take() {
            lease.release_count();
        }
        drop(self.pin.take());
    }
}

/// Typed, lifetime-sound lease over a registered `NvMod<Name>HostOps` table.
pub struct HostOpsLease<T> {
    ops: NonNull<T>,
    keep_alive: HostOpsKeepAlive,
}

// SAFETY: `ops` points to an immutable `Send + Sync` ops table kept alive by `keep_alive`.
unsafe impl<T: Send + Sync> Send for HostOpsLease<T> {}
// SAFETY: Shared references expose only `&T` over the immutable ops table kept alive by `keep_alive`.
unsafe impl<T: Send + Sync> Sync for HostOpsLease<T> {}

impl<T> Clone for HostOpsLease<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            ops: self.ops,
            keep_alive: self.keep_alive.clone(),
        }
    }
}

impl<T> HostOpsLease<T> {
    #[inline]
    pub(super) fn new(ops: NonNull<T>, keep_alive: HostOpsKeepAlive) -> Self {
        Self { ops, keep_alive }
    }

    /// Returns the raw pointer to the leased host ops table.
    #[must_use]
    #[inline]
    pub fn as_ptr(&self) -> *const T { self.ops.as_ptr() }

    /// Borrows the leased host ops table.
    #[must_use]
    #[inline]
    pub fn ops(&self) -> &T {
        // SAFETY: `self.keep_alive` pins the underlying ops table for the lifetime of `&self`.
        unsafe { self.ops.as_ref() }
    }

    /// Clones the underlying [`HostOpsKeepAlive`] lease guard.
    #[must_use]
    #[inline]
    pub fn keep_alive(&self) -> HostOpsKeepAlive { self.keep_alive.clone() }

    /// Splits this lease into its raw ops pointer and keep-alive guard.
    #[must_use]
    #[inline]
    pub fn into_parts(self) -> (*const T, HostOpsKeepAlive) { (self.ops.as_ptr(), self.keep_alive) }
}
