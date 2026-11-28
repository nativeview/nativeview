//! Process-wide non-reloaded Direct-First `HostOps` registry ([`DirectHostRegistry`]),
//! lifetime-sound refcounted leases ([`HostOpsKeepAlive`], [`HostOpsLease`]), and RAII Rust-host
//! ops owner ([`OwnedHostOps`]) for bridging Rust `Arc<dyn Backend>` implementations across
//! `cdylib` / `dlopen` boundaries without ever exposing `ServiceSlots` or `TypeId`s.

use core::ffi::c_void;
use core::mem::{align_of, size_of};
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};

use super::direct::{DirectOpsHeader, NveModStatus, NVE_DIRECT_ABI_VERSION};
use crate::id::InterfaceId;

struct OwnedOpsPin {
    ops: *const c_void,
    host_ctx: *mut c_void,
    drop_all: unsafe fn(*const c_void, *mut c_void),
}

// SAFETY: `OwnedHostOps::new` guarantees `ops` is an immutable `Send + Sync` C fn-pointer table
// and `host_ctx` is a `Send + Sync` erased context released once by `drop_all`.
unsafe impl Send for OwnedOpsPin {}
// SAFETY: Shared references never mutate `ops` or `host_ctx`; `drop_all` runs only when the final
// `Arc<OwnedOpsPin>` drops.
unsafe impl Sync for OwnedOpsPin {}

impl Drop for OwnedOpsPin {
    fn drop(&mut self) {
        // SAFETY: `OwnedHostOps::new` guarantees `drop_all` frees `ops` and `host_ctx` once after
        // all `Arc<OwnedOpsPin>` clones have been dropped.
        unsafe { (self.drop_all)(self.ops, self.host_ctx) };
    }
}

const LEASE_UNREGISTERED_BIT: usize = 1usize << (usize::BITS - 1);
const LEASE_COUNT_MASK: usize = !LEASE_UNREGISTERED_BIT;

/// Single-atomic lease counter + `UNREGISTERED` bit (`state = (unregistered << MSB) | count`)
/// eliminating the two-atomic Dekker store-buffering lost-wakeup race on teardown.
struct RegistryLeaseState {
    state: AtomicUsize,
    wait_mu: Mutex<()>,
    wait_cv: Condvar,
}

impl RegistryLeaseState {
    fn new() -> Self {
        Self {
            state: AtomicUsize::new(0),
            wait_mu: Mutex::new(()),
            wait_cv: Condvar::new(),
        }
    }

