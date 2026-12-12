//! Integration & mock-JNI tests for `nativeview-companion-android`:
//! - Companion JNI lifecycle (`nativeCreate`, `nativeDestroy`, `nativeAttachPrimary`,
//!   `nativeAttachDevSheet`, `nativeOpenUrl`, `nativeGoHome`, `nativeReload`,
//!   `nativeIsGuestActive`, `nativePoll`, `nativeLastError`)
//! - UTF-16 <-> UTF-8 edge cases (ASCII, astral emoji, lone surrogates -> U+FFFD, null strings)
//! - Pure-Rust `rqrr` QR decode JNI entrypoint (`nativeDecodeQrLumaWire`) using a real QR image
//! - Direct-FFI `http` (`0x0023`) registration, ref-counting, wire bridge dispatch, and teardown
//! - `nv_runtime_get_interface` + `nv_companion_*` unified symbol re-exports.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::Mutex;

use nativeview_abi::{
    DirectHostRegistry, DirectOpsHeader, DirectWireBridgeRegistry, InterfaceId, NvModStatus,
    NvRuntimeConfig, NvRuntimeStatus, NV_RUNTIME_ABI_VERSION,
};
use nativeview_camera::BarcodeFormat;
use nativeview_http::{NV_MOD_HTTP_SCHEMA_HASH, NV_MOD_HTTP_SERVICE_ID};
use nv_companion_android::bridge::{
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeAttachDevSheet,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeAttachPrimary,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeCreate,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeDestroy,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeGoHome,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeIsGuestActive,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeLastError,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeOpenUrl,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativePoll,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeRegisterHttpHost,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeReload,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeUnregisterHttpHost,
};
use nv_companion_android::jni_sys::{
    decode_utf16_lossy, JArray, JBoolean, JByte, JByteArray, JChar, JLong, JSize, JString,
    JniEnvPtr, JniNativeInterface, JNI_FALSE, JNI_TRUE,
};
use nv_companion_android::nv_runtime_get_interface;
use nv_companion_android::qr_jni::Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaWire;
use qrcodegen::{QrCode, QrCodeEcc};

#[derive(Default)]
struct FakeJvmState {
    next_id: usize,
    strings: HashMap<usize, Vec<u16>>,
    byte_arrays: HashMap<usize, Vec<u8>>,
    pending_exception: bool,
}

static FAKE_JVM: Mutex<Option<FakeJvmState>> = Mutex::new(None);

fn with_jvm<R>(f: impl FnOnce(&mut FakeJvmState) -> R) -> R {
    let mut guard = FAKE_JVM.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(FakeJvmState::default);
    f(state)
}

unsafe extern "system" fn mock_exception_clear(_env: JniEnvPtr) {
    with_jvm(|s| s.pending_exception = false);
}

unsafe extern "system" fn mock_exception_check(_env: JniEnvPtr) -> JBoolean {
    with_jvm(|s| if s.pending_exception { JNI_TRUE } else { JNI_FALSE })
}

unsafe extern "system" fn mock_new_string(
    _env: JniEnvPtr,
    unicode: *const JChar,
    len: JSize,
) -> JString {
    if len < 0 {
        return core::ptr::null_mut();
    }
    let units = if len == 0 || unicode.is_null() {
        Vec::new()
    } else {
        // SAFETY: Caller guarantees `unicode` holds `len` UTF-16 code units.
        unsafe { core::slice::from_raw_parts(unicode, len as usize) }.to_vec()
    };
    with_jvm(|s| {
        s.next_id += 1;
        let id = s.next_id;
        s.strings.insert(id, units);
        id as JString
    })
}

unsafe extern "system" fn mock_get_string_length(_env: JniEnvPtr, jstr: JString) -> JSize {
    let id = jstr as usize;
    with_jvm(|s| s.strings.get(&id).map_or(0, |v| v.len() as JSize))
}

unsafe extern "system" fn mock_get_string_region(
    _env: JniEnvPtr,
    jstr: JString,
    start: JSize,
    len: JSize,
    buf: *mut JChar,
) {
    let id = jstr as usize;
    let units = with_jvm(|s| s.strings.get(&id).cloned().unwrap_or_default());
    if start < 0 || len < 0 || (start as usize + len as usize) > units.len() || buf.is_null() {
        with_jvm(|s| s.pending_exception = true);
        return;
    }
    let src = &units[start as usize..(start as usize + len as usize)];
    // SAFETY: Caller passes writable `buf` of length `len`.
    unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), buf, len as usize) };
}

unsafe extern "system" fn mock_get_array_length(_env: JniEnvPtr, arr: JArray) -> JSize {
    let id = arr as usize;
    with_jvm(|s| s.byte_arrays.get(&id).map_or(0, |v| v.len() as JSize))
}

