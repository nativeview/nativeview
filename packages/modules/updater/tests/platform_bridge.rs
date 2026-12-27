//! Integration tests for sound FFI platform bridge registration (`nv_updater_register_platform_bridge`,
//! generation-guarded unregistration, `destroy_ctx` deferral, deadlock-free re-entrant callbacks,
//! safe `register_owned_platform_bridge`), `PlatformBridgeApplier`, Authenticode verification,
//! throttled platform progress reporting, and `nv_updater_active_ota_release_tag`.

use core::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nativeview_abi::NvModStatus;
use nativeview_updater::config::{
    nv_updater_get_app_store_id, nv_updater_get_msix_appinstaller_uri,
    nv_updater_set_default_data_dir, nv_updater_set_embedded_config_json,
};
use nativeview_updater::native::{
    NV_UPDATER_PLATFORM_COMPLETION_CANCELLED, NV_UPDATER_PLATFORM_COMPLETION_FAILED,
    NV_UPDATER_PLATFORM_COMPLETION_OK, NvUpdatePlatformBridge, OsSwapVerifier,
    PlatformBridgeApplier, PlatformBridgeHandler, StoreCacheInvalidateFn, SwapTargetKind,
    SwapVerifier, UpdatePlatformBridge, has_platform_bridge, last_platform_completion,
    nv_updater_check_store_update, nv_updater_check_store_update_ex,
    nv_updater_detect_install_origin, nv_updater_invalidate_store_cache,
    nv_updater_present_store_sheet, nv_updater_register_platform_bridge,
    nv_updater_register_platform_bridge_with_destructor,
    nv_updater_register_store_cache_invalidator, nv_updater_report_platform_completion,
    nv_updater_report_platform_progress, nv_updater_unregister_platform_bridge,
    nv_updater_unregister_platform_bridge_gen, nv_updater_verify_os_signature,
    register_owned_platform_bridge, unregister_platform_bridge, unregister_platform_bridge_gen,
};
use nativeview_updater::ota::OtaSlotManager;
use nativeview_updater::ota::boot_c_api::{
    NV_UPDATER_BOOT_FLAG_OTA_SLOT, NV_UPDATER_BOOT_FLAG_ROLLED_BACK,
    NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH, NV_UPDATER_NATIVE_BOOT_CLEAN,
    NV_UPDATER_NATIVE_BOOT_CONFIRMED, NV_UPDATER_NATIVE_BOOT_NOT_REPLACEMENT,
    NV_UPDATER_NATIVE_BOOT_ROLLBACK_DEFERRED, NV_UPDATER_NATIVE_BOOT_ROLLED_BACK,
    nv_updater_abort_ota_boot, nv_updater_activate_boot_assets,
    nv_updater_active_ota_release_tag, nv_updater_boot_expected_digests,
    nv_updater_boot_mark_healthy, nv_updater_boot_resolve_from_config,
    nv_updater_boot_resolve_slot, nv_updater_boot_resolve_slot_token, nv_updater_boot_rollback,
    nv_updater_commit_ota_boot, nv_updater_free_buffer, nv_updater_mark_healthy,
    nv_updater_mark_healthy_token, nv_updater_mark_ota_boot_healthy, nv_updater_prepare_ota_boot,
    nv_updater_read_verified_ota_asset, nv_updater_reconcile_native_boot,
    nv_updater_reconcile_native_boot_ex, nv_updater_relaunch_executable,
};
use nativeview_updater::{
    ApplyMode, InstallOrigin, PayloadFormat, StagedPayload, UpdateKind, UpdatePhase, UpdaterError,
    UpdaterRouter, sha256_hex_bytes,
};

static BRIDGE_TEST_LOCK: Mutex<()> = Mutex::new(());
static CHECK_CALLS: AtomicI32 = AtomicI32::new(0);
static SHEET_CALLS: AtomicI32 = AtomicI32::new(0);
static VERIFY_RESULT: AtomicI32 = AtomicI32::new(0);
static VERIFY_CALLS: AtomicUsize = AtomicUsize::new(0);
static REJECT_DLL_SUBSTR: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn mock_check_store(_ctx: *mut c_void) -> i32 {
    CHECK_CALLS.fetch_add(1, Ordering::SeqCst);
    1
}

unsafe extern "C" fn mock_present_sheet(_ctx: *mut c_void) -> i32 {
    SHEET_CALLS.fetch_add(1, Ordering::SeqCst);
    0
}

unsafe extern "C" fn mock_verify_sig(
    _ctx: *mut c_void,
    path_ptr: *const u8,
    path_len: usize,
) -> i32 {
    if path_ptr.is_null() || path_len == 0 {
        return -1;
    }
    VERIFY_CALLS.fetch_add(1, Ordering::SeqCst);
    if REJECT_DLL_SUBSTR.load(Ordering::SeqCst) {
        // SAFETY: Test callback guarantees `path_ptr..path_len` is valid UTF-8.
        let s = unsafe { core::str::from_utf8(core::slice::from_raw_parts(path_ptr, path_len)) }
            .unwrap_or("");
        if s.ends_with(".dll") {
            return -1;
        }
    }
    VERIFY_RESULT.load(Ordering::SeqCst)
}

