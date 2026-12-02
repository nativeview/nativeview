//! Tests for `DirectHostRegistry::notify_surface_teardown` and `OwnedHostOps::notify_surface_teardown`.

use core::ffi::c_void;
use core::mem::{offset_of, size_of};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::{
    DirectHostRegistry, DirectOpsHeader, InterfaceId, NveDirectSurfaceTeardownFn, NveModStatus,
    OwnedHostOps, SurfaceId, SurfaceToken, NVE_DIRECT_ABI_VERSION,
    NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED,
};

#[repr(C)]
struct SurfaceScopedTestOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
    on_surface_teardown: Option<NveDirectSurfaceTeardownFn>,
}

#[repr(C)]
struct PlainTestOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
}

const _: () = {
    assert!(offset_of!(SurfaceScopedTestOps, host_ctx) == 24);
    assert!(offset_of!(SurfaceScopedTestOps, on_surface_teardown) == 24 + size_of::<*const c_void>());
};

struct TeardownLog {
    tokens: Mutex<Vec<SurfaceToken>>,
    reentered_registry: AtomicUsize,
    registry: Option<Arc<DirectHostRegistry>>,
}

unsafe extern "C" fn record_teardown(host_ctx: *mut c_void, surface: SurfaceToken) {
    // SAFETY: `host_ctx` is a live `Box<Arc<TeardownLog>>` pinned by `OwnedHostOps`.
    let log = unsafe { &*host_ctx.cast::<Arc<TeardownLog>>() };
    log.tokens
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(surface);
    if let Some(ref reg) = log.registry {
        // Re-acquiring a write lock on the registry inside the teardown callback proves the
        // registry dropped its read lock before invoking host FFI.
        let _ = reg.unregister(InterfaceId(0x9999_0099), 0, core::ptr::null());
        log.reentered_registry.fetch_add(1, Ordering::AcqRel);
    }
}

#[allow(clippy::panic)]
unsafe extern "C" fn panic_teardown(host_ctx: *mut c_void, surface: SurfaceToken) {
    // Mirrors generated `_nve_op_on_surface_teardown` thunks: panics are caught inside the
    // `extern "C"` boundary so sibling teardown callbacks still run without aborting.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `host_ctx` is a live `Box<Arc<TeardownLog>>` pinned by `OwnedHostOps`.
        let log = unsafe { &*host_ctx.cast::<Arc<TeardownLog>>() };
        log.tokens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(surface);
        panic!("simulated panic in host teardown callback");
    }));
}

unsafe fn drop_log_ctx(ctx: *mut c_void) {
    // SAFETY: `ctx` was allocated via `Box::into_raw(Box::new(log))` and is dropped once.
    drop(unsafe { Box::from_raw(ctx.cast::<Arc<TeardownLog>>()) });
}

fn make_scoped_owned(
    iface: InterfaceId,
    hash: u64,
    log: Arc<TeardownLog>,
    teardown: Option<NveDirectSurfaceTeardownFn>,
) -> OwnedHostOps<SurfaceScopedTestOps> {
    let ctx = Box::into_raw(Box::new(log)).cast::<c_void>();
    let ops = SurfaceScopedTestOps {
        header: DirectOpsHeader {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: size_of::<SurfaceScopedTestOps>() as u32,
            interface_id: iface,
            reserved: NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED,
            schema_hash: hash,
        },
        host_ctx: ctx,
        on_surface_teardown: teardown,
    };
    // SAFETY: `ops` begins with a valid `DirectOpsHeader` and `ctx` matches `drop_log_ctx`.
    unsafe { OwnedHostOps::new(ops, iface, hash, ctx, drop_log_ctx) }
}

