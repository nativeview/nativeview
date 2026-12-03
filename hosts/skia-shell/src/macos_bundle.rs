//! macOS `.app` bundle auto-discovery and `Info.plist` launch defaults for `nve-skia-shell`.

use std::path::{Path, PathBuf};

use nve_app_scene::AppPresence;

/// Launch defaults discovered when running inside a `<Name>.app/Contents/MacOS/<exe>` bundle.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct BundleDefaults {
    pub dylib_path: Option<PathBuf>,
    pub title: Option<String>,
    pub presence: Option<AppPresence>,
    pub width: Option<f32>,
    pub height: Option<f32>,
}

/// Parses an `--presence` / `NvePresence` mode string (`standard`, `accessory`, `adaptive`).
pub(crate) fn parse_presence_str(raw: &str) -> Result<AppPresence, String> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("standard") { Ok(AppPresence::Standard) }
    else if s.eq_ignore_ascii_case("accessory") { Ok(AppPresence::Accessory) }
    else if s.eq_ignore_ascii_case("adaptive") { Ok(AppPresence::Adaptive) }
    else { Err(format!("invalid --presence '{s}' (expected one of: standard, accessory, adaptive)")) }
}

/// Maps `<...>/<Name>.app/Contents/MacOS/<exe>` to `<...>/<Name>.app/Contents/Frameworks/libnve_app.dylib`.
pub(crate) fn bundled_dylib_for_exe(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent().filter(|p| p.file_name() == Some("MacOS".as_ref()))?;
    let contents_dir = macos_dir.parent().filter(|p| p.file_name() == Some("Contents".as_ref()))?;
    let app_name = contents_dir.parent()?.file_name()?.to_str()?;
    (app_name.len() > 4 && app_name.as_bytes()[app_name.len() - 4..].eq_ignore_ascii_case(b".app"))
        .then(|| contents_dir.join("Frameworks").join("libnve_app.dylib"))
}

/// Detects whether the current executable lives inside a macOS `.app` bundle (even when
/// `Contents/Frameworks/libnve_app.dylib` is absent, e.g. paired launches) and reads optional
/// `Info.plist` defaults.
#[cfg(target_os = "macos")]
pub(crate) fn detect_macos_bundle() -> Option<BundleDefaults> {
    let candidate = bundled_dylib_for_exe(&std::env::current_exe().ok()?)?;
    let mut defaults = BundleDefaults {
        dylib_path: candidate.is_file().then_some(candidate),
        ..Default::default()
    };
    read_info_plist_defaults(&mut defaults);
    Some(defaults)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn detect_macos_bundle() -> Option<BundleDefaults> { None }

#[cfg(target_os = "macos")]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFGetTypeID(cf: *const core::ffi::c_void) -> usize;
    fn CFBooleanGetTypeID() -> usize;
}

#[cfg(target_os = "macos")]
fn read_info_plist_defaults(out: &mut BundleDefaults) {
    use crate::window::surface::macos_objc::{cls, msg_id0, sel, with_autorelease_pool};
    with_autorelease_pool(|| {
        // SAFETY: Standard Foundation calls on `NSBundle.mainBundle.infoDictionary` inside an
        // autorelease pool.
        unsafe {
            let bundle_cls = cls(b"NSBundle\0");
            let main = if bundle_cls.is_null() { std::ptr::null_mut() } else { msg_id0(bundle_cls, sel(b"mainBundle\0")) };
            let info = if main.is_null() { std::ptr::null_mut() } else { msg_id0(main, sel(b"infoDictionary\0")) };
            if !info.is_null() {
                read_info_dict_defaults(info, out);
            }
        }
    });
}