#[test]
fn platform_bridge_c_abi_and_router_store_apply() {
    let _guard = BRIDGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    CHECK_CALLS.store(0, Ordering::SeqCst);
    SHEET_CALLS.store(0, Ordering::SeqCst);
    VERIFY_RESULT.store(0, Ordering::SeqCst);
    VERIFY_CALLS.store(0, Ordering::SeqCst);
    REJECT_DLL_SUBSTR.store(false, Ordering::SeqCst);

    nv_updater_unregister_platform_bridge();
    assert_eq!(nv_updater_check_store_update(), NvModStatus::Unsupported as i32);
    assert_eq!(nv_updater_present_store_sheet(), NvModStatus::Unsupported as i32);

    // Null pointer returns generation 0.
    assert_eq!(
        // SAFETY: Null pointer rejection test.
        unsafe { nv_updater_register_platform_bridge(core::ptr::null()) },
        0
    );

    // Fail-closed: WindowsStagedDir MUST fail when no verifier bridge is registered.
    let tmp = tempfile::tempdir().expect("tempdir");
    let staged_dir = tmp.path().join("staged");
    std::fs::create_dir_all(staged_dir.join("bin")).expect("mkdir");
    let fake_exe = staged_dir.join("app.exe");
    let fake_dll = staged_dir.join("bin").join("helper.dll");
    std::fs::write(&fake_exe, b"MZ").expect("write exe");
    std::fs::write(&fake_dll, b"MZ").expect("write dll");
    assert!(
        OsSwapVerifier
            .verify_bundle(&staged_dir, SwapTargetKind::WindowsStagedDir)
            .is_err(),
        "WindowsStagedDir must fail closed when no OS verifier bridge is registered"
    );

    let bridge = UpdatePlatformBridge {
        ctx: core::ptr::null_mut(),
        check_store_update: Some(mock_check_store),
        present_store_sheet: Some(mock_present_sheet),
        verify_os_signature: Some(mock_verify_sig),
    };
    // SAFETY: Static thread-safe mock callbacks with null ctx.
    let gen1 = unsafe { nv_updater_register_platform_bridge(&bridge) };
    assert!(gen1 >= 1, "expected monotonic generation >= 1, got {gen1}");
    assert_eq!(nv_updater_check_store_update(), 1);
    assert_eq!(CHECK_CALLS.load(Ordering::SeqCst), 1);

    let router = UpdaterRouter::builder()
        .with_origin(InstallOrigin::GooglePlay)
        .with_applier(Arc::new(PlatformBridgeApplier))
        .build();
    let staged = StagedPayload {
        update_id: "play-42".into(),
        kind: UpdateKind::StoreNative,
        format: PayloadFormat::Unknown,
        version: "2.0.0".into(),
        sequence: 42,
        staged_path: PathBuf::from("play://store"),
        sha256_hex: String::new(),
        used_delta: false,
        metadata_json: None,
    };
    let outcome = router.apply(&staged, ApplyMode::StoreSheet).expect("apply store sheet");
    assert_eq!(outcome.phase, UpdatePhase::Applying);
    assert_eq!(SHEET_CALLS.load(Ordering::SeqCst), 1);

    let path_str = fake_exe.to_string_lossy();
    assert_eq!(
        // SAFETY: Valid UTF-8 path slice.
        unsafe { nv_updater_verify_os_signature(path_str.as_ptr(), path_str.len()) },
        NvModStatus::Ok as i32
    );
    VERIFY_CALLS.store(0, Ordering::SeqCst);
    OsSwapVerifier
        .verify_bundle(&staged_dir, SwapTargetKind::WindowsStagedDir)
        .expect("trusted Windows staged dir passes");
    assert_eq!(VERIFY_CALLS.load(Ordering::SeqCst), 2);

    // Reject empty / zero-PE staged directory.
    let empty_dir = tmp.path().join("empty_staged");
    std::fs::create_dir_all(&empty_dir).expect("mkdir empty");
    std::fs::write(empty_dir.join("readme.txt"), b"no pe here").expect("write txt");
    assert!(
        OsSwapVerifier
            .verify_bundle(&empty_dir, SwapTargetKind::WindowsStagedDir)
            .is_err()
    );

    // Reject staged directory if any nested .dll fails Authenticode.
    REJECT_DLL_SUBSTR.store(true, Ordering::SeqCst);
    assert!(
        OsSwapVerifier
            .verify_bundle(&staged_dir, SwapTargetKind::WindowsStagedDir)
            .is_err()
    );
    REJECT_DLL_SUBSTR.store(false, Ordering::SeqCst);

    VERIFY_RESULT.store(-1, Ordering::SeqCst);
    assert_eq!(
        // SAFETY: Valid UTF-8 path slice.
        unsafe { nv_updater_verify_os_signature(path_str.as_ptr(), path_str.len()) },
        NvModStatus::PermissionDenied as i32
    );

    // Progress reporting and origin detection.
    let uid = b"play-42";
    assert_eq!(
        // SAFETY: Valid UTF-8 slice.
        unsafe { nv_updater_report_platform_progress(uid.as_ptr(), uid.len(), 65_536, 131_072, 1, 0) },
        NvModStatus::Ok as i32
    );
    let _origin = nv_updater_detect_install_origin();

    // Generation-guarded unregister removes gen1 and returns false on second attempt.
    assert!(nv_updater_unregister_platform_bridge_gen(gen1));
    assert!(!nv_updater_unregister_platform_bridge_gen(gen1));
    assert!(!has_platform_bridge());
}

