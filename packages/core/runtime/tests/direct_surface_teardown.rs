//! Verifies that `DirectSurfaceBinding::deactivate_and_invalidate()` invokes registered
//! `surface_scoped = true` teardown callbacks strictly outside locks and only for the deactivated
//! surface.

use core::ffi::c_void;
use core::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::{
    DirectHostRegistry, DirectOpsHeader, InterfaceId, NveDirectSurfaceTeardownFn, NveModStatus,
    OwnedHostOps, SurfaceId, SurfaceToken, NVE_DIRECT_ABI_VERSION,
    NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED,
};
use nve_runtime::{DirectSurfaceBinding, WakeBridge};

#[repr(C)]
struct TestSurfaceScopedOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
    on_surface_teardown: Option<NveDirectSurfaceTeardownFn>,
}

struct SpyState {
    torn_down: Mutex<Vec<SurfaceToken>>,
    reentered_ok: AtomicBool,
}

unsafe extern "C" fn spy_teardown(host_ctx: *mut c_void, surface: SurfaceToken) {
    // SAFETY: `host_ctx` is a live `Box<Arc<SpyState>>` pinned by `OwnedHostOps`.
    let state = unsafe { &*host_ctx.cast::<Arc<SpyState>>() };
    // Proves teardown runs outside `DirectHostRegistry` locks (acquiring a write lock succeeds).
    let _ = DirectHostRegistry::global().unregister(
        InterfaceId(0x6EED_DEAD),
        0,
        core::ptr::null(),
    );
    state.reentered_ok.store(true, Ordering::Release);
    state
        .torn_down
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(surface);
}

unsafe fn drop_spy_ctx(ctx: *mut c_void) {
    // SAFETY: `ctx` was allocated via `Box::into_raw` and is dropped once.
    drop(unsafe { Box::from_raw(ctx.cast::<Arc<SpyState>>()) });
}

#[test]
fn deactivate_and_invalidate_invokes_teardown_once_outside_locks_only_for_that_surface() {
    let iface = InterfaceId(0x6EED_0001);
    let hash = 0x5150_CAFE_BABE_0001u64;
    let spy = Arc::new(SpyState {
        torn_down: Mutex::new(Vec::new()),
        reentered_ok: AtomicBool::new(false),
    });
    let ctx = Box::into_raw(Box::new(Arc::clone(&spy))).cast::<c_void>();
    let ops = TestSurfaceScopedOps {
        header: DirectOpsHeader {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: size_of::<TestSurfaceScopedOps>() as u32,
            interface_id: iface,
            reserved: NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED,
            schema_hash: hash,
        },
        host_ctx: ctx,
        on_surface_teardown: Some(spy_teardown),
    };
    // SAFETY: `ops` starts with a valid `DirectOpsHeader` and `ctx` matches `drop_spy_ctx`.
    let owned = unsafe { OwnedHostOps::new(ops, iface, hash, ctx, drop_spy_ctx) };
    assert_eq!(owned.register_global(), NveModStatus::Ok);

    let tok_a = SurfaceToken::new(SurfaceId::from_raw_or_null(41), 1);
    let tok_b = SurfaceToken::new(SurfaceId::from_raw_or_null(42), 1);
    let (binding_a, _) = DirectSurfaceBinding::new(tok_a, Arc::new(WakeBridge::new()));
    let (binding_b, _) = DirectSurfaceBinding::new(tok_b, Arc::new(WakeBridge::new()));

    binding_a.deactivate_and_invalidate();
    // Second call + Drop must be idempotent and never fire twice.
    binding_a.deactivate_and_invalidate();
    drop(binding_a);

    {
        let recorded = spy.torn_down.lock().unwrap();
        assert_eq!(*recorded, vec![tok_a], "only surface A must be torn down");
    }
    assert!(spy.reentered_ok.load(Ordering::Acquire));

    // Unrelated surface B is still active and has not received teardown until it is deactivated.
    drop(binding_b);
    {
        let recorded = spy.torn_down.lock().unwrap();
        assert_eq!(*recorded, vec![tok_a, tok_b]);
    }
}