#[test]
fn notify_surface_teardown_runs_outside_locks_catches_panics_and_ignores_plain_ops() {
    let reg = Arc::new(DirectHostRegistry::new());
    let log1 = Arc::new(TeardownLog {
        tokens: Mutex::new(Vec::new()),
        reentered_registry: AtomicUsize::new(0),
        registry: Some(Arc::clone(&reg)),
    });
    let log2 = Arc::new(TeardownLog {
        tokens: Mutex::new(Vec::new()),
        reentered_registry: AtomicUsize::new(0),
        registry: None,
    });

    let scoped_ok = make_scoped_owned(InterfaceId(0x7001), 0x11, Arc::clone(&log1), Some(record_teardown));
    let scoped_panic =
        make_scoped_owned(InterfaceId(0x7002), 0x22, Arc::clone(&log2), Some(panic_teardown));
    let plain_ops = PlainTestOps {
        header: DirectOpsHeader {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: size_of::<PlainTestOps>() as u32,
            interface_id: InterfaceId(0x7003),
            reserved: 0,
            schema_hash: 0x33,
        },
        host_ctx: core::ptr::null_mut(),
    };
    // SAFETY: `plain_ops` begins with a valid `DirectOpsHeader` and uses a no-op dropper.
    let plain_owned = unsafe {
        OwnedHostOps::new(
            plain_ops,
            InterfaceId(0x7003),
            0x33,
            core::ptr::null_mut(),
            |_| {},
        )
    };

    assert_eq!(reg.register_owned(&scoped_panic), NveModStatus::Ok);
    assert_eq!(reg.register_owned(&scoped_ok), NveModStatus::Ok);
    assert_eq!(reg.register_owned(&plain_owned), NveModStatus::Ok);

    // Null surface is ignored.
    reg.notify_surface_teardown(SurfaceToken::NULL);
    assert!(log1.tokens.lock().unwrap().is_empty());

    let tok = SurfaceToken::new(SurfaceId::from_raw_or_null(7), 3);
    reg.notify_surface_teardown(tok);
    assert_eq!(*log2.tokens.lock().unwrap(), vec![tok]);
    assert_eq!(*log1.tokens.lock().unwrap(), vec![tok]);
    assert_eq!(log1.reentered_registry.load(Ordering::Acquire), 1);

    // OwnedHostOps::notify_surface_teardown works directly too (used by web-shell).
    let tok2 = SurfaceToken::new(SurfaceId::from_raw_or_null(9), 4);
    scoped_ok.notify_surface_teardown(tok2);
    plain_owned.notify_surface_teardown(tok2);
    assert_eq!(*log1.tokens.lock().unwrap(), vec![tok, tok2]);
}

#[test]
fn register_rejects_unknown_reserved_flags_or_truncated_surface_scoped_struct() {
    let reg = DirectHostRegistry::new();
    let bad_flag = PlainTestOps {
        header: DirectOpsHeader {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: size_of::<PlainTestOps>() as u32,
            interface_id: InterfaceId(0x7010),
            reserved: 1 << 7,
            schema_hash: 0xAA,
        },
        host_ctx: core::ptr::null_mut(),
    };
    // SAFETY: `bad_flag` is valid for `size_of::<PlainTestOps>()` bytes; registration rejects it.
    let st = unsafe {
        reg.register(
            InterfaceId(0x7010),
            0xAA,
            (&raw const bad_flag).cast(),
            size_of::<PlainTestOps>(),
        )
    };
    assert_eq!(st, NveModStatus::InvalidArg);

    let truncated = PlainTestOps {
        header: DirectOpsHeader {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: size_of::<PlainTestOps>() as u32,
            interface_id: InterfaceId(0x7011),
            reserved: NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED,
            schema_hash: 0xBB,
        },
        host_ctx: core::ptr::null_mut(),
    };
    // SAFETY: `truncated` is valid for `size_of::<PlainTestOps>()` bytes; registration rejects it.
    let st2 = unsafe {
        reg.register(
            InterfaceId(0x7011),
            0xBB,
            (&raw const truncated).cast(),
            size_of::<PlainTestOps>(),
        )
    };
    assert_eq!(st2, NveModStatus::InvalidArg);
}
