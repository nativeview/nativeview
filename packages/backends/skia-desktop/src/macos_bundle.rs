//! macOS `.app` bundle auto-discovery and `Info.plist` launch defaults for `nativeview-skia-shell`.

use std::path::{Path, PathBuf};

use nativeview_interop::AppPresence;

/// Launch defaults discovered when running inside a `<Name>.app/Contents/MacOS/<exe>` bundle.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct BundleDefaults {
    /// Discovered path to `Contents/Frameworks/libnv_app.dylib`, if present.
    pub dylib_path: Option<PathBuf>,
    /// Display name from `CFBundleDisplayName` or `CFBundleName`.
    pub title: Option<String>,
    /// Requested app presence parsed from `NvPresence`.
    pub presence: Option<AppPresence>,
    /// Default logical window width from `NvWindowWidth`.
    pub width: Option<f32>,
    /// Default logical window height from `NvWindowHeight`.
    pub height: Option<f32>,
}

/// Parses an `--presence` / `NvPresence` mode string (`standard`, `accessory`, `adaptive`).
pub fn parse_presence_str(raw: &str) -> Result<AppPresence, String> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("standard") { Ok(AppPresence::Standard) }
    else if s.eq_ignore_ascii_case("accessory") { Ok(AppPresence::Accessory) }
    else if s.eq_ignore_ascii_case("adaptive") { Ok(AppPresence::Adaptive) }
    else { Err(format!("invalid --presence '{s}' (expected one of: standard, accessory, adaptive)")) }
}

/// Maps `<...>/<Name>.app/Contents/MacOS/<exe>` to `<...>/<Name>.app/Contents/Frameworks/libnv_app.dylib`.
pub fn bundled_dylib_for_exe(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent().filter(|p| p.file_name() == Some("MacOS".as_ref()))?;
    let contents_dir = macos_dir.parent().filter(|p| p.file_name() == Some("Contents".as_ref()))?;
    let app_name = contents_dir.parent()?.file_name()?.to_str()?;
    (app_name.len() > 4 && app_name.as_bytes()[app_name.len() - 4..].eq_ignore_ascii_case(b".app"))
        .then(|| contents_dir.join("Frameworks").join("libnv_app.dylib"))
}

/// Detects whether the current executable lives inside a macOS `.app` bundle (even when
/// `Contents/Frameworks/libnv_app.dylib` is absent, e.g. paired launches) and reads optional
/// `Info.plist` defaults.
#[cfg(target_os = "macos")]
pub fn detect_macos_bundle() -> Option<BundleDefaults> {
    let candidate = bundled_dylib_for_exe(&std::env::current_exe().ok()?)?;
    let mut defaults = BundleDefaults {
        dylib_path: candidate.is_file().then_some(candidate),
        ..Default::default()
    };
    read_info_plist_defaults(&mut defaults);
    Some(defaults)
}

/// Returns `None` on platforms without macOS application bundles.
#[cfg(not(target_os = "macos"))]
pub fn detect_macos_bundle() -> Option<BundleDefaults> { None }

#[cfg(target_os = "macos")]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFGetTypeID(cf: *const core::ffi::c_void) -> usize;
    fn CFBooleanGetTypeID() -> usize;
}

#[cfg(target_os = "macos")]
fn read_info_plist_defaults(out: &mut BundleDefaults) {
    use objc2::rc::autoreleasepool;
    use objc2_foundation::NSBundle;

    autoreleasepool(|_| {
        if let Some(info) = NSBundle::mainBundle().infoDictionary() {
            read_info_dict_defaults(&info, out);
        }
    });
}

