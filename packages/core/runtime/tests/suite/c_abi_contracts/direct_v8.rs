//! Runtime ABI v8 direct-FFI host-ops, async completion, event emit, and surface-token C ABI
//! contract tests.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{
    DirectOpsHeader, HostServiceId, InterfaceId, NvBufferSlice, NvHostStatus, NvModStatus,
    NvRuntimeConfig, NvRuntimeStatus, NvSurfaceToken, SurfaceId, NV_DIRECT_ABI_VERSION,
    NV_HOST_METHOD_VERIFY_SCHEMA,
};

use super::get_api;

const TEST_IFACE_ID: InterfaceId = InterfaceId(0x00F0_8001);
const TEST_SCHEMA_HASH: u64 = nativeview_abi::xxh64(b"nv.test.direct_v8_schema", 0);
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
    let mut out_token = NvSurfaceToken::NULL;
    // SAFETY: Null pointers and invalid args are explicitly guarded by every v8 C ABI entry point.
    unsafe {
        assert_eq!(
            (api.register_host_ops)(TEST_IFACE_ID, TEST_SCHEMA_HASH, std::ptr::null(), 0),
            NvModStatus::InvalidArg.as_i32()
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
            NvRuntimeStatus::InvalidArg.as_i32()
        );
        assert_eq!(
            (api.direct_surface_token)(null_h, std::ptr::null_mut()),
            NvRuntimeStatus::InvalidArg.as_i32()
        );
        (api.direct_async_done)(
            std::ptr::null_mut(),
            1,
            NvModStatus::Ok.as_i32(),
            std::ptr::null(),
            0,
        );
        assert_eq!(
            (api.direct_event_emit)(
                std::ptr::null_mut(),
                NvSurfaceToken::NULL,
                HostServiceId(TEST_IFACE_ID.0),
                1,
                0,
                std::ptr::null(),
                4
            ),
            NvModStatus::InvalidArg.as_i32()
        );
    }

    // 2. Register -> get_host_ops -> unregister lifecycle.
    DROP_HITS.store(0, Ordering::Release);
    let ops_size = std::mem::size_of::<DummyDirectOps>();
    let ops = Box::into_raw(Box::new(DummyDirectOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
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
            NvModStatus::Ok.as_i32()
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
    let cfg = NvRuntimeConfig {
        surface_id: 11,
        width: 320.0,
        height: 240.0,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: Valid config on owner thread.
    // SAFETY: `api.create` is a valid C ABI function pointer and `cfg` is initialized.
    let h = unsafe { (api.create)(&cfg) };
    assert!(!h.is_null());

    // Detached surface returns `SurfaceToken::NULL` (reload_gen == 0).
    // SAFETY: Valid handle on owner thread.
    unsafe {
        assert_eq!(
            (api.direct_surface_token)(h, &mut out_token),
            NvRuntimeStatus::Ok.as_i32()
        );
        assert_eq!(out_token, NvSurfaceToken::NULL);
    }

    let h_addr = h as usize;
    std::thread::spawn(move || {
        let h_bg = h_addr as *mut c_void;
        let mut bg_tok = NvSurfaceToken::new(SurfaceId::ROOT, 99);
        // SAFETY: `h_bg` stays alive until this thread joins; v8 direct slots are thread-safe.
        unsafe {
            assert_eq!(
                (api.direct_surface_token)(h_bg, &mut bg_tok),
                NvRuntimeStatus::Ok.as_i32()
            );
            assert_eq!(bg_tok, NvSurfaceToken::NULL);
            (api.direct_async_done)(
                std::ptr::null_mut(),
                999,
                NvModStatus::Ok.as_i32(),
                std::ptr::null(),
                0,
            );
            assert_eq!(
                (api.direct_event_emit)(
                    std::ptr::null_mut(),
                    NvSurfaceToken::NULL,
                    HostServiceId(TEST_IFACE_ID.0),
                    7,
                    0,
                    std::ptr::null(),
                    0
                ),
                NvModStatus::Ok.as_i32()
            );
        }
    })
    .join()
    .expect("cross-thread v8 probe");

    // SAFETY: Destroy once on owner thread.
    unsafe { (api.destroy)(h) };
}

#[test]
fn invoke_host_service_reports_schema_mismatch_with_service_name_and_hashes() {
    let api = get_api();
    let cfg = NvRuntimeConfig {
        surface_id: 23,
        width: 320.0,
        height: 240.0,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: `api.create` is a valid C ABI function pointer and `cfg` is initialized.
    let h = unsafe { (api.create)(&cfg) };
    assert!(!h.is_null());

    let svc_name = "SchemaDriftProbe";
    let canonical_id =
        InterfaceId(nativeview_abi::hybrid_module_interface_id(svc_name).0);
    let runtime_hash = 0x1122_3344_5566_7788u64;
    let stale_hash = 0xAABB_CCDD_EEFF_0011u64;
    let ops_size = std::mem::size_of::<DummyDirectOps>();
    let ops = Box::into_raw(Box::new(DummyDirectOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: ops_size as u32,
            interface_id: canonical_id,
            reserved: 0,
            schema_hash: runtime_hash,
        },
        host_ctx: std::ptr::null_mut(),
        drop_fn: dummy_drop,
    }));

    let mut verify_req = Vec::new();
    verify_req.extend_from_slice(&runtime_hash.to_le_bytes());
    verify_req.extend_from_slice(svc_name.as_bytes());

    let mut stale_req = Vec::new();
    stale_req.extend_from_slice(&stale_hash.to_le_bytes());
    stale_req.extend_from_slice(svc_name.as_bytes());

    // SAFETY: `h` and `ops` are valid live pointers for this C ABI integration test.
    unsafe {
        assert_eq!(
            (api.register_host_ops)(canonical_id, runtime_hash, ops.cast(), ops_size),
            NvModStatus::Ok.as_i32()
        );

        let mut out_buf = [0u8; 512];
        let mut out_len = 0usize;

        // 1. Matching `(service_id, schema_hash, service_name)` -> NV_HOST_OK.
        let rc_ok = (api.invoke_host_service)(
            h,
            1,
            HostServiceId(canonical_id.0),
            NV_HOST_METHOD_VERIFY_SCHEMA,
            NvBufferSlice::from_slice(&verify_req),
            out_buf.as_mut_ptr(),
            out_buf.len(),
            &mut out_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        );
        assert_eq!(rc_ok, NvHostStatus::Ok.as_i32());

        // 2. Schema-hash mismatch -> NV_HOST_SCHEMA_MISMATCH (-9) naming service + both hashes.
        out_len = 0;
        let rc_hash = (api.invoke_host_service)(
            h,
            1,
            HostServiceId(canonical_id.0),
            NV_HOST_METHOD_VERIFY_SCHEMA,
            NvBufferSlice::from_slice(&stale_req),
            out_buf.as_mut_ptr(),
            out_buf.len(),
            &mut out_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        );
        assert_eq!(rc_hash, NvHostStatus::SchemaMismatch.as_i32());
        let msg = std::str::from_utf8(&out_buf[..out_len]).expect("UTF-8 diagnostic");
        assert!(msg.contains(svc_name), "missing service name: {msg}");
        assert!(msg.contains("0xAABBCCDDEEFF0011"), "missing client hash: {msg}");
        assert!(msg.contains("0x1122334455667788"), "missing runtime hash: {msg}");

        // 3. Stale manual service ID (0x0018) on normal method (method_id = 1) -> NV_HOST_SCHEMA_MISMATCH (-9), NOT Unsupported (-2).
        out_len = 0;
        let rc_legacy = (api.invoke_host_service)(
            h,
            1,
            HostServiceId(0x0018),
            1,
            NvBufferSlice::EMPTY,
            out_buf.as_mut_ptr(),
            out_buf.len(),
            &mut out_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        );
        assert_eq!(rc_legacy, NvHostStatus::SchemaMismatch.as_i32());
        let legacy_msg = std::str::from_utf8(&out_buf[..out_len]).expect("UTF-8 diagnostic");
        assert!(legacy_msg.contains("0x00000018"), "missing retired ID: {legacy_msg}");
        assert!(
            legacy_msg.contains("0x1122334455667788"),
            "missing registered runtime hash: {legacy_msg}"
        );

        // 4. Genuinely absent valid XXH64 service ID -> NV_HOST_UNSUPPORTED (-2).
        let absent_id = nativeview_abi::hybrid_module_interface_id("UnloadedOptionalService");
        out_len = 0;
        let rc_absent = (api.invoke_host_service)(
            h,
            1,
            HostServiceId(absent_id.0),
            1,
            NvBufferSlice::EMPTY,
            out_buf.as_mut_ptr(),
            out_buf.len(),
            &mut out_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        );
        assert_eq!(rc_absent, NvHostStatus::Unsupported.as_i32());

        assert_eq!(
            (api.unregister_host_ops)(canonical_id, runtime_hash, ops.cast()),
            1
        );
        drop(Box::from_raw(ops));
        (api.destroy)(h);
    }
}
