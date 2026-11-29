//! Runtime ABI v8 direct-FFI host-ops, async completion, event emit, and surface-token C ABI
//! contract tests.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use nve_abi::{
    DirectOpsHeader, HostServiceId, InterfaceId, NveModStatus, NveRuntimeConfig, NveRuntimeStatus,
    NveSurfaceToken, SurfaceId, NVE_DIRECT_ABI_VERSION,
};

use super::get_api;

const TEST_IFACE_ID: InterfaceId = InterfaceId(0x00F0_8001);
const TEST_SCHEMA_HASH: u64 = nve_abi::xxh64(b"nve.test.direct_v8_schema", 0);
static DROP_HITS: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
struct DummyDirectOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
    drop_fn: unsafe extern "C" fn(*mut c_void),
}

unsafe extern "C" fn dummy_drop(_ctx: *mut c_void) {
    DROP_HITS.fetch_add(1, Ordering::Release);
}

#[test]
fn c_abi_v8_direct_slots_null_guards_cross_thread_and_lifecycle() {
    let api = get_api();
    let null_h = std::ptr::null_mut();

    // 1. Null-handle and invalid-arg guards on v8 slots 37..=42.
    let mut out_token = NveSurfaceToken::NULL;
    // SAFETY: Null pointers and invalid args are explicitly guarded by every v8 C ABI entry point.
    unsafe {
        assert_eq!(
            (api.register_host_ops)(TEST_IFACE_ID, TEST_SCHEMA_HASH, std::ptr::null(), 0),
            NveModStatus::InvalidArg.as_i32()
        );
        assert_eq!(
            (api.unregister_host_ops)(TEST_IFACE_ID, TEST_SCHEMA_HASH, std::ptr::null()),
            0
        );
        assert!(
            (api.get_host_ops)(TEST_IFACE_ID, TEST_SCHEMA_HASH, 8).is_null(),
            "unregistered interface_id must return NULL"
        );
        assert_eq!(
            (api.direct_surface_token)(null_h, &mut out_token),
            NveRuntimeStatus::InvalidArg.as_i32()
        );
        assert_eq!(
            (api.direct_surface_token)(null_h, std::ptr::null_mut()),
            NveRuntimeStatus::InvalidArg.as_i32()
        );
        (api.direct_async_done)(
            std::ptr::null_mut(),
            1,
            NveModStatus::Ok.as_i32(),
            std::ptr::null(),
            0,
        );
        assert_eq!(
            (api.direct_event_emit)(
                std::ptr::null_mut(),
                NveSurfaceToken::NULL,
                HostServiceId(TEST_IFACE_ID.0),
                1,
                0,
                std::ptr::null(),
                4
            ),
            NveModStatus::InvalidArg.as_i32()
        );
    }

    // 2. Register -> get_host_ops -> unregister lifecycle.
    DROP_HITS.store(0, Ordering::Release);
    let ops_size = std::mem::size_of::<DummyDirectOps>();
    let ops = Box::into_raw(Box::new(DummyDirectOps {
        header: DirectOpsHeader {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: ops_size as u32,
            interface_id: TEST_IFACE_ID,
            reserved: 0,
            schema_hash: TEST_SCHEMA_HASH,
        },
        host_ctx: std::ptr::null_mut(),
        drop_fn: dummy_drop,
    }));

    // SAFETY: `ops` stays live until after `unregister_host_ops` returns.
    unsafe {
        assert_eq!(
            (api.register_host_ops)(TEST_IFACE_ID, TEST_SCHEMA_HASH, ops.cast(), ops_size),
            NveModStatus::Ok.as_i32()
        );
        let got = (api.get_host_ops)(TEST_IFACE_ID, TEST_SCHEMA_HASH, ops_size);
        assert_eq!(got, ops.cast::<c_void>());
        assert!(
            (api.get_host_ops)(TEST_IFACE_ID, TEST_SCHEMA_HASH + 1, ops_size).is_null(),
            "mismatched schema_hash must return NULL"
        );
        assert!(
            (api.get_host_ops)(TEST_IFACE_ID, TEST_SCHEMA_HASH, ops_size + 8).is_null(),
            "oversized expected_size must return NULL"
        );
        assert_eq!(
            (api.unregister_host_ops)(TEST_IFACE_ID, TEST_SCHEMA_HASH, ops.cast()),
            1
        );
        assert!(
            (api.get_host_ops)(TEST_IFACE_ID, TEST_SCHEMA_HASH, ops_size).is_null(),
            "unregistered ops must return NULL"
        );
        let boxed = Box::from_raw(ops);
        (boxed.drop_fn)(std::ptr::null_mut());
        assert_eq!(DROP_HITS.load(Ordering::Acquire), 1);
    }

    // 3. Live runtime surface token & cross-thread v8 calls.
    let cfg = NveRuntimeConfig {
        surface_id: 11,
        width: 320.0,
        height: 240.0,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: Valid config on owner thread.
    let h = unsafe { (api.create)(&cfg) };
    assert!(!h.is_null());

    // Detached surface returns `SurfaceToken::NULL` (reload_gen == 0).
    // SAFETY: Valid handle on owner thread.
    unsafe {
        assert_eq!(
            (api.direct_surface_token)(h, &mut out_token),
            NveRuntimeStatus::Ok.as_i32()
        );
        assert_eq!(out_token, NveSurfaceToken::NULL);
    }

    let h_addr = h as usize;
    std::thread::spawn(move || {
        let h_bg = h_addr as *mut c_void;
        let mut bg_tok = NveSurfaceToken::new(SurfaceId::ROOT, 99);
        // SAFETY: `h_bg` stays alive until this thread joins; v8 direct slots are thread-safe.
        unsafe {
            assert_eq!(
                (api.direct_surface_token)(h_bg, &mut bg_tok),
                NveRuntimeStatus::Ok.as_i32()
            );
            assert_eq!(bg_tok, NveSurfaceToken::NULL);
            (api.direct_async_done)(
                std::ptr::null_mut(),
                999,
                NveModStatus::Ok.as_i32(),
                std::ptr::null(),
                0,
            );
            assert_eq!(
                (api.direct_event_emit)(
                    std::ptr::null_mut(),
                    NveSurfaceToken::NULL,
                    HostServiceId(TEST_IFACE_ID.0),
                    7,
                    0,
                    std::ptr::null(),
                    0
                ),
                NveModStatus::Ok.as_i32()
            );
        }
    })
    .join()
    .expect("cross-thread v8 probe");

    // SAFETY: Destroy once on owner thread.
    unsafe { (api.destroy)(h) };
}