#[cfg(target_os = "macos")]
fn read_info_dict_defaults(
    info: &objc2_foundation::NSDictionary<objc2_foundation::NSString, objc2::runtime::AnyObject>,
    out: &mut BundleDefaults,
) {
    use objc2_foundation::{NSNumber, NSString};

    // SAFETY: `CFBooleanGetTypeID` is a pure CoreFoundation type-ID query.
    let bool_type_id = unsafe { CFBooleanGetTypeID() };
    let dict_str = |key: &str| {
        info.objectForKey(&NSString::from_str(key))
            .and_then(|v| v.downcast::<NSString>().ok())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
    };
    let dict_pos = |key: &str| {
        info.objectForKey(&NSString::from_str(key))
            .and_then(|v| v.downcast::<NSNumber>().ok())
            .filter(|n| {
                // SAFETY: `NSNumber` is toll-free bridged to `CFNumber` / `CFBoolean`.
                unsafe { CFGetTypeID(std::ptr::from_ref::<NSNumber>(&**n).cast()) != bool_type_id }
            })
            .map(|n| n.doubleValue())
            .filter(|&n| n.is_finite() && n >= 1.0 && n <= f32::MAX as f64)
            .map(|n| n as f32)
            .filter(|v| v.is_finite())
    };
    out.title = dict_str("CFBundleDisplayName").or_else(|| dict_str("CFBundleName"));
    out.presence = dict_str("NvPresence").and_then(|raw| parse_presence_str(&raw).ok());
    out.width = dict_pos("NvWindowWidth");
    out.height = dict_pos("NvWindowHeight");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_bundled_dylib_only_for_valid_macos_app_bundle_exe() {
        assert_eq!(
            bundled_dylib_for_exe(Path::new("/Applications/Demo.app/Contents/MacOS/Demo")),
            Some(PathBuf::from("/Applications/Demo.app/Contents/Frameworks/libnv_app.dylib"))
        );
        assert_eq!(
            bundled_dylib_for_exe(Path::new("/tmp/Cam.APP/Contents/MacOS/nativeview-skia-shell")),
            Some(PathBuf::from("/tmp/Cam.APP/Contents/Frameworks/libnv_app.dylib"))
        );
        assert_eq!(
            bundled_dylib_for_exe(Path::new("/opt/nv/target/debug/nativeview-skia-shell")),
            None
        );
        assert_eq!(
            bundled_dylib_for_exe(Path::new("/Applications/.app/Contents/MacOS/Demo")),
            None
        );
        assert_eq!(
            bundled_dylib_for_exe(Path::new("/Applications/Demo.app/Contents/Resources/Demo")),
            None
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn rejects_malformed_info_plist_values_and_reads_valid_ones() {
        use objc2::rc::{autoreleasepool, Retained};
        use objc2::runtime::AnyObject;
        use objc2_foundation::{NSMutableDictionary, NSNumber, NSString};

        autoreleasepool(|_| {
            let malformed_cases: [(&str, Retained<AnyObject>); 5] = [
                ("bool", Retained::into_super(NSNumber::new_bool(true)).into_super().into()),
                ("overflow", Retained::into_super(NSNumber::new_f64(1e300)).into_super().into()),
                ("negative", Retained::into_super(NSNumber::new_f64(-10.0)).into_super().into()),
                ("inf", Retained::into_super(NSNumber::new_f64(f64::INFINITY)).into_super().into()),
                ("string", NSString::from_str("800").into_super().into()),
            ];
            for (label, val) in malformed_cases {
                let dict = NSMutableDictionary::<NSString, AnyObject>::new();
                dict.insert(&*NSString::from_str("NvWindowWidth"), &val);
                dict.insert(&*NSString::from_str("NvWindowHeight"), &val);
                let bogus: Retained<AnyObject> = NSString::from_str("bogus").into_super().into();
                dict.insert(&*NSString::from_str("NvPresence"), &bogus);
                let mut out = BundleDefaults::default();
                read_info_dict_defaults(&dict, &mut out);
                assert_eq!(out.width, None, "malformed width ({label}) must be rejected");
                assert_eq!(out.height, None, "malformed height ({label}) must be rejected");
                assert_eq!(out.presence, None, "malformed presence ({label}) must be rejected");
            }

            let valid = NSMutableDictionary::<NSString, AnyObject>::new();
            let title: Retained<AnyObject> = NSString::from_str("Camera").into_super().into();
            let presence: Retained<AnyObject> = NSString::from_str("  Adaptive ").into_super().into();
            let width: Retained<AnyObject> = NSNumber::new_f64(920.0).into_super().into_super().into();
            let height: Retained<AnyObject> = NSNumber::new_f64(860.0).into_super().into_super().into();
            valid.insert(&*NSString::from_str("CFBundleDisplayName"), &title);
            valid.insert(&*NSString::from_str("NvPresence"), &presence);
            valid.insert(&*NSString::from_str("NvWindowWidth"), &width);
            valid.insert(&*NSString::from_str("NvWindowHeight"), &height);
            let mut out = BundleDefaults::default();
            read_info_dict_defaults(&valid, &mut out);
            assert_eq!(out.title.as_deref(), Some("Camera"));
            assert_eq!(out.presence, Some(AppPresence::Adaptive));
            assert_eq!(out.width, Some(920.0));
            assert_eq!(out.height, Some(860.0));
        });
    }
}