unsafe extern "system" fn mock_new_byte_array(_env: JniEnvPtr, len: JSize) -> JByteArray {
    if len < 0 {
        return core::ptr::null_mut();
    }
    with_jvm(|s| {
        s.next_id += 1;
        let id = s.next_id;
        s.byte_arrays.insert(id, vec![0u8; len as usize]);
        id as JByteArray
    })
}

unsafe extern "system" fn mock_get_byte_array_region(
    _env: JniEnvPtr,
    arr: JByteArray,
    start: JSize,
    len: JSize,
    buf: *mut JByte,
) {
    let id = arr as usize;
    let bytes = with_jvm(|s| s.byte_arrays.get(&id).cloned().unwrap_or_default());
    if start < 0 || len < 0 || (start as usize + len as usize) > bytes.len() || buf.is_null() {
        with_jvm(|s| s.pending_exception = true);
        return;
    }
    let src = &bytes[start as usize..(start as usize + len as usize)];
    // SAFETY: Caller passes writable `buf` of length `len`.
    unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), buf.cast::<u8>(), len as usize) };
}

unsafe extern "system" fn mock_set_byte_array_region(
    _env: JniEnvPtr,
    arr: JByteArray,
    start: JSize,
    len: JSize,
    buf: *const JByte,
) {
    let id = arr as usize;
    if start < 0 || len < 0 || buf.is_null() {
        with_jvm(|s| s.pending_exception = true);
        return;
    }
    // SAFETY: Caller passes readable `buf` of length `len`.
    let src = unsafe { core::slice::from_raw_parts(buf.cast::<u8>(), len as usize) };
    with_jvm(|s| {
        let Some(dst) = s.byte_arrays.get_mut(&id) else {
            s.pending_exception = true;
            return;
        };
        let end = start as usize + len as usize;
        if end > dst.len() {
            s.pending_exception = true;
            return;
        }
        dst[start as usize..end].copy_from_slice(src);
    });
}

fn make_mock_vtable() -> JniNativeInterface {
    JniNativeInterface {
        _pad0: [core::ptr::null(); 17],
        exception_clear: Some(mock_exception_clear),
        _pad1: [core::ptr::null(); 145],
        new_string: Some(mock_new_string),
        get_string_length: Some(mock_get_string_length),
        _pad2: [core::ptr::null(); 6],
        get_array_length: Some(mock_get_array_length),
        _pad3: [core::ptr::null(); 4],
        new_byte_array: Some(mock_new_byte_array),
        _pad4: [core::ptr::null(); 23],
        get_byte_array_region: Some(mock_get_byte_array_region),
        _pad5: [core::ptr::null(); 7],
        set_byte_array_region: Some(mock_set_byte_array_region),
        _pad6: [core::ptr::null(); 11],
        get_string_region: Some(mock_get_string_region),
        _pad7: [core::ptr::null(); 7],
        exception_check: Some(mock_exception_check),
    }
}

fn alloc_jstring(s: &str) -> JString {
    let units: Vec<u16> = s.encode_utf16().collect();
    with_jvm(|st| {
        st.next_id += 1;
        let id = st.next_id;
        st.strings.insert(id, units);
        id as JString
    })
}

fn read_mock_jstring(jstr: JString) -> String {
    let id = jstr as usize;
    let units = with_jvm(|st| st.strings.get(&id).cloned().unwrap_or_default());
    decode_utf16_lossy(&units)
}

fn alloc_jbyte_array(bytes: &[u8]) -> JByteArray {
    with_jvm(|st| {
        st.next_id += 1;
        let id = st.next_id;
        st.byte_arrays.insert(id, bytes.to_vec());
        id as JByteArray
    })
}

fn read_mock_jbyte_array(arr: JByteArray) -> Vec<u8> {
    let id = arr as usize;
    with_jvm(|st| st.byte_arrays.get(&id).cloned().unwrap_or_default())
}

#[test]
fn utf16_lossy_handles_astral_and_lone_surrogates() {
    let units: Vec<u16> = "hi 🚀!".encode_utf16().collect();
    assert_eq!(decode_utf16_lossy(&units), "hi 🚀!");
    let broken = [b'A' as u16, 0xD800, b'B' as u16, 0xDC00];
    assert_eq!(decode_utf16_lossy(&broken), "A\u{FFFD}B\u{FFFD}");
}