#[test]
fn bridge_destroy_ctx_defers_until_last_inflight_call_and_reentrancy_never_deadlocks() {
    let _guard = BRIDGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    static ENTERED: AtomicBool = AtomicBool::new(false);
    static RELEASE: AtomicBool = AtomicBool::new(false);
    static DESTROYED: AtomicUsize = AtomicUsize::new(0);

    ENTERED.store(false, Ordering::SeqCst);
    RELEASE.store(false, Ordering::SeqCst);
    DESTROYED.store(0, Ordering::SeqCst);

    unsafe extern "C" fn slow_check(_ctx: *mut c_void) -> i32 {
        ENTERED.store(true, Ordering::SeqCst);
        while !RELEASE.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        1
    }

    unsafe extern "C" fn destroy_ctx(_ctx: *mut c_void) {
        DESTROYED.fetch_add(1, Ordering::SeqCst);
    }

    let bridge = UpdatePlatformBridge {
        ctx: core::ptr::null_mut(),
        check_store_update: Some(slow_check),
        present_store_sheet: None,
        verify_os_signature: None,
    };
    // SAFETY: Static thread-safe mock callbacks.
    let gen_a = unsafe {
        nv_updater_register_platform_bridge_with_destructor(&bridge, Some(destroy_ctx))
    };
    assert!(gen_a >= 1);

    let caller = std::thread::spawn(nv_updater_check_store_update);
    while !ENTERED.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
    }

    // Unregister returns IMMEDIATELY without deadlocking, yet `destroy_ctx` MUST NOT have run
    // while `slow_check` still holds its `Arc<RegisteredBridge>` clone!
    assert!(nv_updater_unregister_platform_bridge_gen(gen_a));
    assert!(!has_platform_bridge());
    assert_eq!(
        DESTROYED.load(Ordering::SeqCst),
        0,
        "destroy_ctx must NOT run while an in-flight call is active"
    );

    RELEASE.store(true, Ordering::SeqCst);
    assert_eq!(caller.join().expect("join caller"), 1);
    assert_eq!(
        DESTROYED.load(Ordering::SeqCst),
        1,
        "destroy_ctx must run exactly once after the last in-flight call finishes"
    );

    // Re-entrant callback calling unregister/register MUST NOT deadlock!
    unsafe extern "C" fn reentrant_check(_ctx: *mut c_void) -> i32 {
        nv_updater_unregister_platform_bridge();
        1
    }
    let reentrant = UpdatePlatformBridge {
        ctx: core::ptr::null_mut(),
        check_store_update: Some(reentrant_check),
        present_store_sheet: None,
        verify_os_signature: None,
    };
    // SAFETY: Static thread-safe callback.
    let _gen_r = unsafe { nv_updater_register_platform_bridge(&reentrant) };
    assert_eq!(nv_updater_check_store_update(), 1);
    assert!(!has_platform_bridge());
}

#[test]
fn owned_platform_bridge_guard_and_generation_isolation() {
    let _guard = BRIDGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    nv_updater_unregister_platform_bridge();

    struct MockOwnedHandler {
        available: bool,
        verified: AtomicUsize,
    }
    impl PlatformBridgeHandler for MockOwnedHandler {
        fn check_store_update(&self) -> Result<bool, UpdaterError> {
            Ok(self.available)
        }
        fn present_store_sheet(&self) -> Result<(), UpdaterError> {
            Ok(())
        }
        fn verify_os_signature(&self, _path: &Path) -> Result<Option<()>, UpdaterError> {
            self.verified.fetch_add(1, Ordering::SeqCst);
            Ok(Some(()))
        }
    }

    let h1 = Arc::new(MockOwnedHandler {
        available: false,
        verified: AtomicUsize::new(0),
    });
    let h2 = Arc::new(MockOwnedHandler {
        available: true,
        verified: AtomicUsize::new(0),
    });

    let g1 = register_owned_platform_bridge(Arc::clone(&h1) as Arc<dyn PlatformBridgeHandler>);
    assert_eq!(nv_updater_check_store_update(), 0);

    let g2 = register_owned_platform_bridge(Arc::clone(&h2) as Arc<dyn PlatformBridgeHandler>);
    assert!(g2.generation() > g1.generation());
    assert_eq!(nv_updater_check_store_update(), 1);

    // Dropping older guard g1 MUST NOT remove newer registration g2!
    let old_gen = g1.generation();
    drop(g1);
    assert!(!unregister_platform_bridge_gen(old_gen));
    assert!(has_platform_bridge());
    assert_eq!(nv_updater_check_store_update(), 1);

    // Dropping g2 unregisters cleanly.
    drop(g2);
    assert!(!has_platform_bridge());
}

