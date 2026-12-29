//! Apple iCloud / iTunes backup exclusion (`NSURLIsExcludedFromBackupKey` /
//! `kCFURLIsExcludedFromBackupKey`) and `Info.plist` (`NvStorageExcludeFromBackup`) lookup.

use std::path::Path;

use crate::StorageError;

/// `Info.plist` boolean key emitted by `nv build` when `exclude_from_backup = true`.
pub const APPLE_PLIST_KEY_STORAGE_EXCLUDE_FROM_BACKUP: &str = "NvStorageExcludeFromBackup";

#[cfg(target_vendor = "apple")]
mod apple {
    use std::ffi::{c_char, c_void};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    use crate::StorageError;

    type CFAllocatorRef = *const c_void;
    type CFBundleRef = *const c_void;
    type CFBooleanRef = *const c_void;
    type CFErrorRef = *const c_void;
    type CFIndex = isize;
    type CFStringEncoding = u32;
    type CFStringRef = *const c_void;
    type CFTypeID = usize;
    type CFTypeRef = *const c_void;
    type CFURLRef = *const c_void;
    type Boolean = u8;

    const K_CF_STRING_ENCODING_UTF8: CFStringEncoding = 0x0800_0100;
    const K_CF_NUMBER_SINT64_TYPE: CFIndex = 4;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFURLIsExcludedFromBackupKey: CFStringRef;
        static kCFBooleanTrue: CFBooleanRef;
        static kCFBooleanFalse: CFBooleanRef;