#[test]
fn companion_jni_lifecycle_attach_primary_dev_sheet_and_navigation() {
    let vtable = make_mock_vtable();
    let mut vt_ptr: *const JniNativeInterface = &vtable;
    let env: JniEnvPtr = &mut vt_ptr;
    let cls: *mut c_void = core::ptr::null_mut();

    let api_ptr = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    assert!(!api_ptr.is_null());
    // SAFETY: `api_ptr` is the static `NvRuntimeApi` table returned by `nv_runtime_get_interface`.
    let api = unsafe { &*api_ptr };

    let primary_cfg = NvRuntimeConfig {
        surface_id: 1,
        width: 412.0,
        height: 915.0,
        scale_factor: 2.0,
        flags: 0,
        _reserved: 0,
    };
    let sheet_cfg = NvRuntimeConfig {
        surface_id: 2,
        width: 412.0,
        height: 480.0,
        scale_factor: 2.0,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: Valid config pointers passed to `NvRuntimeApi::create`.
    let primary_rt = unsafe { (api.create)(&primary_cfg) };
    // SAFETY: Valid config pointers passed to `NvRuntimeApi::create`.
    let sheet_rt = unsafe { (api.create)(&sheet_cfg) };
    assert!(!primary_rt.is_null());
    assert!(!sheet_rt.is_null());

    // SAFETY: Mock `JNIEnv` implements the exact JNI vtable slots invoked by `bridge.rs`.
    let handle = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeCreate(
            env,
            cls,
            core::ptr::null_mut(),
            JNI_TRUE,
        )
    };
    assert_ne!(handle, 0);

    // SAFETY: Live Companion handle and live primary `NvRuntimeHandle`.
    let st_primary = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeAttachPrimary(
            env,
            cls,
            handle,
            primary_rt as usize as JLong,
        )
    };
    assert_eq!(st_primary, NvRuntimeStatus::Ok.as_i32());

    // SAFETY: Live Companion handle and live secondary Dev Sheet `NvRuntimeHandle`.
    let st_sheet = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeAttachDevSheet(
            env,
            cls,
            handle,
            sheet_rt as usize as JLong,
        )
    };
    assert_eq!(st_sheet, NvRuntimeStatus::Ok.as_i32());

    // Initially on Launcher (`isGuestActive == false`).
    // SAFETY: Live handle.
    let active = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeIsGuestActive(env, cls, handle)
    };
    assert_eq!(active, JNI_FALSE);

    // `nv://home` succeeds cleanly.
    let home_jstr = alloc_jstring("nv://home");
    // SAFETY: Live handle and mock `jstring`.
    let st_home_url = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeOpenUrl(
            env, cls, handle, home_jstr,
        )
    };
    assert_eq!(st_home_url, NvRuntimeStatus::Ok.as_i32());

    // Invalid URL fails with `InvalidArg` and populates `nativeLastError()`.
    let bad_jstr = alloc_jstring("ftp://evil.example/app");
    // SAFETY: Live handle and mock `jstring`.
    let st_bad = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeOpenUrl(
            env, cls, handle, bad_jstr,
        )
    };
    assert_eq!(st_bad, NvRuntimeStatus::InvalidArg.as_i32());
    // SAFETY: Mock `JNIEnv` is valid.
    let err_jstr =
        unsafe { Java_io_github_nativeview_companion_NvCompanionBridge_nativeLastError(env, cls) };
    assert!(!err_jstr.is_null());
    let first_err = read_mock_jstring(err_jstr);
    assert!(!first_err.is_empty());

    // Null URL fails with `InvalidArg` and updates `LAST_COMPANION_ERROR` (never leaves stale error).
    // SAFETY: Live handle and null `jstring`.
    let st_null = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeOpenUrl(
            env,
            cls,
            handle,
            core::ptr::null_mut(),
        )
    };
    assert_eq!(st_null, NvRuntimeStatus::InvalidArg.as_i32());
    // SAFETY: Mock `JNIEnv` is valid.
    let null_err_jstr =
        unsafe { Java_io_github_nativeview_companion_NvCompanionBridge_nativeLastError(env, cls) };
    assert!(!null_err_jstr.is_null());
    let null_err = read_mock_jstring(null_err_jstr);
    assert_eq!(null_err, "url is null");
    assert_ne!(null_err, first_err);

    // Reload with nothing active returns `NotFound`.
    // SAFETY: Live handle.
    let st_reload = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeReload(env, cls, handle)
    };
    assert_eq!(st_reload, NvRuntimeStatus::NotFound.as_i32());

    // Go home and poll succeed cleanly.
    // SAFETY: Live handle.
    let st_go_home = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeGoHome(env, cls, handle)
    };
    assert_eq!(st_go_home, NvRuntimeStatus::Ok.as_i32());
    // SAFETY: Live handle.
    let polled = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativePoll(env, cls, handle)
    };
    assert_eq!(polled, 0);

    // Detach Dev Sheet (`runtimeHandle == 0`).
    // SAFETY: Live handle; `0` explicitly detaches Dev Sheet.
    let st_detach = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeAttachDevSheet(
            env, cls, handle, 0,
        )
    };
    assert_eq!(st_detach, NvRuntimeStatus::Ok.as_i32());

    // Destroy Companion handle, then destroy runtimes cleanly.
    // SAFETY: Live handles created above.
    unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeDestroy(env, cls, handle);
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeDestroy(env, cls, 0);
        (api.destroy)(sheet_rt);
        (api.destroy)(primary_rt);
    }
}

