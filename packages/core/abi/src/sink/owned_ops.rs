//! RAII owner of a heap-pinned, reference-counted Rust `NvMod<Name>HostOps` table
//! ([`OwnedHostOps`]) shared between [`DirectHostRegistry`] and generated `box_<snake>_host_ops`.

use core::ffi::c_void;
use core::mem::{align_of, offset_of, size_of};
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::direct::{DirectOpsHeader, NvDirectSurfaceTeardownFn, NvModStatus};
use super::lease::{HostOpsKeepAlive, HostOpsLease};
use super::registry::DirectHostRegistry;
use super::SurfaceToken;
use crate::id::InterfaceId;

pub(super) struct OwnedOpsPin {
    pub(super) ops: *const c_void,
    pub(super) host_ctx: *mut c_void,
    pub(super) drop_all: unsafe fn(*const c_void, *mut c_void),
}

/// Structural prefix matching the leading `DirectOpsHeader` + `host_ctx` fields of every
/// `NvMod<Name>HostOps` and `RustServiceOps` table.
#[repr(C)]
struct DirectOpsHostCtxPrefix {
    abi_version: u32,
    struct_size: u32,
    interface_id: InterfaceId,
    reserved: u32,
    schema_hash: u64,
    host_ctx: *mut c_void,
}

/// Structural prefix matching `DirectOpsHeader` + `host_ctx` + `on_surface_teardown` for
/// `surface_scoped = true` host-ops tables.
#[repr(C)]
struct DirectOpsTeardownPrefix {
    abi_version: u32,
    struct_size: u32,
    interface_id: InterfaceId,
    reserved: u32,
    schema_hash: u64,
    host_ctx: *mut c_void,
    on_surface_teardown: Option<NvDirectSurfaceTeardownFn>,
}

const _: () = {
    assert!(offset_of!(DirectOpsHostCtxPrefix, host_ctx) == size_of::<DirectOpsHeader>());
    assert!(
        offset_of!(DirectOpsTeardownPrefix, on_surface_teardown)
            == size_of::<DirectOpsHeader>() + size_of::<*const c_void>()
    );
};

/// Extracts `ops.host_ctx` at offset `size_of::<DirectOpsHeader>()` (24 bytes) when `ops` is
/// non-null, `ops_size` covers the pointer field, and the address is header-aligned.
///
/// # Safety
/// If `ops` is non-null, it must be readable for `ops_size` bytes.
#[inline]
pub(super) unsafe fn extract_ops_host_ctx(ops: *const c_void, ops_size: usize) -> Option<*mut c_void> {
    if ops.is_null() || ops_size < size_of::<DirectOpsHeader>() + size_of::<*mut c_void>() {
        return None;
    }
    let prefix = ops.cast::<DirectOpsHostCtxPrefix>();
    if !prefix.is_aligned() {
        return None;
    }
    // SAFETY: Bounds and alignment verified above; `host_ctx` sits at offset 24.
    Some(unsafe { (*prefix).host_ctx })
}