        fn CFURLCreateFromFileSystemRepresentation(
            allocator: CFAllocatorRef,
            buffer: *const u8,
            buf_len: CFIndex,
            is_directory: Boolean,
        ) -> CFURLRef;
        fn CFURLSetResourcePropertyForKey(
            url: CFURLRef,
            key: CFStringRef,
            property_value: CFTypeRef,
            error: *mut CFErrorRef,
        ) -> Boolean;
        fn CFURLCopyResourcePropertyForKey(
            url: CFURLRef,
            key: CFStringRef,
            property_value_type_ref_ptr: *mut CFTypeRef,
            error: *mut CFErrorRef,
        ) -> Boolean;
        fn CFBooleanGetTypeID() -> CFTypeID;
        fn CFBooleanGetValue(boolean: CFBooleanRef) -> Boolean;
        fn CFNumberGetTypeID() -> CFTypeID;
        fn CFNumberGetValue(number: CFTypeRef, the_type: CFIndex, value_ptr: *mut c_void) -> Boolean;
        fn CFStringGetTypeID() -> CFTypeID;
        fn CFStringCreateWithBytes(
            alloc: CFAllocatorRef,
            bytes: *const u8,
            num_bytes: CFIndex,
            encoding: CFStringEncoding,
            is_external_representation: Boolean,
        ) -> CFStringRef;
        fn CFStringGetCString(
            the_string: CFStringRef,
            buffer: *mut c_char,
            buffer_size: CFIndex,
            encoding: CFStringEncoding,
        ) -> Boolean;
        fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
        fn CFBundleGetMainBundle() -> CFBundleRef;
        fn CFBundleGetValueForInfoDictionaryKey(bundle: CFBundleRef, key: CFStringRef) -> CFTypeRef;
        fn CFRelease(cf: CFTypeRef);
    }

    struct CfGuard(CFTypeRef);

    impl Drop for CfGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an owned CoreFoundation object created or copied by CF APIs.
                unsafe { CFRelease(self.0) };
            }
        }
    }

    fn make_cf_url(path: &Path, is_dir: bool) -> Result<CfGuard, StorageError> {
        let bytes = path.as_os_str().as_bytes();
        let Ok(len) = CFIndex::try_from(bytes.len()) else {
            return Err(StorageError::InvalidArg("storage path exceeds CFIndex limit".into()));
        };
        // SAFETY: `bytes` is valid for `len` bytes during this call.
        let url = unsafe {
            CFURLCreateFromFileSystemRepresentation(
                std::ptr::null(),
                bytes.as_ptr(),
                len,
                u8::from(is_dir),
            )
        };
        if url.is_null() {
            return Err(StorageError::Io(format!("failed to create CFURL for {}", path.display())));
        }
        Ok(CfGuard(url))
    }

    pub(super) fn set_excluded_from_backup(path: &Path, excluded: bool) -> Result<bool, StorageError> {
        let Ok(meta) = std::fs::metadata(path) else {
            return Ok(false);
        };
        let url = make_cf_url(path, meta.is_dir())?;
        let mut err: CFErrorRef = std::ptr::null();
        // SAFETY: `url.0` is a valid CFURLRef; `kCFURLIsExcludedFromBackupKey` and `kCFBoolean*`
        // are immutable CoreFoundation constants.
        let ok = unsafe {
            let value = if excluded { kCFBooleanTrue } else { kCFBooleanFalse };
            CFURLSetResourcePropertyForKey(url.0, kCFURLIsExcludedFromBackupKey, value, &mut err)
        };
        let _err_guard = CfGuard(err);
        if ok == 0 {
            return Err(StorageError::Io(format!(
                "failed to set NSURLIsExcludedFromBackupKey on {}",
                path.display()
            )));
        }
        Ok(true)
    }

    pub(super) fn is_excluded_from_backup(path: &Path) -> Result<bool, StorageError> {
        let Ok(meta) = std::fs::metadata(path) else {
            return Ok(false);
        };
        let url = make_cf_url(path, meta.is_dir())?;
        let mut value: CFTypeRef = std::ptr::null();
        let mut err: CFErrorRef = std::ptr::null();
        // SAFETY: `url.0` is a valid CFURLRef; output pointers are stack-allocated and valid.
        let ok = unsafe {
            CFURLCopyResourcePropertyForKey(
                url.0,
                kCFURLIsExcludedFromBackupKey,
                &mut value,
                &mut err,
            )
        };
        let _err_guard = CfGuard(err);
        let _val_guard = CfGuard(value);
        if ok == 0 {
            return Err(StorageError::Io(format!(
                "failed to read NSURLIsExcludedFromBackupKey on {}",
                path.display()
            )));
        }
        if value.is_null() {
            return Ok(false);
        }
        // SAFETY: `value` is a non-null CFTypeRef returned by CFURLCopyResourcePropertyForKey.
        let is_excluded = unsafe {
            CFGetTypeID(value) == CFBooleanGetTypeID() && CFBooleanGetValue(value) != 0
        };
        Ok(is_excluded)
    }

    pub(super) fn apple_info_plist_exclude_from_backup() -> bool {
        // SAFETY: CoreFoundation bundle and dictionary lookups handle null/missing keys cleanly.
        unsafe {
            let bundle = CFBundleGetMainBundle();
            if bundle.is_null() {
                return false;
            }
            let key_bytes = super::APPLE_PLIST_KEY_STORAGE_EXCLUDE_FROM_BACKUP.as_bytes();
            let key = CfGuard(CFStringCreateWithBytes(
                std::ptr::null(),
                key_bytes.as_ptr(),
                key_bytes.len() as CFIndex,
                K_CF_STRING_ENCODING_UTF8,
                0,
            ));
            if key.0.is_null() {
                return false;
            }
            let val = CFBundleGetValueForInfoDictionaryKey(bundle, key.0);
            if val.is_null() {
                return false;
            }
            let ty = CFGetTypeID(val);
            if ty == CFBooleanGetTypeID() {
                return CFBooleanGetValue(val) != 0;
            }
            if ty == CFNumberGetTypeID() {
                let mut n: i64 = 0;
                return CFNumberGetValue(val, K_CF_NUMBER_SINT64_TYPE, (&raw mut n).cast()) != 0
                    && n != 0;
            }
            if ty == CFStringGetTypeID() {
                let mut buf = [0u8; 32];
                if CFStringGetCString(
                    val,
                    buf.as_mut_ptr().cast::<c_char>(),
                    buf.len() as CFIndex,
                    K_CF_STRING_ENCODING_UTF8,
                ) != 0
                {
                    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                    if let Ok(s) = std::str::from_utf8(&buf[..len]) {
                        let t = s.trim();
                        return t.eq_ignore_ascii_case("true")
                            || t.eq_ignore_ascii_case("yes")
                            || t == "1";
                    }
                }
            }
            false
        }
    }
}