#[test]
fn qr_jni_decodes_real_qr_code_from_luma_plane() {
    let vtable = make_mock_vtable();
    let mut vt_ptr: *const JniNativeInterface = &vtable;
    let env: JniEnvPtr = &mut vt_ptr;
    let cls: *mut c_void = core::ptr::null_mut();

    let payload = "nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs%2Fmodules%2Fcamera";
    let qr = QrCode::encode_text(payload, QrCodeEcc::Medium).expect("encode QR");
    let scale = 6usize;
    let border = 4usize;
    let side = (qr.size() as usize + 2 * border) * scale;
    let row_stride = side + 8; // non-tight stride tests stride handling too
    let mut luma = vec![255u8; side * row_stride];
    for y in 0..qr.size() {
        for x in 0..qr.size() {
            if qr.get_module(x, y) {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let py = (y as usize + border) * scale + dy;
                        let px = (x as usize + border) * scale + dx;
                        luma[py * row_stride + px] = 0;
                    }
                }
            }
        }
    }

    let jbytes = alloc_jbyte_array(&luma);
    // SAFETY: Mock `JNIEnv` and `jbyteArray` are valid.
    let wire_arr = unsafe {
        Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaWire(
            env,
            cls,
            7,
            jbytes,
            side as i32,
            side as i32,
            row_stride as i32,
        )
    };
    assert!(!wire_arr.is_null(), "expected decoded QR wire bytes");
    let wire = read_mock_jbyte_array(wire_arr);
    let mut reader = nativeview_abi::codec::ByteReader::new(&wire);
    let decoded: Vec<nativeview_camera::BarcodeDetected> =
        nativeview_abi::codec::NvDecode::decode(&mut reader).expect("decode wire vec");
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].session_id, 7);
    assert_eq!(decoded[0].format, BarcodeFormat::Qr);
    assert_eq!(decoded[0].value, payload);

    // Invalid dimensions return null safely.
    // SAFETY: Mock `JNIEnv` is valid.
    let bad = unsafe {
        Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaWire(
            env, cls, 7, jbytes, 0, 10, 10,
        )
    };
    assert!(bad.is_null());
}

#[test]
fn http_host_registration_is_refcounted_and_populates_registries() {
    let vtable = make_mock_vtable();
    let mut vt_ptr: *const JniNativeInterface = &vtable;
    let env: JniEnvPtr = &mut vt_ptr;
    let cls: *mut c_void = core::ptr::null_mut();

    // SAFETY: Valid JNI call.
    let reg1 = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeRegisterHttpHost(
            env, cls, JNI_FALSE,
        )
    };
    assert_eq!(reg1, NvModStatus::Ok.as_i32());
    // Second registration increments refcount cleanly.
    // SAFETY: Valid JNI call.
    let reg2 = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeRegisterHttpHost(
            env, cls, JNI_FALSE,
        )
    };
    assert_eq!(reg2, NvModStatus::Ok.as_i32());

    let iface = InterfaceId(NV_MOD_HTTP_SERVICE_ID.0);
    let min_ops_size = core::mem::size_of::<DirectOpsHeader>();
    assert!(
        DirectHostRegistry::global()
            .acquire_raw(iface, NV_MOD_HTTP_SCHEMA_HASH, min_ops_size)
            .is_some(),
        "HTTP host ops must be registered in DirectHostRegistry"
    );
    assert!(
        DirectWireBridgeRegistry::global()
            .get(iface, NV_MOD_HTTP_SCHEMA_HASH)
            .is_some(),
        "HTTP wire bridge must be registered in DirectWireBridgeRegistry"
    );

    // First unregister decrements refcount; host remains registered.
    // SAFETY: Valid JNI call.
    let unreg1 = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeUnregisterHttpHost(env, cls)
    };
    assert_eq!(unreg1, NvModStatus::Ok.as_i32());
    assert!(DirectHostRegistry::global()
        .acquire_raw(iface, NV_MOD_HTTP_SCHEMA_HASH, min_ops_size)
        .is_some());

    // Final unregister removes ops cleanly.
    // SAFETY: Valid JNI call.
    let unreg2 = unsafe {
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeUnregisterHttpHost(env, cls)
    };
    assert_eq!(unreg2, NvModStatus::Ok.as_i32());
    assert!(DirectHostRegistry::global()
        .acquire_raw(iface, NV_MOD_HTTP_SCHEMA_HASH, min_ops_size)
        .is_none());
}
