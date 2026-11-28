use core::ffi::c_void;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nve_abi::id::InterfaceId;
use nve_abi::sink::{
    DirectHostRegistry, DirectOpsHeader, NveModStatus, OwnedHostOps, NVE_DIRECT_ABI_VERSION,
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
            abi_version: NVE_DIRECT_ABI_VERSION,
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
    assert_eq!(reg.register_owned(&owned), NveModStatus::Ok);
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
            abi_version: NVE_DIRECT_ABI_VERSION,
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
        NveModStatus::Ok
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