#[cfg(test)]
thread_local! {
    static TEST_PLIST_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Applies Apple's `NSURLIsExcludedFromBackupKey` resource value to `path` when it exists.
///
/// Returns `Ok(true)` if the attribute was applied on Apple platforms, or `Ok(false)` when `path`
/// does not exist yet or on non-Apple targets.
pub fn set_excluded_from_backup(path: &Path, excluded: bool) -> Result<bool, StorageError> {
    #[cfg(target_vendor = "apple")]
    {
        apple::set_excluded_from_backup(path, excluded)
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        let _ = (path, excluded);
        Ok(false)
    }
}

/// Reads Apple's `NSURLIsExcludedFromBackupKey` resource value on `path` (`Ok(false)` if missing
/// or on non-Apple targets).
pub fn is_excluded_from_backup(path: &Path) -> Result<bool, StorageError> {
    #[cfg(target_vendor = "apple")]
    {
        apple::is_excluded_from_backup(path)
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        let _ = path;
        Ok(false)
    }
}

/// Reads `NvStorageExcludeFromBackup` from the main Apple bundle's `Info.plist` (`false` outside
/// Apple app bundles or when unset).
#[must_use]
pub fn apple_info_plist_exclude_from_backup() -> bool {
    #[cfg(test)]
    if let Some(v) = TEST_PLIST_OVERRIDE.with(std::cell::Cell::get) {
        return v;
    }
    #[cfg(target_vendor = "apple")]
    {
        apple::apple_info_plist_exclude_from_backup()
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        false
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{AsyncObjectStore, DirectStorageEngine, DurableObjectStore, KvStore, NativeStorage, StorageBackend};

    struct ScopedPlistOverride(Option<bool>);

    impl ScopedPlistOverride {
        fn set(val: bool) -> Self {
            let prev = TEST_PLIST_OVERRIDE.with(|c| c.replace(Some(val)));
            Self(prev)
        }
    }

    impl Drop for ScopedPlistOverride {
        fn drop(&mut self) {
            TEST_PLIST_OVERRIDE.with(|c| c.set(self.0));
        }
    }

    #[test]
    fn backup_exclusion_handles_missing_paths_and_persists_across_writes_and_compaction() {
        let missing = std::env::temp_dir().join(format!(
            "nv_storage_missing_backup_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&missing);
        assert!(!set_excluded_from_backup(&missing, true).unwrap());
        assert!(!is_excluded_from_backup(&missing).unwrap());

        let excluded_dir = std::env::temp_dir().join(format!(
            "nv_storage_excluded_backup_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&excluded_dir);
        let excluded = NativeStorage::with_root_dir(&excluded_dir).with_exclude_from_backup(true);
        assert!(excluded.exclude_from_backup());
        excluded.put("cache", b"k1", b"v1").unwrap();
        excluded.put("cache", b"k1", b"v2").unwrap();
        let wal = excluded_dir.join("cache.nv-wal");
        assert!(wal.is_file());

        #[cfg(target_vendor = "apple")]
        {
            assert!(is_excluded_from_backup(&excluded_dir).unwrap());
            assert!(is_excluded_from_backup(&wal).unwrap());
            excluded.compact("cache").unwrap();
            assert!(
                is_excluded_from_backup(&wal).unwrap(),
                "compacted WAL must retain NSURLIsExcludedFromBackupKey after atomic rename"
            );
        }

        let default_dir = std::env::temp_dir().join(format!(
            "nv_storage_default_backup_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&default_dir);
        let default_store = NativeStorage::with_root_dir(&default_dir);
        assert!(!default_store.exclude_from_backup());
        default_store.put("cache", b"k1", b"v1").unwrap();
        let default_wal = default_dir.join("cache.nv-wal");
        assert!(!is_excluded_from_backup(&default_dir).unwrap());
        assert!(!is_excluded_from_backup(&default_wal).unwrap());

        let _ = std::fs::remove_dir_all(&excluded_dir);
        let _ = std::fs::remove_dir_all(&default_dir);
    }

    #[test]
    fn in_process_constructors_honor_info_plist_default_and_allow_explicit_false_override() {
        let _guard = ScopedPlistOverride::set(true);
        let base = std::env::temp_dir().join(format!("nv_storage_plist_default_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);

        // NativeStorage::with_root_dir, DirectStorageEngine::with_root_dir, KvStore::open, and
        // DurableObjectStore::open all inherit the declarative Info.plist default (`true`).
        let ns_dir = base.join("native");
        let native = NativeStorage::with_root_dir(&ns_dir);
        assert!(native.exclude_from_backup());
        native.put("ns", b"a", b"1").unwrap();

        let direct_dir = base.join("direct");
        let direct = DirectStorageEngine::with_root_dir(&direct_dir);
        assert!(direct.exclude_from_backup());

        let kv_path = base.join("kv/direct.nv-wal");
        let mut kv = KvStore::open(&kv_path).unwrap();
        kv.put(b"k", b"v").unwrap();

        let odb_dir = base.join("odb");
        let odb = DurableObjectStore::open(&odb_dir, "app_db").unwrap();
        odb.put("items", b"k", b"v").poll_now().unwrap().unwrap();
        let odb_file = odb_dir.join("object_stores/app_db.nv-odb");

        // Explicit `.with_exclude_from_backup(false)` overrides the Info.plist `true` default.
        let opt_out_dir = base.join("opt_out");
        let opt_out = NativeStorage::with_root_dir(&opt_out_dir).with_exclude_from_backup(false);
        assert!(!opt_out.exclude_from_backup());
        opt_out.put("ns", b"a", b"1").unwrap();

        #[cfg(target_vendor = "apple")]
        {
            assert!(is_excluded_from_backup(&ns_dir).unwrap());
            assert!(is_excluded_from_backup(&ns_dir.join("ns.nv-wal")).unwrap());
            assert!(is_excluded_from_backup(&kv_path).unwrap());
            assert!(is_excluded_from_backup(&odb_dir).unwrap());
            assert!(is_excluded_from_backup(&odb_file).unwrap());
            assert!(!is_excluded_from_backup(&opt_out_dir).unwrap());
            assert!(!is_excluded_from_backup(&opt_out_dir.join("ns.nv-wal")).unwrap());
        }

        let _ = std::fs::remove_dir_all(&base);
    }
}
