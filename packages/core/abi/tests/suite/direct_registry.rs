use core::ffi::c_void;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nativeview_abi::id::{InterfaceId, SurfaceId};
use nativeview_abi::sink::{
    DirectHostRegistry, DirectOpsHeader, NvDirectSurfaceTeardownFn, NvModStatus, OwnedHostOps,
    SurfaceToken, NV_DIRECT_ABI_VERSION, NV_DIRECT_OPS_FLAG_SURFACE_SCOPED,
};

#[repr(C)]
struct TestOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
    tag: u32,
}
// SAFETY: Immutable test ops struct with atomic counter pointer.
unsafe impl Send for TestOps {}
// SAFETY: Immutable test ops struct with atomic counter pointer.
unsafe impl Sync for TestOps {}

#[test]
fn owned_host_ops_drop_keeps_active_lease_alive_in_safe_rust() {
    let dropped = Arc::new(AtomicBool::new(false));
    let dropped_c = Arc::clone(&dropped);
    unsafe fn drop_flag(ctx: *mut c_void) {
        // SAFETY: Allocated via `Box::into_raw` below.
        let flag = unsafe { Box::from_raw(ctx.cast::<Arc<AtomicBool>>()) };
        flag.store(true, Ordering::Release);
    }
    let ctx = Box::into_raw(Box::new(dropped_c)).cast::<c_void>();
    let iid = InterfaceId(0x20AA_0001);
    let hash = 0x1122_3344_5566_7788;
    let ops = TestOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<TestOps>() as u32,
            interface_id: iid,
            reserved: 0,
            schema_hash: hash,
        },
        host_ctx: ctx,
        tag: 77,
    };
    // SAFETY: `TestOps` starts with `DirectOpsHeader` and `drop_flag` frees `ctx` once.
    let owned = unsafe { OwnedHostOps::new(ops, iid, hash, ctx, drop_flag) };
    let reg = DirectHostRegistry::new();
    assert_eq!(reg.register_owned(&owned), NvModStatus::Ok);
    let lease = reg.acquire::<TestOps>(iid, hash).expect("lease");
    let ka_ctx = reg
        .acquire_keep_alive_for_host_ctx(ctx)
        .expect("ctx keep-alive");
    assert!(reg.unregister(iid, hash, owned.as_ptr().cast()));
    drop(owned);
    assert!(
        !dropped.load(Ordering::Acquire),
        "must stay alive while lease exists"
    );
    assert_eq!(lease.ops().tag, 77);
    drop(lease);
    assert!(
        !dropped.load(Ordering::Acquire),
        "must stay alive while host_ctx keep-alive exists"
    );
    drop(ka_ctx);
    assert!(
        dropped.load(Ordering::Acquire),
        "must free once final lease drops"
    );
}

#[test]
fn foreign_unregister_and_wait_quiesces_active_lease() {
    let reg = Arc::new(DirectHostRegistry::new());
    let iid = InterfaceId(0x20AA_0002);
    let hash = 0x9988_7766_5544_3322;
    let ops = Box::new(TestOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<TestOps>() as u32,
            interface_id: iid,
            reserved: 0,
            schema_hash: hash,
        },
        host_ctx: core::ptr::null_mut(),
        tag: 99,
    });
    let ops_ptr = (&*ops as *const TestOps).cast::<c_void>();
    assert_eq!(
        // SAFETY: `ops` stays alive until `unregister_and_wait` returns below.
        unsafe { reg.register(iid, hash, ops_ptr, size_of::<TestOps>()) },
        NvModStatus::Ok
    );
    let lease = reg.acquire::<TestOps>(iid, hash).expect("foreign lease");
    let done = Arc::new(AtomicUsize::new(0));
    let done_c = Arc::clone(&done);
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        assert_eq!(lease.ops().tag, 99);
        done_c.store(1, Ordering::Release);
        drop(lease);
    });
    assert!(reg.unregister_and_wait(iid, hash, ops_ptr));
    assert_eq!(
        done.load(Ordering::Acquire),
        1,
        "unregister_and_wait must wait for lease release"
    );
    t.join().expect("join");
    drop(ops);
}

