//! Process-wide non-reloaded Direct-First `HostOps` registry ([`DirectHostRegistry`]),
//! lifetime-sound refcounted leases ([`HostOpsKeepAlive`], [`HostOpsLease`]), and RAII Rust-host
//! ops owner ([`OwnedHostOps`]) for bridging Rust `Arc<dyn Backend>` implementations across
//! `cdylib` / `dlopen` boundaries without ever exposing `ServiceSlots` or `TypeId`s.

use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};

use super::direct::{
    DirectOpsHeader, NvDirectSurfaceTeardownFn, NvModStatus, NV_DIRECT_ABI_VERSION,
};
use super::owned_ops::{extract_ops_host_ctx, OwnedHostOps, OwnedOpsPin};
use super::SurfaceToken;
use crate::id::InterfaceId;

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

struct RegisteredOps {
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
    ops_size: usize,
    host_ctx: *const c_void,
    teardown_fn: Option<NvDirectSurfaceTeardownFn>,
    pin: Option<Arc<OwnedOpsPin>>,
    lease: Arc<RegistryLeaseState>,
}

// SAFETY: Registered `NvMod<Name>HostOps` structs are immutable C function-pointer tables
// guaranteed to remain valid until unregistered and all active leases release.
unsafe impl Send for RegisteredOps {}
// SAFETY: Shared read access across threads only reads immutable metadata and bumps refcounts.
unsafe impl Sync for RegisteredOps {}

