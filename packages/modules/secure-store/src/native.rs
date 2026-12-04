//! Native OS secure credential backends delegating to canonical per-OS C-ABI cores:
//! - Apple (macOS/iOS Keychain): `apple/Sources/NativeViewSecureStoreAppleCore/nv_secure_store_apple_core.m`
//! - Windows (Credential Manager): `windows/nv_secure_store_win_core.c`
//! - Linux (Freedesktop Secret Service via GIO GDBus): `linux/nv_secure_store_linux_core.c`
//! - Other targets / headless Linux without GIO: honest [`ServiceError::Unsupported`].

use nativeview_host_services::ServiceError;

use crate::{validate_key, SecureStoreBackend};

/// Native OS [`SecureStoreBackend`] (Apple Keychain, Win32 CredMan, Linux Secret Service).
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeSecureStore;

impl NativeSecureStore {
    pub const fn new() -> Self {
        Self
    }
}

impl SecureStoreBackend for NativeSecureStore {
    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, ServiceError> {
        validate_key(service, account)?;
        platform::get(service, account)
    }

    fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), ServiceError> {
        validate_key(service, account)?;
        platform::set(service, account, secret)
    }

    fn delete(&self, service: &str, account: &str) -> Result<bool, ServiceError> {
        validate_key(service, account)?;
        platform::delete(service, account)
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    all(target_os = "linux", nv_linux_gio)
))]
mod c_core_helpers {
    use core::ffi::c_void;

    use nativeview_abi::NvModStatus;
    use nativeview_host_services::ServiceError;

    pub const STATUS_OK: i32 = 0;
    pub const STATUS_OK_NONE: i32 = 1;

    const _: () = {
        assert!(STATUS_OK == NvModStatus::Ok.as_i32());
        assert!(STATUS_OK_NONE == NvModStatus::OkNone.as_i32());
    };