#[test]
fn foreign_overwrite_rejects_active_lease_and_allows_after_drop() {
    let reg = DirectHostRegistry::new();
    let iid = InterfaceId(0x20AA_0003);
    let hash = 0xCAFE_BABE_1234_5678;
    let ops1 = Box::new(TestOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<TestOps>() as u32,
            interface_id: iid,
            reserved: 0,
            schema_hash: hash,
        },
        host_ctx: core::ptr::null_mut(),
        tag: 101,
    });
    let ops2 = Box::new(TestOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<TestOps>() as u32,
            interface_id: iid,
            reserved: 0,
            schema_hash: hash,
        },
        host_ctx: core::ptr::null_mut(),
        tag: 202,
    });
    let ptr1 = (&*ops1 as *const TestOps).cast::<c_void>();
    let ptr2 = (&*ops2 as *const TestOps).cast::<c_void>();
    assert_eq!(
        // SAFETY: `ops1` outlives registration below.
        unsafe { reg.register(iid, hash, ptr1, size_of::<TestOps>()) },
        NvModStatus::Ok
    );
    let lease = reg.acquire::<TestOps>(iid, hash).expect("active lease on ops1");
    // Attempting to overwrite a foreign entry while a lease is active must be rejected
    // rather than silently evicting without quiescence.
    assert_eq!(
        // SAFETY: `ops2` is a valid `TestOps` struct.
        unsafe { reg.register(iid, hash, ptr2, size_of::<TestOps>()) },
        NvModStatus::InvalidArg
    );
    assert_eq!(lease.ops().tag, 101);
    drop(lease);
    // Once no lease is active on `ops1`, replacement succeeds cleanly.
    assert_eq!(
        // SAFETY: `ops2` stays alive until `unregister_and_wait` below.
        unsafe { reg.register(iid, hash, ptr2, size_of::<TestOps>()) },
        NvModStatus::Ok
    );
    let lease2 = reg.acquire::<TestOps>(iid, hash).expect("lease on ops2");
    assert_eq!(lease2.ops().tag, 202);
    drop(lease2);
    assert!(reg.unregister_and_wait(iid, hash, ptr2));
    drop(ops2);
    drop(ops1);
}

/// The two halves of `unregister_and_wait`: nobody finds the ops after the first, and only the second
/// waits for those who already had.
#[test]
fn foreign_begin_unregister_hides_the_ops_at_once_and_waits_later() {
    let reg = DirectHostRegistry::new();
    let iid = InterfaceId(0x20AA_0012);
    let hash = 0x1122_3344_5566_7788;
    let ops = Box::new(TestOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<TestOps>() as u32,
            interface_id: iid,
            reserved: 0,
            schema_hash: hash,
        },
        host_ctx: core::ptr::null_mut(),
        tag: 7,
    });
    let ops_ptr = (&*ops as *const TestOps).cast::<c_void>();
    assert_eq!(
        // SAFETY: `ops` stays alive until `UnregisteredOps::wait` returns below.
        unsafe { reg.register(iid, hash, ops_ptr, size_of::<TestOps>()) },
        NvModStatus::Ok
    );
    let lease = reg.acquire::<TestOps>(iid, hash).expect("foreign lease");
    let draining = reg.begin_unregister(iid, hash, ops_ptr).expect("registered");
    assert!(reg.acquire::<TestOps>(iid, hash).is_none(), "gone while a lease is still held");
    assert!(reg.begin_unregister(iid, hash, ops_ptr).is_none(), "only once");
    thread::scope(|s| {
        let waiter = s.spawn(|| draining.wait());
        thread::sleep(Duration::from_millis(20));
        assert!(!waiter.is_finished(), "waits for the lease");
        assert_eq!(lease.ops().tag, 7);
        drop(lease);
    });
}

