//! End-to-end C ABI lifecycle tests for `nv_companion_*` working alongside `nv_runtime_get_interface`.

mod common;

use nativeview_abi::{
    NvRuntimeConfig, NvRuntimeStatus, NvStrSlice, NV_RUNTIME_ABI_VERSION,
};
use nativeview_companion::c_api::{
    nv_companion_attach_dev_sheet, nv_companion_attach_primary, nv_companion_create,
    nv_companion_destroy, nv_companion_go_home, nv_companion_is_guest_active,
    nv_companion_last_error, nv_companion_open_url, nv_companion_poll, nv_companion_reload,
};
use nv_runtime::nv_runtime_get_interface;

use common::{build_test_guest_wasm, LocalManifestServer};

fn read_last_error() -> String {
    let mut buf = [0u8; 512];
    // SAFETY: `buf` is writable for `buf.len()` bytes.
    let len = unsafe { nv_companion_last_error(buf.as_mut_ptr(), buf.len()) };
    let used = len.min(buf.len().saturating_sub(1));
    String::from_utf8_lossy(&buf[..used]).into_owned()
}

#[test]
fn c_api_full_lifecycle_open_reload_go_home_and_safe_teardown() {
    let api_ptr = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    assert!(!api_ptr.is_null());
    // SAFETY: `nv_runtime_get_interface` returns a valid static `NvRuntimeApi` table.
    let api = unsafe { &*api_ptr };

    let cfg_primary = NvRuntimeConfig {
        surface_id: 1,
        width: 480.0,
        height: 840.0,
        scale_factor: 2.0,
        flags: 0,
        _reserved: 0,
    };
    let cfg_sheet = NvRuntimeConfig {
        surface_id: 2,
        width: 420.0,
        height: 640.0,
        scale_factor: 2.0,
        flags: 0,
        _reserved: 0,
    };

    // SAFETY: Valid config pointers passed to `NvRuntimeApi::create`.
    let primary = unsafe { (api.create)(&cfg_primary) };
    // SAFETY: Valid config pointers passed to `NvRuntimeApi::create`.
    let dev_sheet = unsafe { (api.create)(&cfg_sheet) };
    assert!(!primary.is_null());
    assert!(!dev_sheet.is_null());

    let dir = tempfile::tempdir().expect("tempdir");
    let root_str = dir.path().to_str().expect("utf8 tempdir");

    // SAFETY: Valid UTF-8 slice and allow_local_dev = 1.
    let companion = unsafe { nv_companion_create(NvStrSlice::from_str(root_str), 1) };
    assert!(!companion.is_null());

    // SAFETY: Valid live handles on the owner thread.
    unsafe {
        assert_eq!(
            nv_companion_attach_primary(companion, primary),
            NvRuntimeStatus::Ok.as_i32()
        );
        // Rejecting the primary surface as dev sheet preserves RuntimeError::InvalidArg status.
        assert_eq!(
            nv_companion_attach_dev_sheet(companion, primary),
            NvRuntimeStatus::InvalidArg.as_i32()
        );
        assert_eq!(
            nv_companion_attach_dev_sheet(companion, dev_sheet),
            NvRuntimeStatus::Ok.as_i32()
        );
        assert_eq!(nv_companion_is_guest_active(companion), 0);

        // Reload before opening anything fails cleanly with NotFound + populated last_error.
        assert_eq!(
            nv_companion_reload(companion),
            NvRuntimeStatus::NotFound.as_i32()
        );
        assert!(!read_last_error().is_empty());

        // Open a real guest via local loopback manifest server.
        let wasm = build_test_guest_wasm("c_api guest online", false);
        let server = LocalManifestServer::spawn("C ABI Guest", wasm);
        let target = format!("{}/hello", server.base_url);
        assert_eq!(
            nv_companion_open_url(companion, NvStrSlice::from_str(&target)),
            NvRuntimeStatus::Ok.as_i32()
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while nv_companion_is_guest_active(companion) == 0 && std::time::Instant::now() < deadline {
            assert!(nv_companion_poll(companion) >= 0);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(nv_companion_is_guest_active(companion), 1);

        // Tick both surfaces through `NvRuntimeApi::tick`.
        let mut changed: u32 = 0;
        assert_eq!(
            (api.tick)(primary, 1.0 / 60.0, &mut changed),
            NvRuntimeStatus::Ok.as_i32()
        );
        assert_eq!(
            (api.tick)(dev_sheet, 1.0 / 60.0, &mut changed),
            NvRuntimeStatus::Ok.as_i32()
        );

        // Reload, poll, and return home.
        assert_eq!(nv_companion_reload(companion), NvRuntimeStatus::Ok.as_i32());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while nv_companion_is_guest_active(companion) == 0 && std::time::Instant::now() < deadline {
            assert!(nv_companion_poll(companion) >= 0);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(nv_companion_is_guest_active(companion), 1);
        assert_eq!(nv_companion_poll(companion), 0);
        assert_eq!(nv_companion_go_home(companion), NvRuntimeStatus::Ok.as_i32());
        assert_eq!(nv_companion_is_guest_active(companion), 0);

        // Destroy SurfaceRuntimes BEFORE nv_companion_destroy to verify weak-ref UAF safety!
        (api.destroy)(dev_sheet);
        (api.destroy)(primary);

        // Subsequent calls fail cleanly without UAF.
        assert_eq!(
            nv_companion_go_home(companion),
            NvRuntimeStatus::InvalidArg.as_i32()
        );
        nv_companion_destroy(companion);
    }
}

#[test]
fn c_api_rejects_null_handles_safely() {
    // SAFETY: Null pointers are explicitly handled by every `nv_companion_*` entry point.
    unsafe {
        assert_eq!(nv_companion_is_guest_active(std::ptr::null()), 0);
        assert_eq!(
            nv_companion_attach_primary(std::ptr::null_mut(), std::ptr::null_mut()),
            NvRuntimeStatus::InvalidArg.as_i32()
        );
        assert_eq!(
            nv_companion_attach_dev_sheet(std::ptr::null_mut(), std::ptr::null_mut()),
            NvRuntimeStatus::InvalidArg.as_i32()
        );
        assert_eq!(
            nv_companion_open_url(std::ptr::null_mut(), NvStrSlice::from_str("nv://home")),
            NvRuntimeStatus::InvalidArg.as_i32()
        );
        assert_eq!(
            nv_companion_go_home(std::ptr::null_mut()),
            NvRuntimeStatus::InvalidArg.as_i32()
        );
        assert_eq!(
            nv_companion_reload(std::ptr::null_mut()),
            NvRuntimeStatus::InvalidArg.as_i32()
        );
        assert_eq!(
            nv_companion_poll(std::ptr::null_mut()),
            NvRuntimeStatus::InvalidArg.as_i32()
        );
        nv_companion_destroy(std::ptr::null_mut());
    }
}