#[test]
fn active_ota_release_tag_tracks_slot_lifecycle_for_frame0_invalidation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data_dir = dir.path().to_string_lossy();
    let ver = "1.0.0";
    let fp = "fp-1";

    let read_tag = || {
        let mut buf = vec![0u8; 256];
        let mut len = 0usize;
        // SAFETY: Valid UTF-8 input slices and writable output buffer.
        let rc = unsafe {
            nv_updater_active_ota_release_tag(
                data_dir.as_ptr(),
                data_dir.len(),
                ver.as_ptr(),
                ver.len(),
                fp.as_ptr(),
                fp.len(),
                buf.as_mut_ptr(),
                buf.len(),
                &mut len,
            )
        };
        assert_eq!(rc, NvModStatus::Ok as i32);
        String::from_utf8(buf[..len].to_vec()).expect("utf8 tag")
    };

    assert_eq!(read_tag(), "");

    let wasm = b"\0asm\x01\0\0\0";
    let sha = sha256_hex_bytes(wasm);
    let mut mgr = OtaSlotManager::open(dir.path(), ver, fp).expect("open");
    mgr.stage_and_activate("ota-1.1.0-7", "1.1.0", 7, wasm, &sha, &[])
        .expect("stage");

    assert_eq!(read_tag(), "a:ota-1.1.0-7:7");

    mgr.rollback(Some("test")).expect("rollback");
    assert_eq!(read_tag(), "");
}

#[test]
fn c_abi_layout_and_policy_header_parity() {
    use core::mem::{align_of, offset_of, size_of};
    use nativeview_updater::native::NvUpdatePlatformBridge;

    // Compile-time & runtime layout parity with `typedef struct NvUpdatePlatformBridge` in policy.h.
    const PTR: usize = size_of::<*mut c_void>();
    const _: () = assert!(size_of::<NvUpdatePlatformBridge>() == 4 * PTR);
    const _: () = assert!(align_of::<NvUpdatePlatformBridge>() == align_of::<*mut c_void>());
    const _: () = assert!(offset_of!(NvUpdatePlatformBridge, ctx) == 0);
    const _: () = assert!(offset_of!(NvUpdatePlatformBridge, check_store_update) == PTR);
    const _: () = assert!(offset_of!(NvUpdatePlatformBridge, present_store_sheet) == 2 * PTR);
    const _: () = assert!(offset_of!(NvUpdatePlatformBridge, verify_os_signature) == 3 * PTR);
    const _: () = assert!(NV_UPDATER_BOOT_FLAG_OTA_SLOT == (1u32 << 0));
    const _: () = assert!(NV_UPDATER_BOOT_FLAG_ROLLED_BACK == (1u32 << 1));

    let header = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("cxx/include/nv/updater/policy.h"),
    )
    .expect("read policy.h");

    for required in [
        "NV_UPDATER_BOOT_FLAG_OTA_SLOT    (1u << 0)",
        "NV_UPDATER_BOOT_FLAG_ROLLED_BACK (1u << 1)",
        "typedef struct NvUpdatePlatformBridge",
        "NV_UPDATER_NATIVE_BOOT_ROLLBACK_DEFERRED",
        "nv_updater_reconcile_native_boot(",
        "nv_updater_reconcile_native_boot_ex(",
        "nv_updater_relaunch_executable(",
        "nv_updater_prepare_ota_boot(",
        "nv_updater_commit_ota_boot(",
        "nv_updater_abort_ota_boot(",
        "nv_updater_mark_ota_boot_healthy(",
        "nv_updater_read_verified_ota_asset(",
        "nv_updater_free_buffer(",
        "nv_updater_boot_resolve_from_config(",
        "nv_updater_boot_expected_digests(",
        "nv_updater_boot_mark_healthy(",
        "nv_updater_boot_rollback(",
        "nv_updater_set_default_data_dir(",
        "nv_updater_set_embedded_config_json(",
        "nv_updater_get_app_store_id(",
        "nv_updater_get_msix_appinstaller_uri(",
        "nv_updater_boot_resolve_slot(",
        "nv_updater_boot_resolve_slot_token(",
        "nv_updater_mark_healthy(",
        "nv_updater_mark_healthy_token(",
        "nv_updater_active_ota_release_tag(",
        "nv_updater_activate_boot_assets(",
        "nv_updater_register_platform_bridge(",
        "nv_updater_register_platform_bridge_with_destructor(",
        "nv_updater_unregister_platform_bridge_gen(",
        "nv_updater_unregister_platform_bridge(",
        "nv_updater_detect_install_origin(",
        "nv_updater_check_store_update(",
        "nv_updater_check_store_update_ex(",
        "nv_updater_invalidate_store_cache(",
        "nv_updater_register_store_cache_invalidator(",
        "nv_updater_present_store_sheet(",
        "nv_updater_verify_os_signature(",
        "nv_updater_report_platform_progress(",
        "nv_updater_report_platform_completion(",
    ] {
        assert!(
            header.contains(required),
            "policy.h missing expected C ABI declaration `{required}`"
        );
    }
}

// Rust-side compile-time FFI signature assertions (P2.1): any drift in an exported Rust signature
// fails compilation immediately alongside the C11 header check!
const _: extern "C" fn() -> i32 = nv_updater_reconcile_native_boot;
const _: unsafe extern "C" fn(*mut u8, usize, *mut usize) -> i32 =
    nv_updater_reconcile_native_boot_ex;
