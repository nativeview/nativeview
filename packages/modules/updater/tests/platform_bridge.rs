//! Integration tests for the C ABI platform bridge registration (`nv_updater_register_platform_bridge`),
//! `PlatformBridgeApplier`, Authenticode verification wiring, throttled platform progress reporting,
//! and `nv_updater_active_ota_release_tag` (`Frame0Cache` invalidation).

use core::ffi::c_void;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::time::Duration;

use nativeview_abi::NvModStatus;
use nativeview_updater::native::{
    OsSwapVerifier, PlatformBridgeApplier, SwapTargetKind, SwapVerifier, UpdatePlatformBridge,
    nv_updater_check_store_update, nv_updater_detect_install_origin,
    nv_updater_present_store_sheet, nv_updater_register_platform_bridge,
    nv_updater_report_platform_progress, nv_updater_unregister_platform_bridge,
    nv_updater_verify_os_signature,
};
use nativeview_updater::ota::OtaSlotManager;
use nativeview_updater::ota::boot_c_api::nv_updater_active_ota_release_tag;
use nativeview_updater::{
    ApplyMode, InstallOrigin, StagedPayload, UpdateKind, UpdatePhase, UpdaterRouter,
    sha256_hex_bytes,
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

    // P0-5 fail-closed: WindowsStagedDir MUST fail when no verifier bridge is registered.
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
    assert_eq!(
        unsafe { nv_updater_register_platform_bridge(&bridge) },
        NvModStatus::Ok as i32
    );
    assert_eq!(nv_updater_check_store_update(), 1);
    assert_eq!(CHECK_CALLS.load(Ordering::SeqCst), 1);

    let router = UpdaterRouter::builder()
        .with_origin(InstallOrigin::GooglePlay)
        .with_applier(Arc::new(PlatformBridgeApplier))
        .build();
    let staged = StagedPayload {
        update_id: "play-42".into(),
        kind: UpdateKind::StoreNative,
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

    // Authenticode / OS signature verification callback path across staged directory PE files.
    let path_str = fake_exe.to_string_lossy();
    assert_eq!(
        unsafe { nv_updater_verify_os_signature(path_str.as_ptr(), path_str.len()) },
        NvModStatus::Ok as i32
    );
    VERIFY_CALLS.store(0, Ordering::SeqCst);
    OsSwapVerifier
        .verify_bundle(&staged_dir, SwapTargetKind::WindowsStagedDir)
        .expect("trusted Windows staged dir passes");
    assert_eq!(
        VERIFY_CALLS.load(Ordering::SeqCst),
        2,
        "must verify both app.exe and bin/helper.dll"
    );

    // Reject empty / zero-PE staged directory.
    let empty_dir = tmp.path().join("empty_staged");
    std::fs::create_dir_all(&empty_dir).expect("mkdir empty");
    std::fs::write(empty_dir.join("readme.txt"), b"no pe here").expect("write txt");
    assert!(
        OsSwapVerifier
            .verify_bundle(&empty_dir, SwapTargetKind::WindowsStagedDir)
            .is_err(),
        "staged directory with zero .exe/.dll binaries must be rejected"
    );

    // Reject staged directory if any nested .dll fails Authenticode.
    REJECT_DLL_SUBSTR.store(true, Ordering::SeqCst);
    assert!(
        OsSwapVerifier
            .verify_bundle(&staged_dir, SwapTargetKind::WindowsStagedDir)
            .is_err(),
        "staged dir with untrusted .dll must be rejected"
    );
    REJECT_DLL_SUBSTR.store(false, Ordering::SeqCst);

    VERIFY_RESULT.store(-1, Ordering::SeqCst);
    assert_eq!(
        unsafe { nv_updater_verify_os_signature(path_str.as_ptr(), path_str.len()) },
        NvModStatus::PermissionDenied as i32
    );
    assert!(
        OsSwapVerifier
            .verify_bundle(&fake_exe, SwapTargetKind::WindowsStagedDir)
            .is_err(),
        "untrusted Windows signature must be rejected"
    );

    // Progress reporting (including update_id change & byte-offset reset) and origin detection.
    let uid = b"play-42";
    assert_eq!(
        unsafe { nv_updater_report_platform_progress(uid.as_ptr(), uid.len(), 65_536, 131_072, 1, 0) },
        NvModStatus::Ok as i32
    );
    let uid2 = b"play-43";
    assert_eq!(
        unsafe { nv_updater_report_platform_progress(uid2.as_ptr(), uid2.len(), 1024, 131_072, 1, 0) },
        NvModStatus::Ok as i32
    );
    assert_eq!(
        unsafe { nv_updater_report_platform_progress(uid2.as_ptr(), uid2.len(), 512, 131_072, 1, 0) },
        NvModStatus::Ok as i32
    );
    let _origin = nv_updater_detect_install_origin();

    nv_updater_unregister_platform_bridge();
}

#[test]
fn unregister_platform_bridge_waits_for_in_flight_callback() {
    let _guard = BRIDGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    static ENTERED: AtomicBool = AtomicBool::new(false);
    static RELEASE: AtomicBool = AtomicBool::new(false);
    static FINISHED: AtomicBool = AtomicBool::new(false);

    ENTERED.store(false, Ordering::SeqCst);
    RELEASE.store(false, Ordering::SeqCst);
    FINISHED.store(false, Ordering::SeqCst);

    unsafe extern "C" fn slow_check(_ctx: *mut c_void) -> i32 {
        ENTERED.store(true, Ordering::SeqCst);
        while !RELEASE.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        FINISHED.store(true, Ordering::SeqCst);
        1
    }

    let bridge = UpdatePlatformBridge {
        ctx: core::ptr::null_mut(),
        check_store_update: Some(slow_check),
        present_store_sheet: None,
        verify_os_signature: None,
    };
    assert_eq!(
        unsafe { nv_updater_register_platform_bridge(&bridge) },
        NvModStatus::Ok as i32
    );

    let caller = std::thread::spawn(nv_updater_check_store_update);
    while !ENTERED.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
    }

    let unreg_done = Arc::new(AtomicBool::new(false));
    let unreg_done_c = Arc::clone(&unreg_done);
    let unreg = std::thread::spawn(move || {
        nv_updater_unregister_platform_bridge();
        unreg_done_c.store(true, Ordering::SeqCst);
    });

    // Give unregister time to attempt acquiring the write lock; it must still be blocked.
    std::thread::sleep(Duration::from_millis(25));
    assert!(
        !unreg_done.load(Ordering::SeqCst),
        "unregister must block while a synchronous bridge callback is in flight"
    );

    RELEASE.store(true, Ordering::SeqCst);
    assert_eq!(caller.join().unwrap(), 1);
    unreg.join().unwrap();
    assert!(FINISHED.load(Ordering::SeqCst));
    assert!(unreg_done.load(Ordering::SeqCst));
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