/// Non-reloaded process-global registry mapping `(InterfaceId, schema_hash)` to registered
/// `NvMod<Name>HostOps` tables with refcounted lease tracking.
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

    /// Creates an empty isolated host-ops registry.
    #[must_use]
    pub fn new() -> Self {
        let entries = RwLock::new(Vec::new());
        // Prime lock storage eagerly so hot-path lookups never lazily allocate.
        drop(entries.read());
        Self { entries }
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_entry(
        &self,
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
        ops_size: usize,
        host_ctx: *const c_void,
        teardown_fn: Option<NvDirectSurfaceTeardownFn>,
        pin: Option<Arc<OwnedOpsPin>>,
    ) -> NvModStatus {
        let replaced = {
            let mut guard = self.entries.write().unwrap_or_else(|e| e.into_inner());
            let entry = RegisteredOps {
                interface_id,
                schema_hash,
                ops,
                ops_size,
                host_ctx,
                teardown_fn,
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
                    return NvModStatus::InvalidArg;
                }
                existing.lease.mark_unregistered();
                Some(core::mem::replace(existing, entry))
            } else {
                guard.push(entry);
                None
            }
        };
        // Drop replaced `RegisteredOps` (and its `OwnedOpsPin` backend) strictly outside the
        // write lock so a backend `Drop` that inspects `DirectHostRegistry` cannot deadlock.
        drop(replaced);
        NvModStatus::Ok
    }

    /// Safely registers an [`OwnedHostOps<T>`] backed by an `Arc` keep-alive pin.
    pub fn register_owned<T>(&self, owned: &OwnedHostOps<T>) -> NvModStatus {
        let ops = owned.ops.as_ptr().cast::<c_void>();
        let ops_size = size_of::<T>();
        // SAFETY: `OwnedHostOps::new` guarantees `ops` is initialized and starts with `DirectOpsHeader`.
        let hdr = unsafe { *ops.cast::<DirectOpsHeader>() };
        if hdr.abi_version != NV_DIRECT_ABI_VERSION
            || hdr.interface_id != owned.interface_id
            || hdr.schema_hash != owned.schema_hash
        {
            return NvModStatus::SchemaMismatch;
        }
        if (hdr.struct_size as usize) != ops_size {
            return NvModStatus::InvalidArg;
        }
        // SAFETY: `ops` is aligned and readable for `ops_size` bytes.
        let teardown_fn = match unsafe { hdr.extract_surface_teardown_fn(ops, ops_size) } {
            Ok(f) => f,
            Err(status) => return status,
        };
        self.insert_entry(
            owned.interface_id,
            owned.schema_hash,
            ops,
            ops_size,
            owned.pin.host_ctx.cast_const(),
            teardown_fn,
            Some(Arc::clone(&owned.pin)),
        )
    }

    /// Validates `ops`'s [`DirectOpsHeader`] and registers (or replaces) `(interface_id, schema_hash)`.
    ///
    /// # Safety
    /// When `ops` is non-null and `ops_size >= size_of::<DirectOpsHeader>()`, `ops` must point to
    /// an initialized, properly aligned `NvMod<Name>HostOps` struct of `ops_size` bytes that stays
    /// valid until [`Self::unregister_and_wait`] returns.
    pub unsafe fn register(
        &self,
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
        ops_size: usize,
    ) -> NvModStatus {
        if ops.is_null()
            || ops_size < size_of::<DirectOpsHeader>()
            || !ops.cast::<DirectOpsHeader>().is_aligned()
        {
            return NvModStatus::InvalidArg;
        }
        // SAFETY: Checked non-null, aligned, and at least `size_of::<DirectOpsHeader>()` bytes.
        let hdr = unsafe { *ops.cast::<DirectOpsHeader>() };
        if hdr.abi_version != NV_DIRECT_ABI_VERSION
            || hdr.interface_id != interface_id
            || hdr.schema_hash != schema_hash
        {
            return NvModStatus::SchemaMismatch;
        }
        if (hdr.struct_size as usize) != ops_size {
            return NvModStatus::InvalidArg;
        }
        // SAFETY: `ops` is non-null, aligned, and readable for `ops_size` bytes.
        let teardown_fn = match unsafe { hdr.extract_surface_teardown_fn(ops, ops_size) } {
            Ok(f) => f,
            Err(status) => return status,
        };
        // SAFETY: `ops` is non-null, aligned, and readable for `ops_size` bytes.
        let host_ctx = unsafe { extract_ops_host_ctx(ops, ops_size) }
            .map_or(core::ptr::null(), |p| p.cast_const());
        self.insert_entry(
            interface_id,
            schema_hash,
            ops,
            ops_size,
            host_ctx,
            teardown_fn,
            None,
        )
    }

    /// Unregisters `(interface_id, schema_hash)` iff the currently registered pointer equals `ops`
    /// without blocking (existing [`HostOpsKeepAlive`] leases continue keeping Rust-owned ops alive).
    pub fn unregister(&self, interface_id: InterfaceId, schema_hash: u64, ops: *const c_void) -> bool {
        self.begin_unregister(interface_id, schema_hash, ops).is_some()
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
        self.begin_unregister(interface_id, schema_hash, ops)
            .map(UnregisteredOps::wait)
            .is_some()
    }

    /// The first half of [`Self::unregister_and_wait`]: nobody finds the ops any more when this
    /// returns. Their memory must outlive [`UnregisteredOps::wait`], which another thread may call.
    #[must_use = "wait for the leases before freeing the ops"]
    pub fn begin_unregister(
        &self,
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
    ) -> Option<UnregisteredOps> {
        let entry = {
            let mut guard = self.entries.write().unwrap_or_else(|e| e.into_inner());
            let pos = guard
                .iter()
                .position(|e| e.interface_id == interface_id && e.schema_hash == schema_hash && e.ops == ops)?;
            guard.swap_remove(pos)
        };
        entry.lease.mark_unregistered();
        Some(UnregisteredOps {
            foreign_lease: entry.pin.is_none().then_some(entry.lease),
        })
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

    /// Resolves the registered entry for `interface_id` (returning `(ops_ptr, schema_hash,
    /// keep_alive)`) so `nv pair` thin clients can pair `DirectHostRegistry` with
    /// [`super::wire::bridge::DirectWireBridgeRegistry`] without linking module crates.
    #[must_use]
    pub fn acquire_by_interface_id(
        &self,
        interface_id: InterfaceId,
    ) -> Option<(*const c_void, u64, HostOpsKeepAlive)> {
        let guard = self.entries.read().unwrap_or_else(|e| e.into_inner());
        for e in guard.iter() {
            if e.interface_id == interface_id {
                let keep_alive = HostOpsKeepAlive::from_registry_slot(
                    e.pin.as_ref().map(Arc::clone),
                    Arc::clone(&e.lease),
                );
                return Some((e.ops, e.schema_hash, keep_alive));
            }
        }
        None
    }

    /// Returns `true` when no Direct-FFI host ops tables are currently registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.read().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    /// Returns a diagnostic snapshot of all registered `(interface_id, schema_hash)` entries.
    #[must_use]
    pub fn registered_services_snapshot(&self) -> Vec<(InterfaceId, u64)> {
        self.entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|e| (e.interface_id, e.schema_hash))
            .collect()
    }

    /// Verifies `(interface_id, expected_schema_hash, service_name)` against registered services.
    ///
    /// Returns `Ok(true)` on exact match, `Ok(false)` when absent with no drift detected, or
    /// `Err(msg)` naming the service and both hashes/IDs on schema-hash or service-ID drift.
    pub fn verify_schema(
        &self,
        interface_id: InterfaceId,
        expected_schema_hash: u64,
        service_name: &str,
    ) -> Result<bool, String> {
        let guard = self.entries.read().unwrap_or_else(|e| e.into_inner());
        let label = if service_name.is_empty() { "<unnamed>" } else { service_name };

        if let Some(entry) = guard.iter().find(|e| e.interface_id == interface_id) {
            if entry.schema_hash == expected_schema_hash {
                return Ok(true);
            }
            return Err(format!(
                "schema mismatch for service '{label}' (service_id=0x{:08X}): client schema_hash=0x{expected_schema_hash:016X}, runtime schema_hash=0x{:016X}; rebuild the module crate to regenerate bindings",
                interface_id.0, entry.schema_hash
            ));
        }

        if !service_name.is_empty() {
            let canonical_id =
                InterfaceId(nativeview_hash::hybrid_interface_id_raw("module", service_name));
            if canonical_id != interface_id {
                if let Some(entry) = guard.iter().find(|e| e.interface_id == canonical_id) {
                    return Err(format!(
                        "service-ID/schema mismatch for service '{label}': client (service_id=0x{:08X}, schema_hash=0x{expected_schema_hash:016X}), runtime (service_id=0x{:08X}, schema_hash=0x{:016X}); rebuild the module crate to regenerate stale bindings",
                        interface_id.0, entry.interface_id.0, entry.schema_hash
                    ));
                }
                return Err(format!(
                    "service-ID mismatch for service '{label}': client sent service_id=0x{:08X} (schema_hash=0x{expected_schema_hash:016X}), expected canonical XXH64 service_id=0x{:08X}; rebuild the module crate to regenerate stale bindings",
                    interface_id.0, canonical_id.0
                ));
            }
        }

        if interface_id.0 > crate::host::NV_SERVICE_WINDOW
            && interface_id.0 < nativeview_hash::NV_HYBRID_INTERFACE_ID_BASE
            && !guard.is_empty()
        {
            let registered = guard
                .iter()
                .map(|e| format!("0x{:08X} (schema_hash=0x{:016X})", e.interface_id.0, e.schema_hash))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "service-ID mismatch for service '{label}': client uses retired manual service_id=0x{:08X} (client schema_hash=0x{expected_schema_hash:016X}); registered runtime services: [{registered}]; rebuild the module crate to regenerate stale bindings",
                interface_id.0
            ));
        }

        Ok(false)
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

    /// Notifies every registered `surface_scoped = true` host-ops entry that `surface` has been
    /// deactivated, reloaded, or destroyed.
    ///
    /// Snapshots `(teardown_fn, host_ctx, keep_alive)` under the registry read lock and releases
    /// the lock strictly before invoking any host FFI callback.
    ///
    /// # Host Callback Contract
    /// - `teardown_fn` is a `nounwind` `extern "C"` callback: unwinding across the C-ABI boundary
    ///   aborts the process, so every host thunk (generated Rust `_nv_op_on_surface_teardown`,
    ///   C++ `noexcept` / `catch (...)`, Swift/Kotlin/Dart thunks) MUST catch panics and
    ///   exceptions inside its own FFI boundary.
    /// - Because `notify_surface_teardown` holds an active [`HostOpsKeepAlive`] lease for each
    ///   snapshotted entry while calling `teardown_fn`, callbacks MUST NOT call
    ///   [`Self::unregister_and_wait`] (or `nv_runtime_unregister_host_ops`) on their own raw
    ///   foreign entry, as waiting for leases to drain would deadlock (matching
    ///   `DirectAsyncSlab::invalidate_surface`). Non-blocking [`Self::unregister`] is safe.
    pub fn notify_surface_teardown(&self, surface: SurfaceToken) {
        let surface = surface.canonicalize();
        if surface.is_null() {
            return;
        }
        let targets: Vec<(NvDirectSurfaceTeardownFn, *mut c_void, HostOpsKeepAlive)> = {
            let guard = self.entries.read().unwrap_or_else(|e| e.into_inner());
            let mut out = Vec::new();
            for e in guard.iter() {
                if let Some(teardown_fn) = e.teardown_fn {
                    let keep_alive = HostOpsKeepAlive::from_registry_slot(
                        e.pin.as_ref().map(Arc::clone),
                        Arc::clone(&e.lease),
                    );
                    out.push((teardown_fn, e.host_ctx.cast_mut(), keep_alive));
                }
            }
            out
        };
        for (teardown_fn, host_ctx, _keep_alive) in targets {
            // SAFETY: `_keep_alive` pins both the ops table and `host_ctx` for this call;
            // `teardown_fn` is a `nounwind` `extern "C"` thunk.
            unsafe { teardown_fn(host_ctx, surface) };
        }
    }
}

impl Default for DirectHostRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Validates and registers a `NvMod<Name>HostOps` struct in [`DirectHostRegistry::global`].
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

/// Looks up a registered `NvMod<Name>HostOps` struct from [`DirectHostRegistry::global`].
#[must_use]
pub extern "C" fn get_direct_host_ops(
    _env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    DirectHostRegistry::global().get_raw(interface_id, schema_hash, expected_size)
}