const _: unsafe extern "C" fn(*const u8, usize) -> i32 = nv_updater_relaunch_executable;
const _: unsafe extern "C" fn(
    *const u8, usize, u64, *mut *mut u8, *mut usize, *mut u64,
) -> i32 = nv_updater_read_verified_ota_asset;
const _: unsafe extern "C" fn(*mut u8, usize) = nv_updater_free_buffer;
const _: unsafe extern "C" fn(
    *mut u64,
    *mut u8, usize, *mut usize,
    *mut u8, usize, *mut usize,
    *mut u8, usize, *mut usize,
    *mut u8, usize, *mut usize,
    *mut u8, usize, *mut usize,
    *mut u32,
) -> i32 = nv_updater_prepare_ota_boot;
const _: extern "C" fn(u64) -> i32 = nv_updater_commit_ota_boot;
const _: extern "C" fn(u64) -> i32 = nv_updater_abort_ota_boot;
const _: extern "C" fn(u64) -> i32 = nv_updater_mark_ota_boot_healthy;
const _: unsafe extern "C" fn(
    *mut u8, usize, *mut usize,
    *mut u8, usize, *mut usize,
    *mut u8, usize, *mut usize,
    *mut u8, usize, *mut usize,
    *mut u8, usize, *mut usize,
    *mut u64, *mut u32,
) -> i32 = nv_updater_boot_resolve_from_config;
const _: unsafe extern "C" fn(*mut u8, usize, *mut usize, *mut u8, usize, *mut usize) -> i32 =
    nv_updater_boot_expected_digests;
const _: extern "C" fn() -> i32 = nv_updater_boot_mark_healthy;
const _: extern "C" fn() -> i32 = nv_updater_boot_rollback;
const _: unsafe extern "C" fn(*const u8, usize) -> i32 = nv_updater_set_default_data_dir;
const _: unsafe extern "C" fn(*const u8, usize) -> i32 = nv_updater_set_embedded_config_json;
const _: unsafe extern "C" fn(*mut u8, usize, *mut usize) -> i32 = nv_updater_get_app_store_id;
const _: unsafe extern "C" fn(*mut u8, usize, *mut usize) -> i32 =
    nv_updater_get_msix_appinstaller_uri;
const _: unsafe extern "C" fn(
    *const u8, usize, *const u8, usize, *const u8, usize,
    *mut u8, usize, *mut usize, *mut u8, usize, *mut usize, *mut u32,
) -> i32 = nv_updater_boot_resolve_slot;
const _: unsafe extern "C" fn(
    *const u8, usize, *const u8, usize, *const u8, usize,
    *mut u8, usize, *mut usize, *mut u8, usize, *mut usize, *mut u32,
    *mut u8, usize, *mut usize, *mut u8, usize, *mut usize, *mut u64,
) -> i32 = nv_updater_boot_resolve_slot_token;
const _: unsafe extern "C" fn(*const u8, usize, *const u8, usize, *const u8, usize) -> i32 =
    nv_updater_mark_healthy;
const _: unsafe extern "C" fn(
    *const u8, usize, *const u8, usize, *const u8, usize,
    *const u8, usize, *const u8, usize, u64,
) -> i32 = nv_updater_mark_healthy_token;
const _: unsafe extern "C" fn(
    *const u8, usize, *const u8, usize, *const u8, usize,
    *mut u8, usize, *mut usize,
) -> i32 = nv_updater_active_ota_release_tag;
const _: unsafe extern "C" fn(*const u8, usize) -> i32 = nv_updater_activate_boot_assets;
const _: unsafe extern "C" fn(*const NvUpdatePlatformBridge) -> u64 =
    nv_updater_register_platform_bridge;
const _: unsafe extern "C" fn(
    *const NvUpdatePlatformBridge,
    Option<unsafe extern "C" fn(*mut c_void)>,
) -> u64 = nv_updater_register_platform_bridge_with_destructor;
const _: extern "C" fn(u64) -> bool = nv_updater_unregister_platform_bridge_gen;
const _: extern "C" fn() -> i32 = nv_updater_unregister_platform_bridge;
const _: extern "C" fn() -> u8 = nv_updater_detect_install_origin;
const _: extern "C" fn() -> i32 = nv_updater_check_store_update;
const _: extern "C" fn(u8) -> i32 = nv_updater_check_store_update_ex;
const _: extern "C" fn() -> i32 = nv_updater_invalidate_store_cache;
const _: unsafe extern "C" fn(*mut c_void, Option<StoreCacheInvalidateFn>) -> i32 =
    nv_updater_register_store_cache_invalidator;
const _: extern "C" fn() -> i32 = nv_updater_present_store_sheet;
const _: unsafe extern "C" fn(*const u8, usize) -> i32 = nv_updater_verify_os_signature;
const _: unsafe extern "C" fn(*const u8, usize, u64, u64, u8, u8) -> i32 =
    nv_updater_report_platform_progress;
const _: unsafe extern "C" fn(*const u8, usize, i32, *const u8, usize) -> i32 =
    nv_updater_report_platform_completion;