#[test]
fn foreign_unregister_and_wait_stress_zero_lost_wakeup() {
    let reg = Arc::new(DirectHostRegistry::new());
    let iid = InterfaceId(0x20AA_0004);
    let hash = 0x5555_AAAA_3333_CCCC;
    for iter in 0..200u32 {
        let ops = Box::new(TestOps {
            header: DirectOpsHeader {
                abi_version: NV_DIRECT_ABI_VERSION,
                struct_size: size_of::<TestOps>() as u32,
                interface_id: iid,
                reserved: 0,
                schema_hash: hash,
            },
            host_ctx: core::ptr::null_mut(),
            tag: iter,
        });
        let ops_ptr = (&*ops as *const TestOps).cast::<c_void>();
        assert_eq!(
            // SAFETY: `ops` stays alive until `unregister_and_wait` completes below.
            unsafe { reg.register(iid, hash, ops_ptr, size_of::<TestOps>()) },
            NvModStatus::Ok
        );
        let lease = reg.acquire::<TestOps>(iid, hash).expect("lease");
        let reg_c = Arc::clone(&reg);
        let done = Arc::new(AtomicBool::new(false));
        let done_c = Arc::clone(&done);
        let t = thread::spawn(move || {
            // Also contend with a rapid second acquire/release right as unregister_and_wait starts.
            let extra = reg_c.acquire::<TestOps>(iid, hash);
            assert_eq!(lease.ops().tag, iter);
            drop(extra);
            done_c.store(true, Ordering::Release);
            drop(lease);
        });
        assert!(reg.unregister_and_wait(iid, hash, ops_ptr));
        assert!(done.load(Ordering::Acquire));
        t.join().expect("join");
        drop(ops);
    }
}

#[test]
fn replacing_owned_ops_drops_previous_backend_outside_registry_write_lock() {
    struct ReentrantDropCtx {
        reg: Arc<DirectHostRegistry>,
        iid: InterfaceId,
        hash: u64,
        saw_new_ptr: Arc<AtomicBool>,
    }
    unsafe fn drop_reentrant(ctx: *mut c_void) {
        // SAFETY: `ctx` was allocated with `Box::into_raw` below.
        let boxed = unsafe { Box::from_raw(ctx.cast::<ReentrantDropCtx>()) };
        // Acquiring a read lock on the same registry inside Drop deadlocks if `insert_entry`
        // drops the previous entry while still holding `self.entries.write()`.
        let cur = boxed.reg.get_raw(boxed.iid, boxed.hash, size_of::<TestOps>());
        boxed.saw_new_ptr.store(!cur.is_null(), Ordering::Release);
    }

    let reg = Arc::new(DirectHostRegistry::new());
    let iid = InterfaceId(0x20AA_0005);
    let hash = 0x1357_2468_9ACE_BDF0;
    let saw_new = Arc::new(AtomicBool::new(false));
    let ctx1 = Box::into_raw(Box::new(ReentrantDropCtx {
        reg: Arc::clone(&reg),
        iid,
        hash,
        saw_new_ptr: Arc::clone(&saw_new),
    }))
    .cast::<c_void>();
    // SAFETY: `ctx1` matches `drop_reentrant`.
    let ops1 = unsafe {
        OwnedHostOps::new(
            TestOps {
                header: DirectOpsHeader {
                    abi_version: NV_DIRECT_ABI_VERSION,
                    struct_size: size_of::<TestOps>() as u32,
                    interface_id: iid,
                    reserved: 0,
                    schema_hash: hash,
                },
                host_ctx: ctx1,
                tag: 1,
            },
            iid,
            hash,
            ctx1,
            drop_reentrant,
        )
    };
    assert_eq!(reg.register_owned(&ops1), NvModStatus::Ok);
    // Drop caller's handle so the registry entry holds the sole `Arc<OwnedOpsPin>` for `ops1`.
    drop(ops1);
    // Re-registering must replace `ops1` and drop it AFTER releasing the registry write lock.
    unsafe fn drop_noop(_: *mut c_void) {}
    // SAFETY: `ops2` carries a null `host_ctx` and a no-op drop callback.
    let ops2 = unsafe {
        OwnedHostOps::new(
            TestOps {
                header: DirectOpsHeader {
                    abi_version: NV_DIRECT_ABI_VERSION,
                    struct_size: size_of::<TestOps>() as u32,
                    interface_id: iid,
                    reserved: 0,
                    schema_hash: hash,
                },
                host_ctx: core::ptr::null_mut(),
                tag: 2,
            },
            iid,
            hash,
            core::ptr::null_mut(),
            drop_noop,
        )
    };
    assert_eq!(reg.register_owned(&ops2), NvModStatus::Ok);
    assert!(
        saw_new.load(Ordering::Acquire),
        "replaced entry drop must run outside write lock and observe the replacement"
    );
}

