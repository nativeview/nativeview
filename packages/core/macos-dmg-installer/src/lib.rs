//! Single-sourced macOS double-click `.dmg` self-installer.
//!
//! Opt-in via `NvAutoInstallFromDMG = true` in `Contents/Info.plist` (emitted by
//! `nv build --target macos --dmg`) and disabled whenever `NV_DISABLE_DMG_INSTALL=1` is set.

use std::path::Path;

/// `Info.plist` boolean key enabling automatic self-install when launched from a mounted `.dmg`.
pub const INFO_PLIST_KEY: &str = "NvAutoInstallFromDMG";

/// Returns `true` when `bundle_path` already resides in `/Applications` or `<home>/Applications`.
#[must_use]
pub fn is_in_applications_dir(bundle_path: &Path, home_dir: Option<&Path>) -> bool {
    if bundle_path.starts_with("/Applications") {
        return true;
    }
    home_dir.is_some_and(|home| {
        bundle_path
            .strip_prefix(home)
            .is_ok_and(|rest| rest.starts_with("Applications"))
    })
}

/// Returns `true` when `bundle_path` is inside a macOS App Translocation mount.
#[must_use]
pub fn is_app_translocated_path(bundle_path: &Path) -> bool {
    bundle_path.to_str().is_some_and(|s| s.contains("/AppTranslocation/"))
}

/// C ABI entry point for C/C++/ObjC macOS hosts (e.g. `hosts/macos-shell`).
///
/// Returns `true` when the app has been copied to `/Applications` (or `~/Applications`) and a
/// detached relaunch + DMG eject helper has been spawned, signaling the caller to exit `0`.
#[unsafe(no_mangle)]
pub extern "C" fn nv_macos_maybe_auto_install_from_dmg() -> bool {
    maybe_auto_install_from_dmg()
}

/// When `NvAutoInstallFromDMG = true` in `Contents/Info.plist` and the current `.app` bundle is
/// launched from a read-only mounted `.dmg` (including macOS App Translocation), copies the bundle
/// into `/Applications` (or `~/Applications` if `/Applications` is not writable), clears
/// quarantine, spawns a detached relaunch + `hdiutil detach` helper, and returns `true`.
#[cfg(target_os = "macos")]
#[must_use]
pub fn maybe_auto_install_from_dmg() -> bool {
    macos::maybe_auto_install_from_dmg_impl()
}