    #[inline]
    fn has_active(&self) -> bool {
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
    fn mark_unregistered(&self) {
        self.state.fetch_or(LEASE_UNREGISTERED_BIT, Ordering::AcqRel);
    }

    fn mark_unregistered_and_wait(&self) {
        let prev = self.state.fetch_or(LEASE_UNREGISTERED_BIT, Ordering::AcqRel);
        if (prev & LEASE_COUNT_MASK) == 0 {
            return;
        }
        let mut guard = self.wait_mu.lock().unwrap_or_else(|e| e.into_inner());
        while (self.state.load(Ordering::Acquire) & LEASE_COUNT_MASK) > 0 {
            guard = self.wait_cv.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Refcounted keep-alive handle pinning a registered `NveMod<Name>HostOps` table (and its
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
    fn from_owned_pin(pin: Arc<OwnedOpsPin>) -> Self {
        Self {
            pin: Some(pin),
            lease: None,
        }
    }

    #[inline]
    fn from_registry_slot(pin: Option<Arc<OwnedOpsPin>>, lease: Arc<RegistryLeaseState>) -> Self {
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

/// Typed, lifetime-sound lease over a registered `NveMod<Name>HostOps` table.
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
    #[must_use]
    #[inline]
    pub fn as_ptr(&self) -> *const T { self.ops.as_ptr() }

    #[must_use]
    #[inline]
    pub fn ops(&self) -> &T {
        // SAFETY: `self.keep_alive` pins the underlying ops table for the lifetime of `&self`.
        unsafe { self.ops.as_ref() }
    }

    #[must_use]
    #[inline]
    pub fn keep_alive(&self) -> HostOpsKeepAlive { self.keep_alive.clone() }

    #[must_use]
    #[inline]
    pub fn into_parts(self) -> (*const T, HostOpsKeepAlive) { (self.ops.as_ptr(), self.keep_alive) }
}

struct RegisteredOps {
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
    ops_size: usize,
    host_ctx: *const c_void,
    pin: Option<Arc<OwnedOpsPin>>,
    lease: Arc<RegistryLeaseState>,
}

// SAFETY: Registered `NveMod<Name>HostOps` structs are immutable C function-pointer tables
// guaranteed to remain valid until unregistered and all active leases release.
unsafe impl Send for RegisteredOps {}
// SAFETY: Shared read access across threads only reads immutable metadata and bumps refcounts.
unsafe impl Sync for RegisteredOps {}

/// Non-reloaded process-global registry mapping `(InterfaceId, schema_hash)` to registered
/// `NveMod<Name>HostOps` tables with refcounted lease tracking.
pub struct DirectHostRegistry {
    entries: RwLock<Vec<RegisteredOps>>,
}

impl DirectHostRegistry {
    /// Returns the process-global direct host-ops registry.
    #[inline]
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<DirectHostRegistry> = OnceLock::new();
        GLOBAL.get_or_init(Self::new)
    }

    #[must_use]
    pub fn new() -> Self {
        let entries = RwLock::new(Vec::new());
        // Prime lock storage eagerly so hot-path lookups never lazily allocate.
        drop(entries.read());
        Self { entries }
    }

    fn insert_entry(
        &self,
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
        ops_size: usize,
        host_ctx: *const c_void,
        pin: Option<Arc<OwnedOpsPin>>,
    ) -> NveModStatus {
        let mut guard = self.entries.write().unwrap_or_else(|e| e.into_inner());
        let entry = RegisteredOps {
            interface_id,
            schema_hash,
            ops,
            ops_size,
            host_ctx,
            pin,
            lease: Arc::new(RegistryLeaseState::new()),
        };
        if let Some(existing) = guard
            .iter_mut()
            .find(|e| e.interface_id == interface_id && e.schema_hash == schema_hash)
        {
            // Refuse to silently evict a raw foreign ops table with active leases (caller must
            // call `unregister_and_wait` first so concurrent readers quiesce before replacement).
            if existing.pin.is_none() && existing.lease.has_active() {
                return NveModStatus::InvalidArg;
            }
            existing.lease.mark_unregistered();
            *existing = entry;
        } else {
            guard.push(entry);
        }
        NveModStatus::Ok
    }

    /// Safely registers an [`OwnedHostOps<T>`] backed by an `Arc` keep-alive pin.
    pub fn register_owned<T>(&self, owned: &OwnedHostOps<T>) -> NveModStatus {
        let ops = owned.ops.as_ptr().cast::<c_void>();
        let ops_size = size_of::<T>();
        // SAFETY: `OwnedHostOps::new` guarantees `ops` is initialized and starts with `DirectOpsHeader`.
        let hdr = unsafe { *ops.cast::<DirectOpsHeader>() };
        if hdr.abi_version != NVE_DIRECT_ABI_VERSION
            || hdr.interface_id != owned.interface_id
            || hdr.schema_hash != owned.schema_hash
        {
            return NveModStatus::SchemaMismatch;
        }
        if (hdr.struct_size as usize) != ops_size {
            return NveModStatus::InvalidArg;
        }
        self.insert_entry(
            owned.interface_id,
            owned.schema_hash,
            ops,
            ops_size,
            owned.pin.host_ctx.cast_const(),
            Some(Arc::clone(&owned.pin)),
        )
    }

    /// Validates `ops`'s [`DirectOpsHeader`] and registers (or replaces) `(interface_id, schema_hash)`.
    ///
    /// # Safety
    /// When `ops` is non-null and `ops_size >= size_of::<DirectOpsHeader>()`, `ops` must point to
    /// an initialized, properly aligned `NveMod<Name>HostOps` struct of `ops_size` bytes that stays
    /// valid until [`Self::unregister_and_wait`] returns.
    pub unsafe fn register(
        &self,
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
        ops_size: usize,
    ) -> NveModStatus {
        if ops.is_null()
            || ops_size < size_of::<DirectOpsHeader>()
            || !ops.cast::<DirectOpsHeader>().is_aligned()
        {
            return NveModStatus::InvalidArg;
        }
        // SAFETY: Checked non-null, aligned, and at least `size_of::<DirectOpsHeader>()` bytes.
        let hdr = unsafe { *ops.cast::<DirectOpsHeader>() };
        if hdr.abi_version != NVE_DIRECT_ABI_VERSION
            || hdr.interface_id != interface_id
            || hdr.schema_hash != schema_hash
        {
            return NveModStatus::SchemaMismatch;
        }
        if (hdr.struct_size as usize) != ops_size {
            return NveModStatus::InvalidArg;
        }
        let host_ctx = if ops_size >= size_of::<DirectOpsHeader>() + size_of::<*const c_void>() {
            // SAFETY: Every `NveMod<Name>HostOps` places `host_ctx: *mut c_void` immediately at
            // offset 24 (aligned to pointer size because 24 is a multiple of 8).
            let ctx_ptr = unsafe { ops.cast::<u8>().add(size_of::<DirectOpsHeader>()) };
            if ctx_ptr.cast::<*const c_void>().is_aligned() {
                // SAFETY: Checked bounds and pointer alignment above.
                unsafe { *ctx_ptr.cast::<*const c_void>() }
            } else {
                core::ptr::null()
            }
        } else {
            core::ptr::null()
        };
        self.insert_entry(interface_id, schema_hash, ops, ops_size, host_ctx, None)
    }

    /// Unregisters `(interface_id, schema_hash)` iff the currently registered pointer equals `ops`
    /// without blocking (existing [`HostOpsKeepAlive`] leases continue keeping Rust-owned ops alive).
    pub fn unregister(&self, interface_id: InterfaceId, schema_hash: u64, ops: *const c_void) -> bool {
        let removed = {
            let mut guard = self.entries.write().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .position(|e| e.interface_id == interface_id && e.schema_hash == schema_hash && e.ops == ops)
                .map(|pos| guard.swap_remove(pos))
        };
        if let Some(entry) = removed {
            entry.lease.mark_unregistered();
            true
        } else {
            false
        }
    }

    /// Unregisters `(interface_id, schema_hash)` iff the currently registered pointer equals `ops`,
    /// and for non-Rust raw foreign entries waits until every active [`HostOpsKeepAlive`] lease has
    /// been released so foreign host teardown cannot UAF concurrent callers.
    pub fn unregister_and_wait(
        &self,
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
    ) -> bool {
        let removed = {
            let mut guard = self.entries.write().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .position(|e| e.interface_id == interface_id && e.schema_hash == schema_hash && e.ops == ops)
                .map(|pos| guard.swap_remove(pos))
        };
        let Some(entry) = removed else {
            return false;
        };
        if entry.pin.is_none() {
            entry.lease.mark_unregistered_and_wait();
        } else {
            entry.lease.mark_unregistered();
        }
        true
    }

    /// Resolves `(interface_id, schema_hash)` with `ops_size >= expected_size` and atomically
    /// acquires a [`HostOpsKeepAlive`] lease before releasing the registry lock.
    #[must_use]
    pub fn acquire_raw(
        &self,
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> Option<(*const c_void, HostOpsKeepAlive)> {
        let guard = self.entries.read().unwrap_or_else(|e| e.into_inner());
        for e in guard.iter() {
            if e.interface_id == interface_id
                && e.schema_hash == schema_hash
                && e.ops_size >= expected_size
            {
                let keep_alive =
                    HostOpsKeepAlive::from_registry_slot(e.pin.as_ref().map(Arc::clone), Arc::clone(&e.lease));
                return Some((e.ops, keep_alive));
            }
        }
        None
    }

    /// Resolves a typed [`HostOpsLease<T>`] keeping the ops table and `host_ctx` valid for the
    /// lifetime of the returned lease.
    #[must_use]
    pub fn acquire<T>(&self, interface_id: InterfaceId, schema_hash: u64) -> Option<HostOpsLease<T>> {
        let (ptr, keep_alive) = self.acquire_raw(interface_id, schema_hash, size_of::<T>())?;
        let typed = ptr.cast::<T>();
        if typed.is_null() || !typed.is_aligned() {
            return None;
        }
        let ops = NonNull::new(typed.cast_mut())?;
        Some(HostOpsLease { ops, keep_alive })
    }

    /// Acquires a [`HostOpsKeepAlive`] matching `host_ctx` (used by `DirectAsyncSlab` to pin a
    /// registered backend's `cancel_ctx` across reload cancellation).
    #[must_use]
    pub fn acquire_keep_alive_for_host_ctx(&self, host_ctx: *const c_void) -> Option<HostOpsKeepAlive> {
        if host_ctx.is_null() {
            return None;
        }
        let guard = self.entries.read().unwrap_or_else(|e| e.into_inner());
        for e in guard.iter() {
            if e.host_ctx == host_ctx {
                return Some(HostOpsKeepAlive::from_registry_slot(
                    e.pin.as_ref().map(Arc::clone),
                    Arc::clone(&e.lease),
                ));
            }
        }
        None
    }

    /// Raw lookup without acquiring a lease (prefer [`Self::acquire`] / [`Self::acquire_raw`]).
    #[must_use]
    pub fn get_raw(
        &self,
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const c_void {
        let guard = self.entries.read().unwrap_or_else(|e| e.into_inner());
        for e in guard.iter() {
            if e.interface_id == interface_id
                && e.schema_hash == schema_hash
                && e.ops_size >= expected_size
            {
                return e.ops;
            }
        }
        core::ptr::null()
    }

    /// Typed convenience wrapper over [`Self::get_raw`] (prefer [`Self::acquire`]).
    #[must_use]
    pub fn get<T>(&self, interface_id: InterfaceId, schema_hash: u64) -> Option<*const T> {
        let ptr = self.get_raw(interface_id, schema_hash, size_of::<T>());
        if ptr.is_null() || !ptr.cast::<T>().is_aligned() {
            None
        } else {
            Some(ptr.cast::<T>())
        }
    }
}

impl Default for DirectHostRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Validates and registers a `NveMod<Name>HostOps` struct in [`DirectHostRegistry::global`].
///
/// # Safety
/// See [`DirectHostRegistry::register`].
pub unsafe extern "C" fn register_direct_host_ops(
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
    ops_size: usize,
) -> i32 {
    // SAFETY: Forwarded caller contract.
    unsafe { DirectHostRegistry::global().register(interface_id, schema_hash, ops, ops_size) }
        .as_i32()
}

/// Looks up a registered `NveMod<Name>HostOps` struct from [`DirectHostRegistry::global`].
#[must_use]
pub extern "C" fn get_direct_host_ops(
    _env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    DirectHostRegistry::global().get_raw(interface_id, schema_hash, expected_size)
}

/// RAII owner of a heap-pinned, reference-counted `NveMod<Name>HostOps` table wrapping a Rust
/// `Arc<B>` backend (emitted by generated `box_<snake>_host_ops` for `impl = "host"` modules).
///
/// Dropping `OwnedHostOps<T>` unregisters the table from [`DirectHostRegistry::global`], while any
/// live [`HostOpsLease<T>`] or [`HostOpsKeepAlive`] keeps both the ops table and `host_ctx` valid
/// until the final lease drops (guaranteeing zero UAF in safe Rust).
pub struct OwnedHostOps<T> {
    ops: NonNull<T>,
    interface_id: InterfaceId,
    schema_hash: u64,
    pin: Arc<OwnedOpsPin>,
    registered_global: AtomicBool,
}

// SAFETY: `OwnedHostOps<T>` owns a refcounted immutable `T` ops table and a `Send + Sync` context.
unsafe impl<T: Send> Send for OwnedHostOps<T> {}
// SAFETY: Shared references only expose `&T` / `*const T`, `HostOpsKeepAlive`, and atomic state.
unsafe impl<T: Sync> Sync for OwnedHostOps<T> {}

impl<T> OwnedHostOps<T> {
    /// Wraps a freshly constructed `ops` table and its owned erased `host_ctx` (freed by
    /// `drop_ctx` once the final [`OwnedHostOps`] / [`HostOpsKeepAlive`] drops).
    ///
    /// # Safety
    /// - `T` must start with a valid [`DirectOpsHeader`] at offset 0 (`size_of::<T>() >= 24`,
    ///   `align_of::<T>() >= align_of::<DirectOpsHeader>()`).
    /// - `drop_ctx(host_ctx)` must safely release `host_ctx` exactly once when invoked.
    pub unsafe fn new(
        ops: T,
        interface_id: InterfaceId,
        schema_hash: u64,
        host_ctx: *mut c_void,
        drop_ctx: unsafe fn(*mut c_void),
    ) -> Self {
        const {
            assert!(size_of::<T>() >= size_of::<DirectOpsHeader>());
            assert!(align_of::<T>() >= align_of::<DirectOpsHeader>());
        }
        // Store the boxed `ops` alongside `(host_ctx, drop_ctx)` inside one `#[repr(C)]`
        // allocation so `ops` is at offset 0 and freed once when the final `Arc<OwnedOpsPin>` drops.
        #[repr(C)]
        struct ReprCOpsAndCtx<T> {
            ops: T,
            host_ctx: *mut c_void,
            drop_ctx: unsafe fn(*mut c_void),
        }
        unsafe fn drop_repr_c<T>(ops_ptr: *const c_void, _ctx: *mut c_void) {
            // SAFETY: `ops` is field 0 of `#[repr(C)] ReprCOpsAndCtx<T>`, so `ops_ptr` is the
            // exact allocation base returned by `Box::into_raw`.
            let container = unsafe { Box::from_raw(ops_ptr.cast_mut().cast::<ReprCOpsAndCtx<T>>()) };
            let ctx = container.host_ctx;
            let drop_ctx = container.drop_ctx;
            drop(container);
            if !ctx.is_null() {
                // SAFETY: Caller contract of `OwnedHostOps::new`.
                unsafe { drop_ctx(ctx) };
            }
        }
        let raw_box = Box::into_raw(Box::new(ReprCOpsAndCtx {
            ops,
            host_ctx,
            drop_ctx,
        }));
        let ops_ptr = raw_box.cast::<T>();
        // SAFETY: `Box::into_raw` is always non-null.
        let ops = unsafe { NonNull::new_unchecked(ops_ptr) };
        let pin = Arc::new(OwnedOpsPin {
            ops: ops_ptr.cast::<c_void>(),
            host_ctx,
            drop_all: drop_repr_c::<T>,
        });
        Self {
            ops,
            interface_id,
            schema_hash,
            pin,
            registered_global: AtomicBool::new(false),
        }
    }

    #[must_use]
    #[inline]
    pub fn ops(&self) -> &T {
        // SAFETY: Pinned for the lifetime of `self.pin`.
        unsafe { self.ops.as_ref() }
    }

    #[must_use]
    #[inline]
    pub fn as_ptr(&self) -> *const T { self.ops.as_ptr() }

    #[must_use]
    #[inline]
    pub fn keep_alive(&self) -> HostOpsKeepAlive { HostOpsKeepAlive::from_owned_pin(Arc::clone(&self.pin)) }

    #[must_use]
    #[inline]
    pub fn lease(&self) -> HostOpsLease<T> {
        HostOpsLease { ops: self.ops, keep_alive: self.keep_alive() }
    }

    #[must_use]
    #[inline]
    pub fn interface_id(&self) -> InterfaceId { self.interface_id }

    #[must_use]
    #[inline]
    pub fn schema_hash(&self) -> u64 { self.schema_hash }

    /// Safely registers this ops table in [`DirectHostRegistry::global`] (auto-unregistered on drop).
    pub fn register_global(&self) -> NveModStatus {
        let status = DirectHostRegistry::global().register_owned(self);
        if status.is_ok() {
            self.registered_global.store(true, Ordering::Release);
        }
        status
    }

    /// Unregisters this ops table from [`DirectHostRegistry::global`] early.
    pub fn unregister_global(&self) {
        if self.registered_global.swap(false, Ordering::AcqRel) {
            DirectHostRegistry::global().unregister(
                self.interface_id,
                self.schema_hash,
                self.ops.as_ptr().cast::<c_void>(),
            );
        }
    }
}

impl<T> AsRef<T> for OwnedHostOps<T> {
    #[inline]
    fn as_ref(&self) -> &T {
        self.ops()
    }
}

impl<T> Drop for OwnedHostOps<T> {
    fn drop(&mut self) {
        self.unregister_global();
    }
}