/// Extracts `ops.on_surface_teardown` at offset `24 + size_of::<*const c_void>()` when `ops` is
/// non-null, `ops_size` covers the callback slot, and the address is header-aligned.
///
/// # Safety
/// `ops` must be non-null, aligned to `DirectOpsHeader`, and readable for `ops_size` bytes.
#[inline]
pub(super) unsafe fn extract_ops_teardown_fn(
    ops: *const c_void,
    ops_size: usize,
) -> Option<Option<NvDirectSurfaceTeardownFn>> {
    let min_size =
        size_of::<DirectOpsHeader>() + size_of::<*const c_void>() + size_of::<Option<NvDirectSurfaceTeardownFn>>();
    if ops.is_null() || ops_size < min_size {
        return None;
    }
    let prefix = ops.cast::<DirectOpsTeardownPrefix>();
    if !prefix.is_aligned() {
        return None;
    }
    // SAFETY: Bounds and alignment verified above; `on_surface_teardown` sits at `24 + PTR`.
    Some(unsafe { (*prefix).on_surface_teardown })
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

/// RAII owner of a heap-pinned, reference-counted `NvMod<Name>HostOps` table wrapping a Rust
/// `Arc<B>` backend (emitted by generated `box_<snake>_host_ops` for `impl = "host"` modules).
///
/// Dropping `OwnedHostOps<T>` unregisters the table from [`DirectHostRegistry::global`], while any
/// live [`HostOpsLease<T>`] or [`HostOpsKeepAlive`] keeps both the ops table and `host_ctx` valid
/// until the final lease drops (guaranteeing zero UAF in safe Rust).
pub struct OwnedHostOps<T> {
    pub(super) ops: NonNull<T>,
    pub(super) interface_id: InterfaceId,
    pub(super) schema_hash: u64,
    pub(super) pin: Arc<OwnedOpsPin>,
    registered_global: AtomicBool,
}

// SAFETY: `OwnedHostOps<T>` owns a refcounted immutable `T` ops table and a `Send + Sync` context.
unsafe impl<T: Send> Send for OwnedHostOps<T> {}
// SAFETY: Shared references only expose `&T` / `*const T`, `HostOpsKeepAlive`, and atomic state.
unsafe impl<T: Sync> Sync for OwnedHostOps<T> {}

impl<T> OwnedHostOps<T> {
    /// Wraps a freshly constructed `ops` table and its owned erased keep-alive handle `host_ctx`
    /// (freed by `drop_ctx` once the final [`OwnedHostOps`] / [`HostOpsKeepAlive`] drops).
    ///
    /// # Safety
    /// - `T` must start with a valid [`DirectOpsHeader`] at offset 0 (`size_of::<T>() >= 24`,
    ///   `align_of::<T>() >= align_of::<DirectOpsHeader>()`).
    /// - When `size_of::<T>() >= size_of::<DirectOpsHeader>() + size_of::<*mut c_void>()`, the
    ///   pointer-sized field at offset `size_of::<DirectOpsHeader>()` (24) MUST be `ops.host_ctx`
    ///   (the context pointer passed to `on_surface_teardown` and matched by
    ///   `acquire_keep_alive_for_host_ctx`) and remain valid until `drop_ctx(host_ctx)` runs.
    /// - `drop_ctx(host_ctx)` must safely release the `host_ctx` argument passed to `new` (which
    ///   may differ from `ops.host_ctx`, e.g., an `Arc` keep-alive keeping a foreign C core alive)
    ///   exactly once when invoked.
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
        // Store the boxed `ops` alongside `(drop_arg, drop_ctx)` inside one `#[repr(C)]`
        // allocation so `ops` is at offset 0 and freed once when the final `Arc<OwnedOpsPin>` drops.
        #[repr(C)]
        struct ReprCOpsAndCtx<T> {
            ops: T,
            drop_arg: *mut c_void,
            drop_ctx: unsafe fn(*mut c_void),
        }
        unsafe fn drop_repr_c<T>(ops_ptr: *const c_void, _ctx: *mut c_void) {
            // SAFETY: `ops` is field 0 of `#[repr(C)] ReprCOpsAndCtx<T>`, so `ops_ptr` is the
            // exact allocation base returned by `Box::into_raw`.
            let container =
                unsafe { Box::from_raw(ops_ptr.cast_mut().cast::<ReprCOpsAndCtx<T>>()) };
            let drop_arg = container.drop_arg;
            let drop_ctx = container.drop_ctx;
            drop(container);
            if !drop_arg.is_null() {
                // SAFETY: Caller contract of `OwnedHostOps::new`.
                unsafe { drop_ctx(drop_arg) };
            }
        }
        let raw_box = Box::into_raw(Box::new(ReprCOpsAndCtx {
            ops,
            drop_arg: host_ctx,
            drop_ctx,
        }));
        let ops_ptr = raw_box.cast::<T>();
        // SAFETY: `ops_ptr` is valid for `size_of::<T>()` bytes; read `ops.host_ctx` at offset 24
        // so wrappers that pin a foreign C core (`ops.host_ctx != drop_arg`) still dispatch
        // `on_surface_teardown` and `acquire_keep_alive_for_host_ctx` with the true C `host_ctx`.
        let ops_host_ctx =
            unsafe { extract_ops_host_ctx(ops_ptr.cast::<c_void>(), size_of::<T>()) }
                .unwrap_or(host_ctx);
        // SAFETY: `Box::into_raw` is always non-null.
        let ops = unsafe { NonNull::new_unchecked(ops_ptr) };
        let pin = Arc::new(OwnedOpsPin {
            ops: ops_ptr.cast::<c_void>(),
            host_ctx: ops_host_ctx,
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

    /// Borrows the pinned host ops table.
    #[must_use]
    #[inline]
    pub fn ops(&self) -> &T {
        // SAFETY: Pinned for the lifetime of `self.pin`.
        unsafe { self.ops.as_ref() }
    }

    /// Returns the stable raw pointer to the pinned host ops table.
    #[must_use]
    #[inline]
    pub fn as_ptr(&self) -> *const T {
        self.ops.as_ptr()
    }

    /// Clones a [`HostOpsKeepAlive`] guard keeping the pinned ops allocation alive.
    #[must_use]
    #[inline]
    pub fn keep_alive(&self) -> HostOpsKeepAlive {
        HostOpsKeepAlive::from_owned_pin(Arc::clone(&self.pin))
    }

    /// Acquires a typed [`HostOpsLease`] borrowing the pinned ops table.
    #[must_use]
    #[inline]
    pub fn lease(&self) -> HostOpsLease<T> {
        HostOpsLease::new(self.ops, self.keep_alive())
    }

    /// Returns the module's [`InterfaceId`].
    #[must_use]
    #[inline]
    pub fn interface_id(&self) -> InterfaceId {
        self.interface_id
    }

    /// Returns the module's compile-time XXH64 schema hash.
    #[must_use]
    #[inline]
    pub fn schema_hash(&self) -> u64 {
        self.schema_hash
    }

    /// Safely registers this ops table in [`DirectHostRegistry::global`] (auto-unregistered on drop).
    pub fn register_global(&self) -> NvModStatus {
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

    /// Invokes this ops table's `on_surface_teardown(host_ctx, surface)` callback if the module
    /// opted into `surface_scoped = true` (zero-cost no-op for non-`surface_scoped` modules).
    ///
    /// `teardown_fn` is a `nounwind` `extern "C"` thunk; panics/exceptions must be contained
    /// inside the host thunk (as generated by `box_<snake>_host_ops`).
    pub fn notify_surface_teardown(&self, surface: SurfaceToken) {
        let surface = surface.canonicalize();
        if surface.is_null() {
            return;
        }
        let ops_ptr = self.ops.as_ptr().cast::<c_void>();
        // SAFETY: `OwnedHostOps::new` guarantees `self.ops` starts with a valid `DirectOpsHeader`
        // and is readable for `size_of::<T>()` bytes while `&self` is alive.
        let hdr = unsafe { *ops_ptr.cast::<DirectOpsHeader>() };
        // SAFETY: `ops_ptr` points to the live `T` table of size `size_of::<T>()` whose header
        // was just read into `hdr`.
        let Ok(Some(teardown_fn)) = (unsafe { hdr.extract_surface_teardown_fn(ops_ptr, size_of::<T>()) }) else {
            return;
        };
        let host_ctx = self.pin.host_ctx;
        // SAFETY: `self.pin` keeps both ops table and `host_ctx` alive for `&self`, and
        // `teardown_fn` is a `nounwind` `extern "C"` thunk.
        unsafe { teardown_fn(host_ctx, surface) };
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