#[cfg(target_os = "macos")]
unsafe fn read_info_dict_defaults(
    info: crate::window::surface::macos_objc::Id,
    out: &mut BundleDefaults,
) {
    use crate::window::surface::macos_objc::{
        Id, Sel, cls, nsstring_from_str, nsstring_to_string, objc_msgSend, sel,
    };
    // SAFETY: Caller passes a valid `NSDictionary*` inside an autorelease pool; every value is
    // class-checked (`isKindOfClass:` + `CFBooleanGetTypeID`) before invoking typed accessors.
    unsafe {
        let (str_cls, num_cls) = (cls(b"NSString\0"), cls(b"NSNumber\0"));
        let (s_get, s_kind, s_f64) = (sel(b"objectForKey:\0"), sel(b"isKindOfClass:\0"), sel(b"doubleValue\0"));
        let get_fn: unsafe extern "C" fn(Id, Sel, Id) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let kind_fn: unsafe extern "C" fn(Id, Sel, Id) -> i8 = std::mem::transmute(objc_msgSend as *const ());
        let f64_fn: unsafe extern "C" fn(Id, Sel) -> f64 = std::mem::transmute(objc_msgSend as *const ());
        let bool_type_id = CFBooleanGetTypeID();
        let get_typed = |key: &str, klass: Id| -> Option<Id> {
            let k = nsstring_from_str(key);
            let v = if k.is_null() { std::ptr::null_mut() } else { get_fn(info, s_get, k) };
            (!v.is_null() && !klass.is_null() && kind_fn(v, s_kind, klass) != 0).then_some(v)
        };
        let dict_str = |key: &str| get_typed(key, str_cls).and_then(|v| nsstring_to_string(v)).filter(|s| !s.is_empty());
        let dict_pos = |key: &str| {
            get_typed(key, num_cls)
                .filter(|&v| CFGetTypeID(v.cast()) != bool_type_id)
                .map(|v| f64_fn(v, s_f64))
                .filter(|&n| n.is_finite() && n >= 1.0 && n <= f32::MAX as f64)
                .map(|n| n as f32)
                .filter(|v| v.is_finite())
        };
        out.title = dict_str("CFBundleDisplayName").or_else(|| dict_str("CFBundleName"));
        out.presence = dict_str("NvePresence").and_then(|raw| parse_presence_str(&raw).ok());
        out.width = dict_pos("NveWindowWidth");
        out.height = dict_pos("NveWindowHeight");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_bundled_dylib_only_for_valid_macos_app_bundle_exe() {
        assert_eq!(
            bundled_dylib_for_exe(Path::new("/Applications/Demo.app/Contents/MacOS/Demo")),
            Some(PathBuf::from("/Applications/Demo.app/Contents/Frameworks/libnve_app.dylib"))
        );
        assert_eq!(
            bundled_dylib_for_exe(Path::new("/tmp/Cam.APP/Contents/MacOS/nve-skia-shell")),
            Some(PathBuf::from("/tmp/Cam.APP/Contents/Frameworks/libnve_app.dylib"))
        );
        assert_eq!(
            bundled_dylib_for_exe(Path::new("/opt/nve/target/debug/nve-skia-shell")),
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
        use crate::window::surface::macos_objc::{
            Id, Sel, cls, msg_id0, nsstring_from_str, objc_msgSend, sel, with_autorelease_pool,
        };
        with_autorelease_pool(|| {
            // SAFETY: Constructs Foundation NSMutableDictionary / NSNumber test fixtures inside
            // an autorelease pool and verifies `read_info_dict_defaults` filtering.
            unsafe {
                let dict_cls = cls(b"NSMutableDictionary\0");
                let num_cls = cls(b"NSNumber\0");
                let set_fn: unsafe extern "C" fn(Id, Sel, Id, Id) = std::mem::transmute(objc_msgSend as *const ());
                let bool_fn: unsafe extern "C" fn(Id, Sel, i8) -> Id = std::mem::transmute(objc_msgSend as *const ());
                let dbl_fn: unsafe extern "C" fn(Id, Sel, f64) -> Id = std::mem::transmute(objc_msgSend as *const ());
                let s_dict = sel(b"dictionary\0");
                let s_set = sel(b"setObject:forKey:\0");
                let s_bool = sel(b"numberWithBool:\0");
                let s_dbl = sel(b"numberWithDouble:\0");

                let malformed_cases: [(&str, Id); 5] = [
                    ("bool", bool_fn(num_cls, s_bool, 1)),
                    ("overflow", dbl_fn(num_cls, s_dbl, 1e300)),
                    ("negative", dbl_fn(num_cls, s_dbl, -10.0)),
                    ("inf", dbl_fn(num_cls, s_dbl, f64::INFINITY)),
                    ("string", nsstring_from_str("800")),
                ];
                for (label, val) in malformed_cases {
                    let dict = msg_id0(dict_cls, s_dict);
                    set_fn(dict, s_set, val, nsstring_from_str("NveWindowWidth"));
                    set_fn(dict, s_set, val, nsstring_from_str("NveWindowHeight"));
                    set_fn(dict, s_set, nsstring_from_str("bogus"), nsstring_from_str("NvePresence"));
                    let mut out = BundleDefaults::default();
                    read_info_dict_defaults(dict, &mut out);
                    assert_eq!(out.width, None, "malformed width ({label}) must be rejected");
                    assert_eq!(out.height, None, "malformed height ({label}) must be rejected");
                    assert_eq!(out.presence, None, "malformed presence ({label}) must be rejected");
                }

                let valid = msg_id0(dict_cls, s_dict);
                set_fn(valid, s_set, nsstring_from_str("Camera"), nsstring_from_str("CFBundleDisplayName"));
                set_fn(valid, s_set, nsstring_from_str("  Adaptive "), nsstring_from_str("NvePresence"));
                set_fn(valid, s_set, dbl_fn(num_cls, s_dbl, 920.0), nsstring_from_str("NveWindowWidth"));
                set_fn(valid, s_set, dbl_fn(num_cls, s_dbl, 860.0), nsstring_from_str("NveWindowHeight"));
                let mut out = BundleDefaults::default();
                read_info_dict_defaults(valid, &mut out);
                assert_eq!(out.title.as_deref(), Some("Camera"));
                assert_eq!(out.presence, Some(AppPresence::Adaptive));
                assert_eq!(out.width, Some(920.0));
                assert_eq!(out.height, Some(860.0));
            }
        });
    }
}