    pub type BytesCb = unsafe extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);

    pub unsafe extern "C" fn collect_secret_cb(ctx: *mut c_void, ptr: *const u8, len: usize) {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` points to a local `Option<Vec<u8>>` owned by `platform::get`.
        let out = unsafe { &mut *(ctx as *mut Option<Vec<u8>>) };
        if len == 0 || ptr.is_null() {
            *out = Some(Vec::new());
        } else {
            // SAFETY: Core guarantees `(ptr, len)` is valid for the duration of the callback.
            let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
            *out = Some(slice.to_vec());
        }
    }

    pub fn map_core_status(rc: i32, op: &str, detail_code: i64) -> ServiceError {
        if rc == NvModStatus::Unsupported.as_i32() {
            return ServiceError::Unsupported;
        }
        if rc == NvModStatus::PermissionDenied.as_i32() {
            return ServiceError::PermissionDenied;
        }
        if rc == NvModStatus::InvalidArg.as_i32() {
            return ServiceError::InvalidArg(format!("{op}: invalid secure store argument"));
        }
        if rc == NvModStatus::NotFound.as_i32() {
            return ServiceError::NotFound;
        }
        if rc == NvModStatus::Cancelled.as_i32() {
            return ServiceError::Cancelled;
        }
        if detail_code != 0 {
            ServiceError::IoError(format!("{op} failed (status {rc}, os {detail_code})"))
        } else {
            ServiceError::IoError(format!("{op} failed (status {rc})"))
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod platform {
    use core::ffi::c_void;

    use nativeview_host_services::ServiceError;

    use super::c_core_helpers::{
        collect_secret_cb, map_core_status, BytesCb, STATUS_OK, STATUS_OK_NONE,
    };

    unsafe extern "C" {
        fn nv_secure_store_apple_rs_get(
            service: *const u8,
            service_len: usize,
            account: *const u8,
            account_len: usize,
            on_bytes: BytesCb,
            ctx: *mut c_void,
            out_os_status: *mut i32,
        ) -> i32;
        fn nv_secure_store_apple_rs_set(
            service: *const u8,
            service_len: usize,
            account: *const u8,
            account_len: usize,
            secret: *const u8,
            secret_len: usize,
            out_os_status: *mut i32,
        ) -> i32;
        fn nv_secure_store_apple_rs_delete(
            service: *const u8,
            service_len: usize,
            account: *const u8,
            account_len: usize,
            out_deleted: *mut u8,
            out_os_status: *mut i32,
        ) -> i32;
    }

    pub fn get(service: &str, account: &str) -> Result<Option<Vec<u8>>, ServiceError> {
        let mut out: Option<Vec<u8>> = None;
        let mut os_status: i32 = 0;
        // SAFETY: All slices and stack locals stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_secure_store_apple_rs_get(
                service.as_ptr(),
                service.len(),
                account.as_ptr(),
                account.len(),
                collect_secret_cb,
                (&raw mut out).cast::<c_void>(),
                &raw mut os_status,
            )
        };
        match rc {
            STATUS_OK => Ok(out),
            STATUS_OK_NONE => Ok(None),
            _ => Err(map_core_status(rc, "Apple Keychain get", i64::from(os_status))),
        }
    }

    pub fn set(service: &str, account: &str, secret: &[u8]) -> Result<(), ServiceError> {
        let mut os_status: i32 = 0;
        let sec_ptr = if secret.is_empty() {
            core::ptr::null()
        } else {
            secret.as_ptr()
        };
        // SAFETY: All slices and stack locals stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_secure_store_apple_rs_set(
                service.as_ptr(),
                service.len(),
                account.as_ptr(),
                account.len(),
                sec_ptr,
                secret.len(),
                &raw mut os_status,
            )
        };
        if rc == STATUS_OK {
            Ok(())
        } else {
            Err(map_core_status(rc, "Apple Keychain set", i64::from(os_status)))
        }
    }

    pub fn delete(service: &str, account: &str) -> Result<bool, ServiceError> {
        let mut deleted = 0u8;
        let mut os_status: i32 = 0;
        // SAFETY: All slices and stack locals stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_secure_store_apple_rs_delete(
                service.as_ptr(),
                service.len(),
                account.as_ptr(),
                account.len(),
                &raw mut deleted,
                &raw mut os_status,
            )
        };
        if rc == STATUS_OK {
            Ok(deleted != 0)
        } else {
            Err(map_core_status(rc, "Apple Keychain delete", i64::from(os_status)))
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use core::ffi::c_void;

    use nativeview_host_services::ServiceError;

    use super::c_core_helpers::{
        collect_secret_cb, map_core_status, BytesCb, STATUS_OK, STATUS_OK_NONE,
    };

    unsafe extern "C" {
        fn nv_secure_store_win_rs_get(
            service: *const u8,
            service_len: usize,
            account: *const u8,
            account_len: usize,
            on_bytes: BytesCb,
            ctx: *mut c_void,
            out_win_err: *mut u32,
        ) -> i32;
        fn nv_secure_store_win_rs_set(
            service: *const u8,
            service_len: usize,
            account: *const u8,
            account_len: usize,
            secret: *const u8,
            secret_len: usize,
            out_win_err: *mut u32,
        ) -> i32;
        fn nv_secure_store_win_rs_delete(
            service: *const u8,
            service_len: usize,
            account: *const u8,
            account_len: usize,
            out_deleted: *mut u8,
            out_win_err: *mut u32,
        ) -> i32;
    }

    pub fn get(service: &str, account: &str) -> Result<Option<Vec<u8>>, ServiceError> {
        let mut out: Option<Vec<u8>> = None;
        let mut win_err: u32 = 0;
        // SAFETY: All slices and stack locals stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_secure_store_win_rs_get(
                service.as_ptr(),
                service.len(),
                account.as_ptr(),
                account.len(),
                collect_secret_cb,
                (&raw mut out).cast::<c_void>(),
                &raw mut win_err,
            )
        };
        match rc {
            STATUS_OK => Ok(out),
            STATUS_OK_NONE => Ok(None),
            _ => Err(map_core_status(rc, "Win32 CredReadW", i64::from(win_err))),
        }
    }

    pub fn set(service: &str, account: &str, secret: &[u8]) -> Result<(), ServiceError> {
        let mut win_err: u32 = 0;
        let sec_ptr = if secret.is_empty() {
            core::ptr::null()
        } else {
            secret.as_ptr()
        };
        // SAFETY: All slices and stack locals stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_secure_store_win_rs_set(
                service.as_ptr(),
                service.len(),
                account.as_ptr(),
                account.len(),
                sec_ptr,
                secret.len(),
                &raw mut win_err,
            )
        };
        if rc == STATUS_OK {
            Ok(())
        } else {
            Err(map_core_status(rc, "Win32 CredWriteW", i64::from(win_err)))
        }
    }

    pub fn delete(service: &str, account: &str) -> Result<bool, ServiceError> {
        let mut deleted = 0u8;
        let mut win_err: u32 = 0;
        // SAFETY: All slices and stack locals stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_secure_store_win_rs_delete(
                service.as_ptr(),
                service.len(),
                account.as_ptr(),
                account.len(),
                &raw mut deleted,
                &raw mut win_err,
            )
        };
        if rc == STATUS_OK {
            Ok(deleted != 0)
        } else {
            Err(map_core_status(rc, "Win32 CredDeleteW", i64::from(win_err)))
        }
    }
}

#[cfg(all(target_os = "linux", nv_linux_gio))]
mod platform {
    use core::ffi::c_void;

    use nativeview_host_services::ServiceError;

    use super::c_core_helpers::{
        collect_secret_cb, map_core_status, BytesCb, STATUS_OK, STATUS_OK_NONE,
    };

    unsafe extern "C" {
        fn nv_secure_store_linux_rs_get(
            service: *const u8,
            service_len: usize,
            account: *const u8,
            account_len: usize,
            on_bytes: BytesCb,
            ctx: *mut c_void,
        ) -> i32;
        fn nv_secure_store_linux_rs_set(
            service: *const u8,
            service_len: usize,
            account: *const u8,
            account_len: usize,
            secret: *const u8,
            secret_len: usize,
        ) -> i32;
        fn nv_secure_store_linux_rs_delete(
            service: *const u8,
            service_len: usize,
            account: *const u8,
            account_len: usize,
            out_deleted: *mut u8,
        ) -> i32;
    }

    pub fn get(service: &str, account: &str) -> Result<Option<Vec<u8>>, ServiceError> {
        let mut out: Option<Vec<u8>> = None;
        // SAFETY: All slices and stack locals stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_secure_store_linux_rs_get(
                service.as_ptr(),
                service.len(),
                account.as_ptr(),
                account.len(),
                collect_secret_cb,
                (&raw mut out).cast::<c_void>(),
            )
        };
        match rc {
            STATUS_OK => Ok(out),
            STATUS_OK_NONE => Ok(None),
            _ => Err(map_core_status(rc, "Linux Secret Service get", 0)),
        }
    }

    pub fn set(service: &str, account: &str, secret: &[u8]) -> Result<(), ServiceError> {
        let sec_ptr = if secret.is_empty() {
            core::ptr::null()
        } else {
            secret.as_ptr()
        };
        // SAFETY: All slices stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_secure_store_linux_rs_set(
                service.as_ptr(),
                service.len(),
                account.as_ptr(),
                account.len(),
                sec_ptr,
                secret.len(),
            )
        };
        if rc == STATUS_OK {
            Ok(())
        } else {
            Err(map_core_status(rc, "Linux Secret Service set", 0))
        }
    }

    pub fn delete(service: &str, account: &str) -> Result<bool, ServiceError> {
        let mut deleted = 0u8;
        // SAFETY: All slices and stack local stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_secure_store_linux_rs_delete(
                service.as_ptr(),
                service.len(),
                account.as_ptr(),
                account.len(),
                &raw mut deleted,
            )
        };
        if rc == STATUS_OK {
            Ok(deleted != 0)
        } else {
            Err(map_core_status(rc, "Linux Secret Service delete", 0))
        }
    }
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    all(target_os = "linux", nv_linux_gio)
)))]
mod platform {
    use nativeview_host_services::ServiceError;

    pub fn get(_service: &str, _account: &str) -> Result<Option<Vec<u8>>, ServiceError> {
        Err(ServiceError::Unsupported)
    }

    pub fn set(_service: &str, _account: &str, _secret: &[u8]) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    pub fn delete(_service: &str, _account: &str) -> Result<bool, ServiceError> {
        Err(ServiceError::Unsupported)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod apple_core_tests {
    use crate::{NativeSecureStore, SecureStoreBackend};
    use nativeview_host_services::ServiceError;

    struct CleanupGuard {
        svc: String,
        acct: String,
    }

    impl Drop for CleanupGuard {
        fn drop(&mut self) {
            let _ = NativeSecureStore::new().delete(&self.svc, &self.acct);
        }
    }

    #[test]
    fn rust_apple_keychain_core_roundtrip_update_and_delete() {
        let store = NativeSecureStore::new();
        let svc = format!("io.github.nativeview.rs.secure_store.test.{}", std::process::id());
        let acct = "probe".to_string();
        let _cleanup = CleanupGuard {
            svc: svc.clone(),
            acct: acct.clone(),
        };

        let _ = store.delete(&svc, &acct);
        match store.set(&svc, &acct, &[0x00, 0xFF, 0x42, 0x13]) {
            Ok(()) => {
                assert_eq!(
                    store.get(&svc, &acct).unwrap().as_deref(),
                    Some(&[0x00, 0xFF, 0x42, 0x13][..])
                );
                store.set(&svc, &acct, b"updated-rs-secret").unwrap();
                assert_eq!(
                    store.get(&svc, &acct).unwrap().as_deref(),
                    Some(&b"updated-rs-secret"[..])
                );
                assert!(store.delete(&svc, &acct).unwrap());
                assert!(!store.delete(&svc, &acct).unwrap());
                assert_eq!(store.get(&svc, &acct).unwrap(), None);
            }
            Err(ServiceError::PermissionDenied | ServiceError::IoError(_)) => {
                // Headless locked CI keychains may refuse writes; key validation is tested elsewhere.
            }
            Err(other) => panic!("unexpected Keychain error: {other:?}"),
        }
    }
}