#[test]
fn owned_host_ops_dispatches_surface_teardown_with_ops_host_ctx_when_distinct_from_drop_arg() {
    #[repr(C)]
    struct ScopedForeignOps {
        header: DirectOpsHeader,
        host_ctx: *mut c_void,
        on_surface_teardown: Option<NvDirectSurfaceTeardownFn>,
    }
    // SAFETY: Test ops table with atomic state pointers.
    unsafe impl Send for ScopedForeignOps {}
    // SAFETY: Test ops table with atomic state pointers.
    unsafe impl Sync for ScopedForeignOps {}

    struct ForeignCoreState {
        teardown_calls: AtomicUsize,
        last_surface_id: AtomicUsize,
    }

    unsafe extern "C" fn on_teardown(ctx: *mut c_void, surface: SurfaceToken) {
        // SAFETY: `OwnedHostOps` must pass `ops.host_ctx` (`ForeignCoreState`), never `drop_arg`.
        let core = unsafe { &*(ctx.cast::<ForeignCoreState>()) };
        core.teardown_calls.fetch_add(1, Ordering::AcqRel);
        core.last_surface_id
            .store(surface.surface_id.raw() as usize, Ordering::Release);
    }

    unsafe fn drop_keep_alive(arg: *mut c_void) {
        // SAFETY: `arg` came from `Box::into_raw` below.
        let flag = unsafe { Box::from_raw(arg.cast::<Arc<AtomicBool>>()) };
        flag.store(true, Ordering::Release);
    }

    let core_state = Box::new(ForeignCoreState {
        teardown_calls: AtomicUsize::new(0),
        last_surface_id: AtomicUsize::new(0),
    });
    let core_ptr = (&*core_state as *const ForeignCoreState).cast_mut().cast::<c_void>();
    let dropped = Arc::new(AtomicBool::new(false));
    let drop_arg = Box::into_raw(Box::new(Arc::clone(&dropped))).cast::<c_void>();
    let iid = InterfaceId(0x20AA_0006);
    let hash = 0xDEAD_BEEF_CAFE_0006;

    let ops = ScopedForeignOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<ScopedForeignOps>() as u32,
            interface_id: iid,
            reserved: NV_DIRECT_OPS_FLAG_SURFACE_SCOPED,
            schema_hash: hash,
        },
        host_ctx: core_ptr,
        on_surface_teardown: Some(on_teardown),
    };
    // SAFETY: `ScopedForeignOps` begins with `DirectOpsHeader`, `core_state` outlives `owned`,
    // and `drop_keep_alive` releases `drop_arg` once.
    let owned = unsafe { OwnedHostOps::new(ops, iid, hash, drop_arg, drop_keep_alive) };

    let surf_a = SurfaceToken::new(SurfaceId::new(17, 0), 1);
    owned.notify_surface_teardown(surf_a);
    assert_eq!(core_state.teardown_calls.load(Ordering::Acquire), 1);
    assert_eq!(
        core_state.last_surface_id.load(Ordering::Acquire),
        surf_a.surface_id.raw() as usize
    );

    let reg = DirectHostRegistry::new();
    assert_eq!(reg.register_owned(&owned), NvModStatus::Ok);
    assert!(
        reg.acquire_keep_alive_for_host_ctx(core_ptr).is_some(),
        "keep-alive lookup must match ops.host_ctx"
    );
    let surf_b = SurfaceToken::new(SurfaceId::new(29, 0), 2);
    reg.notify_surface_teardown(surf_b);
    assert_eq!(core_state.teardown_calls.load(Ordering::Acquire), 2);
    assert_eq!(
        core_state.last_surface_id.load(Ordering::Acquire),
        surf_b.surface_id.raw() as usize
    );

    assert!(reg.unregister(iid, hash, owned.as_ptr().cast()));
    drop(owned);
    assert!(dropped.load(Ordering::Acquire));
}