/// No-op on non-macOS platforms.
#[cfg(not(target_os = "macos"))]
#[must_use]
pub fn maybe_auto_install_from_dmg() -> bool {
    false
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use objc2::rc::autoreleasepool;
    use objc2_foundation::{NSBundle, NSNumber, NSString, NSURL};

    use super::{is_app_translocated_path, is_in_applications_dir, INFO_PLIST_KEY};

    const RTLD_LAZY: c_int = 0x1;
    const W_OK: c_int = 0x2;
    const MNT_RDONLY: u32 = 0x0000_0001;

    #[repr(C)]
    struct StatFs {
        f_bsize: u32,
        f_iosize: i32,
        f_blocks: u64,
        f_bfree: u64,
        f_bavail: u64,
        f_files: u64,
        f_ffree: u64,
        f_fsid: [i32; 2],
        f_owner: u32,
        f_type: u32,
        f_flags: u32,
        f_fssubtype: u32,
        f_fstypename: [c_char; 16],
        f_mntonname: [c_char; 1024],
        f_mntfromname: [c_char; 1024],
        f_flags_ext: u32,
        f_reserved: [u32; 7],
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFGetTypeID(cf: *const c_void) -> usize;
        fn CFBooleanGetTypeID() -> usize;
        fn CFRelease(cf: *const c_void);
    }

    unsafe extern "C" {
        fn access(path: *const c_char, amode: c_int) -> c_int;
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        #[link_name = "statfs"]
        fn macos_statfs(path: *const c_char, buf: *mut StatFs) -> c_int;
    }

    pub(super) fn read_info_bool(
        info: &objc2_foundation::NSDictionary<NSString, objc2::runtime::AnyObject>,
        key: &str,
    ) -> bool {
        // SAFETY: `CFBooleanGetTypeID` is a pure CoreFoundation type-ID query.
        let bool_type_id = unsafe { CFBooleanGetTypeID() };
        info.objectForKey(&NSString::from_str(key))
            .and_then(|v| v.downcast::<NSNumber>().ok())
            .filter(|n| {
                // SAFETY: `NSNumber` is toll-free bridged to `CFNumber` / `CFBoolean`.
                unsafe { CFGetTypeID(std::ptr::from_ref::<NSNumber>(&**n).cast()) == bool_type_id }
            })
            .is_some_and(|n| n.boolValue())
    }

    fn resolve_untranslocated(url: &NSURL, cur_path: &Path) -> PathBuf {
        if !is_app_translocated_path(cur_path) {
            return cur_path.to_path_buf();
        }
        // SAFETY: Dynamic lookup of Security.framework's `SecTranslocateCreateOriginalPathForURL`.
        unsafe {
            let sec = dlopen(
                c"/System/Library/Frameworks/Security.framework/Security".as_ptr(),
                RTLD_LAZY,
            );
            if sec.is_null() {
                return cur_path.to_path_buf();
            }
            let sym = dlsym(sec, c"SecTranslocateCreateOriginalPathForURL".as_ptr());
            if sym.is_null() {
                return cur_path.to_path_buf();
            }
            type TranslocateFn =
                unsafe extern "C" fn(*const c_void, *mut *const c_void) -> *const c_void;
            let func: TranslocateFn = std::mem::transmute(sym);
            let mut err: *const c_void = std::ptr::null();
            let cf_orig = func(std::ptr::from_ref::<NSURL>(url).cast(), &mut err);
            if !err.is_null() {
                CFRelease(err);
            }
            if cf_orig.is_null() {
                return cur_path.to_path_buf();
            }
            let orig_nsurl: &NSURL = &*cf_orig.cast::<NSURL>();
            let resolved = orig_nsurl
                .path()
                .map(|p| PathBuf::from(p.to_string()))
                .unwrap_or_else(|| cur_path.to_path_buf());
            CFRelease(cf_orig);
            resolved
        }
    }

    pub(super) fn maybe_auto_install_from_dmg_impl() -> bool {
        if std::env::var_os("NV_DISABLE_DMG_INSTALL").is_some_and(|v| v == "1") {
            return false;
        }

        let Some((bundle_path, orig_path, bundle_id)) = autoreleasepool(|_| {
            let bundle = NSBundle::mainBundle();
            let info = bundle.infoDictionary()?;
            if !read_info_bool(&info, INFO_PLIST_KEY) {
                return None;
            }
            let url = bundle.bundleURL();
            let cur_path = url.path().map(|p| PathBuf::from(p.to_string()))?;
            if !cur_path.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")) {
                return None;
            }
            let resolved = resolve_untranslocated(&url, &cur_path);
            let bid = bundle.bundleIdentifier().map(|s| s.to_string()).unwrap_or_default();
            Some((cur_path, resolved, bid))
        }) else {
            return false;
        };

        let home = std::env::var_os("HOME").map(PathBuf::from);
        if is_in_applications_dir(&orig_path, home.as_deref()) || !orig_path.starts_with("/Volumes")
        {
            return false;
        }

        let Ok(c_orig) = CString::new(orig_path.to_string_lossy().as_bytes()) else {
            return false;
        };
        // SAFETY: `StatFs` is a `#[repr(C)]` mirror of Darwin's `struct statfs` made only of
        // integers and integer arrays, with no references, pointers, enums or niches, so the
        // all-zero bit pattern is a valid value of every field.
        let mut sfs: StatFs = unsafe { std::mem::zeroed() };
        // SAFETY: `c_orig` is NUL-terminated and `sfs` is valid writable memory for `statfs`.
        if unsafe { macos_statfs(c_orig.as_ptr(), &mut sfs) } != 0
            || (sfs.f_flags & MNT_RDONLY) == 0
        {
            return false;
        }
        // SAFETY: `statfs` writes a NUL-terminated C string into `f_mntonname`.
        let mount_root = unsafe { CStr::from_ptr(sfs.f_mntonname.as_ptr()) }
            .to_string_lossy()
            .into_owned();

        let Some(app_name) = orig_path.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        let sys_apps = PathBuf::from("/Applications");
        let sys_dest = sys_apps.join(app_name);
        let can_write = |p: &Path| {
            CString::new(p.to_string_lossy().as_bytes())
                // SAFETY: `c` is a NUL-terminated `CString` that outlives the synchronous
                // `access(2)` call, which only reads the path.
                .is_ok_and(|c| unsafe { access(c.as_ptr(), W_OK) == 0 })
        };
        let dest_dir = if can_write(&sys_apps) && (!sys_dest.exists() || can_write(&sys_dest)) {
            sys_apps
        } else if let Some(h) = home {
            let user_apps = h.join("Applications");
            if fs::create_dir_all(&user_apps).is_err() {
                return false;
            }
            user_apps
        } else {
            return false;
        };

        let pid = std::process::id();
        let dest_app = dest_dir.join(app_name);
        let stage_app = dest_dir.join(format!(".{app_name}.installing-{pid}"));
        let backup_app = dest_dir.join(format!(".{app_name}.old-{pid}"));
        let _ = fs::remove_dir_all(&stage_app);
        let _ = fs::remove_dir_all(&backup_app);

        let source_app = if orig_path.exists() { &orig_path } else { &bundle_path };
        let copied = Command::new("/usr/bin/ditto")
            .arg(source_app)
            .arg(&stage_app)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !copied {
            let _ = fs::remove_dir_all(&stage_app);
            return false;
        }
        let _ = Command::new("/usr/bin/xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&stage_app)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        let mut moved_old = false;
        if dest_app.exists() {
            if fs::rename(&dest_app, &backup_app).is_err() {
                let _ = fs::remove_dir_all(&stage_app);
                return false;
            }
            moved_old = true;
        }
        if fs::rename(&stage_app, &dest_app).is_err() {
            if moved_old {
                let _ = fs::rename(&backup_app, &dest_app);
            }
            let _ = fs::remove_dir_all(&stage_app);
            return false;
        }
        if moved_old {
            let _ = fs::remove_dir_all(&backup_app);
        }

        const RELAUNCH_SCRIPT: &str = "\
i=0\n\
while kill -0 \"$1\" 2>/dev/null && [ \"$i\" -lt 50 ]; do\n\
  sleep 0.1\n\
  i=$((i + 1))\n\
done\n\
/usr/bin/open \"$2\" >/dev/null 2>&1 || true\n\
if [ -n \"$4\" ]; then\n\
  /usr/bin/osascript -e \"tell application id \\\"$4\\\" to activate\" >/dev/null 2>&1 || true\n\
fi\n\
if [ -n \"$3\" ]; then\n\
  /usr/bin/hdiutil detach \"$3\" -quiet >/dev/null 2>&1 || /usr/bin/hdiutil detach \"$3\" -force -quiet >/dev/null 2>&1 || true\n\
fi\n";
        Command::new("/bin/sh")
            .args([
                "-c",
                RELAUNCH_SCRIPT,
                "nv-dmg-install",
                &pid.to_string(),
                &dest_app.display().to_string(),
                &mount_root,
                &bundle_id,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_applications_and_translocation_paths() {
        let home = Path::new("/tmp/nv-tester");
        assert!(is_in_applications_dir(Path::new("/Applications/Demo.app"), Some(home)));
        assert!(is_in_applications_dir(
            Path::new("/tmp/nv-tester/Applications/Demo.app"),
            Some(home)
        ));
        assert!(!is_in_applications_dir(Path::new("/Volumes/Demo/Demo.app"), Some(home)));
        // Paths compare by component: neighbouring names are not the Applications folder.
        for outside in [
            "/tmp/nv-tester/ApplicationsOld/Demo.app",
            "/tmp/nv-testerX/Applications/Demo.app",
            "/tmp/nv-tester/Downloads/Applications/Demo.app",
            "/ApplicationsBackup/Demo.app",
        ] {
            assert!(!is_in_applications_dir(Path::new(outside), Some(home)), "{outside}");
        }
        assert!(!is_in_applications_dir(Path::new("/tmp/nv-tester/Applications/Demo.app"), None));
        assert!(is_app_translocated_path(Path::new(
            "/private/var/folders/aa/bb/T/AppTranslocation/1234-5678/d/Demo.app"
        )));
        assert!(!is_app_translocated_path(Path::new("/Volumes/Demo/Demo.app")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reads_strict_boolean_info_plist_key() {
        use objc2::rc::{autoreleasepool, Retained};
        use objc2::runtime::AnyObject;
        use objc2_foundation::{NSMutableDictionary, NSNumber, NSString};

        autoreleasepool(|_| {
            let dict = NSMutableDictionary::<NSString, AnyObject>::new();
            assert!(!macos::read_info_bool(&dict, INFO_PLIST_KEY));

            let num_one: Retained<AnyObject> =
                NSNumber::new_i32(1).into_super().into_super().into();
            dict.insert(&*NSString::from_str(INFO_PLIST_KEY), &num_one);
            assert!(!macos::read_info_bool(&dict, INFO_PLIST_KEY));

            let bool_true: Retained<AnyObject> =
                Retained::into_super(NSNumber::new_bool(true)).into_super().into();
            dict.insert(&*NSString::from_str(INFO_PLIST_KEY), &bool_true);
            assert!(macos::read_info_bool(&dict, INFO_PLIST_KEY));
        });
    }
}