#[test]
fn c_abi_policy_header_compile_time_conformance_via_c11_static_asserts() {
    use core::mem::{align_of, offset_of, size_of};

    let tmp = tempfile::tempdir().expect("tempdir");
    let fixture = tmp.path().join("policy_conformance.c");
    let rust_size = size_of::<NvUpdatePlatformBridge>();
    let rust_align = align_of::<NvUpdatePlatformBridge>();
    let off_ctx = offset_of!(NvUpdatePlatformBridge, ctx);
    let off_check = offset_of!(NvUpdatePlatformBridge, check_store_update);
    let off_sheet = offset_of!(NvUpdatePlatformBridge, present_store_sheet);
    let off_sig = offset_of!(NvUpdatePlatformBridge, verify_os_signature);

    let c_src = format!(
        r#"#include <nv/updater/policy.h>
#include <stdalign.h>
#include <stddef.h>

_Static_assert(sizeof(NvUpdatePlatformBridge) == {rust_size}u, "NvUpdatePlatformBridge size mismatch");
_Static_assert(alignof(NvUpdatePlatformBridge) == {rust_align}u, "NvUpdatePlatformBridge align mismatch");
_Static_assert(offsetof(NvUpdatePlatformBridge, ctx) == {off_ctx}u, "ctx offset mismatch");
_Static_assert(offsetof(NvUpdatePlatformBridge, check_store_update) == {off_check}u, "check_store_update offset mismatch");
_Static_assert(offsetof(NvUpdatePlatformBridge, present_store_sheet) == {off_sheet}u, "present_store_sheet offset mismatch");
_Static_assert(offsetof(NvUpdatePlatformBridge, verify_os_signature) == {off_sig}u, "verify_os_signature offset mismatch");
_Static_assert(NV_UPDATER_BOOT_FLAG_OTA_SLOT == {ota_flag}u, "NV_UPDATER_BOOT_FLAG_OTA_SLOT mismatch");
_Static_assert(NV_UPDATER_BOOT_FLAG_ROLLED_BACK == {rb_flag}u, "NV_UPDATER_BOOT_FLAG_ROLLED_BACK mismatch");
_Static_assert(NV_UPDATER_NATIVE_BOOT_CLEAN == {nb_clean}, "NV_UPDATER_NATIVE_BOOT_CLEAN mismatch");
_Static_assert(NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH == {nb_await}, "NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH mismatch");
_Static_assert(NV_UPDATER_NATIVE_BOOT_CONFIRMED == {nb_conf}, "NV_UPDATER_NATIVE_BOOT_CONFIRMED mismatch");
_Static_assert(NV_UPDATER_NATIVE_BOOT_ROLLED_BACK == {nb_rb}, "NV_UPDATER_NATIVE_BOOT_ROLLED_BACK mismatch");
_Static_assert(NV_UPDATER_NATIVE_BOOT_NOT_REPLACEMENT == {nb_notrep}, "NV_UPDATER_NATIVE_BOOT_NOT_REPLACEMENT mismatch");
_Static_assert(NV_UPDATER_NATIVE_BOOT_ROLLBACK_DEFERRED == {nb_def}, "NV_UPDATER_NATIVE_BOOT_ROLLBACK_DEFERRED mismatch");
_Static_assert(NV_UPDATER_PLATFORM_COMPLETION_OK == {pc_ok}, "NV_UPDATER_PLATFORM_COMPLETION_OK mismatch");
_Static_assert(NV_UPDATER_PLATFORM_COMPLETION_CANCELLED == {pc_cancel}, "NV_UPDATER_PLATFORM_COMPLETION_CANCELLED mismatch");
_Static_assert(NV_UPDATER_PLATFORM_COMPLETION_FAILED == {pc_fail}, "NV_UPDATER_PLATFORM_COMPLETION_FAILED mismatch");

typedef int32_t (*fn_reconcile_native)(void);
typedef int32_t (*fn_reconcile_native_ex)(uint8_t*, size_t, size_t*);
typedef int32_t (*fn_relaunch_exe)(const uint8_t*, size_t);
typedef int32_t (*fn_prepare_ota)(uint64_t*, uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*, uint32_t*);
typedef int32_t (*fn_tx_op)(uint64_t);
typedef int32_t (*fn_read_ota_asset)(const uint8_t*, size_t, uint64_t, uint8_t**, size_t*, uint64_t*);
typedef void (*fn_free_buf)(uint8_t*, size_t);
typedef int32_t (*fn_boot_resolve_cfg)(uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*, uint64_t*, uint32_t*);
typedef int32_t (*fn_boot_digests)(uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*);
typedef int32_t (*fn_boot_mark)(void);
typedef int32_t (*fn_boot_rb)(void);
typedef int32_t (*fn_set_dir)(const uint8_t*, size_t);
typedef int32_t (*fn_set_cfg)(const uint8_t*, size_t);
typedef int32_t (*fn_get_str)(uint8_t*, size_t, size_t*);
typedef int32_t (*fn_boot_resolve_slot)(const uint8_t*, size_t, const uint8_t*, size_t, const uint8_t*, size_t, uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*, uint32_t*);
typedef int32_t (*fn_boot_resolve_slot_tok)(const uint8_t*, size_t, const uint8_t*, size_t, const uint8_t*, size_t, uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*, uint32_t*, uint8_t*, size_t, size_t*, uint8_t*, size_t, size_t*, uint64_t*);
typedef int32_t (*fn_mark_healthy)(const uint8_t*, size_t, const uint8_t*, size_t, const uint8_t*, size_t);
typedef int32_t (*fn_mark_healthy_tok)(const uint8_t*, size_t, const uint8_t*, size_t, const uint8_t*, size_t, const uint8_t*, size_t, const uint8_t*, size_t, uint64_t);
typedef int32_t (*fn_active_tag)(const uint8_t*, size_t, const uint8_t*, size_t, const uint8_t*, size_t, uint8_t*, size_t, size_t*);
typedef int32_t (*fn_act_assets)(const uint8_t*, size_t);
typedef uint64_t (*fn_reg_bridge_plain)(const NvUpdatePlatformBridge*);
typedef uint64_t (*fn_reg_bridge)(const NvUpdatePlatformBridge*, NvUpdaterDestroyCtxFn);
typedef bool (*fn_unreg_gen)(uint64_t);
typedef int32_t (*fn_unreg_all)(void);
typedef uint8_t (*fn_detect_origin)(void);
typedef int32_t (*fn_store_probe)(void);
typedef int32_t (*fn_store_probe_ex)(uint8_t);
typedef int32_t (*fn_reg_inv)(void*, NvUpdaterCacheInvalidateFn);
typedef int32_t (*fn_verify_sig)(const uint8_t*, size_t);
typedef int32_t (*fn_report_prog)(const uint8_t*, size_t, uint64_t, uint64_t, uint8_t, uint8_t);
typedef int32_t (*fn_report_comp)(const uint8_t*, size_t, int32_t, const uint8_t*, size_t);

typedef int32_t (*cb_store_fn)(void*);
typedef int32_t (*cb_verify_fn)(void*, const uint8_t*, size_t);

int nv_updater_abi_conformance_anchor(void) {{
    NvUpdatePlatformBridge b = {{0, 0, 0, 0}};
    void* f_ctx = b.ctx;
    cb_store_fn f_cb1 = b.check_store_update;
    cb_store_fn f_cb2 = b.present_store_sheet;
    cb_verify_fn f_cb3 = b.verify_os_signature;

    fn_reconcile_native f0 = &nv_updater_reconcile_native_boot;
    fn_reconcile_native_ex f0ex = &nv_updater_reconcile_native_boot_ex;
    fn_relaunch_exe f0r = &nv_updater_relaunch_executable;
    fn_prepare_ota f0a = &nv_updater_prepare_ota_boot;
    fn_tx_op f0b = &nv_updater_commit_ota_boot;
    fn_tx_op f0c = &nv_updater_abort_ota_boot;
    fn_tx_op f0d = &nv_updater_mark_ota_boot_healthy;
    fn_read_ota_asset f0e = &nv_updater_read_verified_ota_asset;
    fn_free_buf f0f = &nv_updater_free_buffer;
    fn_boot_resolve_cfg f1 = &nv_updater_boot_resolve_from_config;
    fn_boot_digests f2 = &nv_updater_boot_expected_digests;
    fn_boot_mark f3 = &nv_updater_boot_mark_healthy;
    fn_boot_rb f4 = &nv_updater_boot_rollback;
    fn_set_dir f5 = &nv_updater_set_default_data_dir;
    fn_set_cfg f6 = &nv_updater_set_embedded_config_json;
    fn_get_str f7 = &nv_updater_get_app_store_id;
    fn_get_str f8 = &nv_updater_get_msix_appinstaller_uri;
    fn_boot_resolve_slot f9 = &nv_updater_boot_resolve_slot;
    fn_boot_resolve_slot_tok f10 = &nv_updater_boot_resolve_slot_token;
    fn_mark_healthy f11 = &nv_updater_mark_healthy;
    fn_mark_healthy_tok f12 = &nv_updater_mark_healthy_token;
    fn_active_tag f13 = &nv_updater_active_ota_release_tag;
    fn_act_assets f14 = &nv_updater_activate_boot_assets;
    fn_reg_bridge_plain f15 = &nv_updater_register_platform_bridge;
    fn_reg_bridge f16 = &nv_updater_register_platform_bridge_with_destructor;
    fn_unreg_gen f17 = &nv_updater_unregister_platform_bridge_gen;
    fn_unreg_all f18 = &nv_updater_unregister_platform_bridge;
    fn_detect_origin f19 = &nv_updater_detect_install_origin;
    fn_store_probe f20 = &nv_updater_check_store_update;
    fn_store_probe_ex f20b = &nv_updater_check_store_update_ex;
    fn_store_probe f20c = &nv_updater_invalidate_store_cache;
    fn_reg_inv f20d = &nv_updater_register_store_cache_invalidator;
    fn_store_probe f21 = &nv_updater_present_store_sheet;
    fn_verify_sig f22 = &nv_updater_verify_os_signature;
    fn_report_prog f23 = &nv_updater_report_platform_progress;
    fn_report_comp f24 = &nv_updater_report_platform_completion;

    return (f_ctx == 0) + (f_cb1 == 0) + (f_cb2 == 0) + (f_cb3 == 0)
        + (f0 != 0) + (f0ex != 0) + (f0r != 0) + (f0a != 0) + (f0b != 0) + (f0c != 0) + (f0d != 0)
        + (f0e != 0) + (f0f != 0)
        + (f1 != 0) + (f2 != 0) + (f3 != 0) + (f4 != 0) + (f5 != 0)
        + (f6 != 0) + (f7 != 0) + (f8 != 0) + (f9 != 0) + (f10 != 0)
        + (f11 != 0) + (f12 != 0) + (f13 != 0) + (f14 != 0) + (f15 != 0)
        + (f16 != 0) + (f17 != 0) + (f18 != 0) + (f19 != 0) + (f20 != 0)
        + (f20b != 0) + (f20c != 0) + (f20d != 0) + (f21 != 0) + (f22 != 0)
        + (f23 != 0) + (f24 != 0);
}}
"#,
        ota_flag = NV_UPDATER_BOOT_FLAG_OTA_SLOT,
        rb_flag = NV_UPDATER_BOOT_FLAG_ROLLED_BACK,
        nb_clean = NV_UPDATER_NATIVE_BOOT_CLEAN,
        nb_await = NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH,
        nb_conf = NV_UPDATER_NATIVE_BOOT_CONFIRMED,
        nb_rb = NV_UPDATER_NATIVE_BOOT_ROLLED_BACK,
        nb_notrep = NV_UPDATER_NATIVE_BOOT_NOT_REPLACEMENT,
        nb_def = NV_UPDATER_NATIVE_BOOT_ROLLBACK_DEFERRED,
        pc_ok = NV_UPDATER_PLATFORM_COMPLETION_OK,
        pc_cancel = NV_UPDATER_PLATFORM_COMPLETION_CANCELLED,
        pc_fail = NV_UPDATER_PLATFORM_COMPLETION_FAILED,
    );
    std::fs::write(&fixture, c_src).expect("write C fixture");

    let include_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("cxx/include");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let out = std::process::Command::new(&cc)
        .args(["-std=c11", "-fsyntax-only", "-Wall", "-Wextra", "-Werror"])
        .arg("-I")
        .arg(&include_dir)
        .arg(&fixture)
        .output()
        .expect("invoke C11 compiler for policy.h conformance check");
    assert!(
        out.status.success(),
        "C11 policy.h conformance fixture failed to compile:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn p1_3_and_p1_4_force_cache_invalidation_and_platform_terminal_completion() {
    let _guard = BRIDGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unregister_platform_bridge();

    let invalidated = Arc::new(AtomicUsize::new(0));
    let inv_clone = Arc::clone(&invalidated);
    struct ForceBridge {
        invalidated: Arc<AtomicUsize>,
    }
    impl PlatformBridgeHandler for ForceBridge {
        fn check_store_update(&self) -> Result<bool, UpdaterError> {
            Ok(self.invalidated.load(Ordering::Acquire) > 0)
        }
        fn invalidate_store_cache(&self) {
            self.invalidated.fetch_add(1, Ordering::AcqRel);
        }
    }
    let _reg = register_owned_platform_bridge(Arc::new(ForceBridge {
        invalidated: inv_clone,
    }));
    assert_eq!(nv_updater_check_store_update_ex(0), 0);
    assert_eq!(invalidated.load(Ordering::Acquire), 0);
    assert_eq!(nv_updater_check_store_update_ex(1), 1);
    assert_eq!(invalidated.load(Ordering::Acquire), 1);

    let id = b"ms-store";
    let err = b"store install failed";
    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    let rc_fail = unsafe {
        nv_updater_report_platform_completion(
            id.as_ptr(),
            id.len(),
            NV_UPDATER_PLATFORM_COMPLETION_FAILED,
            err.as_ptr(),
            err.len(),
        )
    };
    assert_eq!(rc_fail, NvModStatus::Ok as i32);
    let rec = last_platform_completion().expect("completion record");
    assert_eq!(rec.update_id, "ms-store");
    assert_eq!(rec.phase, UpdatePhase::Failed);
    assert_eq!(rec.error_message.as_deref(), Some("store install failed"));

    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    let rc_cancel = unsafe {
        nv_updater_report_platform_completion(
            id.as_ptr(),
            id.len(),
            NV_UPDATER_PLATFORM_COMPLETION_CANCELLED,
            core::ptr::null(),
            0,
        )
    };
    assert_eq!(rc_cancel, NvModStatus::Ok as i32);
    let rec_c = last_platform_completion().expect("cancel record");
    assert_eq!(rec_c.phase, UpdatePhase::Idle);
    assert_eq!(rec_c.status, NV_UPDATER_PLATFORM_COMPLETION_CANCELLED);

    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    let rc_ok = unsafe {
        nv_updater_report_platform_completion(
            id.as_ptr(),
            id.len(),
            NV_UPDATER_PLATFORM_COMPLETION_OK,
            core::ptr::null(),
            0,
        )
    };
    assert_eq!(rc_ok, NvModStatus::Ok as i32);
    let rec_ok = last_platform_completion().expect("ok record");
    assert_eq!(rec_ok.phase, UpdatePhase::Idle);
    assert_eq!(rec_ok.error_message, None);
}