#[test]
fn verify_schema_detects_hash_drift_and_service_id_drift() {
    #[repr(C)]
    struct DummyOps {
        header: DirectOpsHeader,
        host_ctx: *mut c_void,
    }
    let reg = DirectHostRegistry::new();
    let canonical_id = InterfaceId(nativeview_hash::hybrid_interface_id_raw("module", "Storage"));
    let runtime_hash = 0x0B1F_E0EB_92EC_1C9Fu64;
    let stale_hash = 0xDEAD_BEEF_0000_0001u64;
    let ops = DummyOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<DummyOps>() as u32,
            interface_id: canonical_id,
            reserved: 0,
            schema_hash: runtime_hash,
        },
        host_ctx: core::ptr::null_mut(),
    };
    assert_eq!(
        // SAFETY: the interface and its context outlive the registry of this test.
        unsafe {
            reg.register(
                canonical_id,
                runtime_hash,
                (&raw const ops).cast(),
                size_of::<DummyOps>(),
            )
        },
        NvModStatus::Ok
    );

    // 1. Exact match -> Ok(true).
    assert_eq!(
        reg.verify_schema(canonical_id, runtime_hash, "Storage"),
        Ok(true)
    );

    // 2. Same service ID, stale schema hash -> Err naming service + both hashes.
    let err = reg
        .verify_schema(canonical_id, stale_hash, "Storage")
        .expect_err("schema hash mismatch must fail loudly");
    assert!(err.contains("Storage"), "missing service name: {err}");
    assert!(
        err.contains(&format!("0x{stale_hash:016X}")),
        "missing client hash: {err}"
    );
    assert!(
        err.contains(&format!("0x{runtime_hash:016X}")),
        "missing runtime hash: {err}"
    );

    // 3. Stale manual service ID (0x0018) with service name "Storage" -> Err naming both IDs + hashes.
    let err = reg
        .verify_schema(InterfaceId(0x0018), stale_hash, "Storage")
        .expect_err("stale manual service ID must fail loudly");
    assert!(err.contains("Storage"), "missing service name: {err}");
    assert!(err.contains("0x00000018"), "missing client ID: {err}");
    assert!(
        err.contains(&format!("0x{:08X}", canonical_id.0)),
        "missing runtime ID: {err}"
    );
    assert!(
        err.contains(&format!("0x{stale_hash:016X}")),
        "missing client hash: {err}"
    );
    assert!(
        err.contains(&format!("0x{runtime_hash:016X}")),
        "missing runtime hash: {err}"
    );

    // 4. Unloaded optional module with valid canonical XXH64 ID -> Ok(false) (Unsupported, not mismatch).
    let other_id = InterfaceId(nativeview_hash::hybrid_interface_id_raw("module", "Clipboard"));
    assert_eq!(
        reg.verify_schema(other_id, 0x1234_5678, "Clipboard"),
        Ok(false)
    );

    assert!(reg.unregister(canonical_id, runtime_hash, (&raw const ops).cast()));
}
