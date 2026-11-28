//! Process-wide non-reloaded Direct-First `HostOps` registry ([`DirectHostRegistry`]) and RAII
//! Rust-host ops owner ([`OwnedHostOps`]) for bridging Rust `Arc<dyn Backend>` implementations
//! across `cdylib` / `dlopen` boundaries without ever exposing `ServiceSlots` or `TypeId`s.

use core::ffi::c_void;
use core::mem::{align_of, size_of};
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};

use super::direct::{DirectOpsHeader, NveModStatus, NVE_DIRECT_ABI_VERSION};
use crate::id::InterfaceId;

#[derive(Clone, Copy)]
struct RegisteredOps {
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
    ops_size: usize,
}

// SAFETY: Registered `NveMod<Name>HostOps` structs are immutable C function-pointer tables
// guaranteed to remain valid until unregistered.
unsafe impl Send for RegisteredOps {}
// SAFETY: Shared read access across threads only reads immutable C function pointers.
unsafe impl Sync for RegisteredOps {}

/// Non-reloaded process-global registry mapping `(InterfaceId, schema_hash)` to registered
/// `NveMod<Name>HostOps` pointers.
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

    /// Validates `ops`'s [`DirectOpsHeader`] and registers (or replaces) `(interface_id, schema_hash)`.
    ///
    /// # Safety
    /// When `ops` is non-null and `ops_size >= size_of::<DirectOpsHeader>()`, `ops` must point to
    /// an initialized, properly aligned `NveMod<Name>HostOps` struct of `ops_size` bytes that stays
    /// valid until unregistered.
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
        let mut guard = self.entries.write().unwrap_or_else(|e| e.into_inner());
        let entry = RegisteredOps {
            interface_id,
            schema_hash,
            ops,
            ops_size,
        };
        if let Some(existing) = guard
            .iter_mut()
            .find(|e| e.interface_id == interface_id && e.schema_hash == schema_hash)
        {
            *existing = entry;
        } else {
            guard.push(entry);
        }
        NveModStatus::Ok
    }

    /// Unregisters `(interface_id, schema_hash)` iff the currently registered pointer equals `ops`
    /// (preventing a stale RAII guard from clobbering a newer replacement).
    pub fn unregister(&self, interface_id: InterfaceId, schema_hash: u64, ops: *const c_void) -> bool {
        let mut guard = self.entries.write().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = guard.iter().position(|e| {
            e.interface_id == interface_id && e.schema_hash == schema_hash && e.ops == ops
        }) {
            guard.swap_remove(pos);
            true
        } else {
            false
        }
    }

    /// Resolves a registered `NveMod<Name>HostOps` pointer matching `(interface_id, schema_hash)`
    /// and `ops_size >= expected_size`, or `NULL` when absent.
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

    /// Typed convenience wrapper over [`Self::get_raw`].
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

/// RAII owner of a heap-pinned `NveMod<Name>HostOps` table wrapping a Rust `Arc<B>` backend
/// (emitted by generated `box_<snake>_host_ops` for `impl = "host"` modules).
///
/// Automatically unregisters from [`DirectHostRegistry::global`] on drop before freeing `ops` and
/// the erased `Arc<B>` host context.
pub struct OwnedHostOps<T> {
    ops: NonNull<T>,
    interface_id: InterfaceId,
    schema_hash: u64,
    host_ctx: *mut c_void,
    drop_ctx: unsafe fn(*mut c_void),
    registered_global: AtomicBool,
}

// SAFETY: `OwnedHostOps<T>` owns a pinned immutable `T` ops table and a `Send + Sync` `Arc<B>`
// context released by `drop_ctx`.
unsafe impl<T: Send> Send for OwnedHostOps<T> {}
// SAFETY: Shared references only expose `&T` / `*const T` and atomic registration state.
unsafe impl<T: Sync> Sync for OwnedHostOps<T> {}

impl<T> OwnedHostOps<T> {
    /// Wraps a freshly constructed `ops` table and its owned erased `host_ctx` (freed by
    /// `drop_ctx` on drop).
    ///
    /// # Safety
    /// - `T` must start with a valid [`DirectOpsHeader`] at offset 0 (`size_of::<T>() >= 24`,
    ///   `align_of::<T>() >= align_of::<DirectOpsHeader>()`).
    /// - `drop_ctx(host_ctx)` must safely release `host_ctx` exactly once when `OwnedHostOps` drops.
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
        let boxed = Box::new(ops);
        // SAFETY: `Box::into_raw` is always non-null.
        let ops = unsafe { NonNull::new_unchecked(Box::into_raw(boxed)) };
        Self {
            ops,
            interface_id,
            schema_hash,
            host_ctx,
            drop_ctx,
            registered_global: AtomicBool::new(false),
        }
    }

    #[must_use]
    #[inline]
    pub fn ops(&self) -> &T {
        // SAFETY: Pinned for the lifetime of `self`.
        unsafe { self.ops.as_ref() }
    }

    #[must_use]
    #[inline]
    pub fn as_ptr(&self) -> *const T {
        self.ops.as_ptr()
    }

    #[must_use]
    #[inline]
    pub fn interface_id(&self) -> InterfaceId {
        self.interface_id
    }

    #[must_use]
    #[inline]
    pub fn schema_hash(&self) -> u64 {
        self.schema_hash
    }

    /// Registers this ops table in [`DirectHostRegistry::global`] (auto-unregistered on drop).
    pub fn register_global(&self) -> NveModStatus {
        // SAFETY: `self.ops` is pinned and valid until `Drop`, which unregisters first.
        let status = unsafe {
            DirectHostRegistry::global().register(
                self.interface_id,
                self.schema_hash,
                self.ops.as_ptr().cast::<c_void>(),
                size_of::<T>(),
            )
        };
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
        // SAFETY: `self.ops` came from `Box::into_raw` and is freed once after unregistering.
        drop(unsafe { Box::from_raw(self.ops.as_ptr()) });
        if !self.host_ctx.is_null() {
            // SAFETY: Caller contract of `OwnedHostOps::new`: `drop_ctx` frees `host_ctx` once.
            unsafe { (self.drop_ctx)(self.host_ctx) };
            self.host_ctx = core::ptr::null_mut();
        }
    }
}
