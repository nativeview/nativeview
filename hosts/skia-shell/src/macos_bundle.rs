//! macOS `.app` bundle auto-discovery and `Info.plist` launch defaults for `nve-skia-shell`.

use std::path::{Path, PathBuf};

use nve_app_scene::AppPresence;

/// Launch defaults discovered when running inside a `<Name>.app/Contents/MacOS/<exe>` bundle.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct BundleDefaults {
    pub dylib_path: PathBuf,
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

/// Detects whether the current executable lives inside a macOS `.app` bundle with
/// `Contents/Frameworks/libnve_app.dylib`, and reads optional `Info.plist` defaults.
#[cfg(target_os = "macos")]
pub(crate) fn detect_macos_bundle() -> Option<BundleDefaults> {
    let dylib_path = bundled_dylib_for_exe(&std::env::current_exe().ok()?).filter(|p| p.is_file())?;
    let mut defaults = BundleDefaults { dylib_path, ..Default::default() };
    read_info_plist_defaults(&mut defaults);
    Some(defaults)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn detect_macos_bundle() -> Option<BundleDefaults> { None }

#[cfg(target_os = "macos")]
fn read_info_plist_defaults(out: &mut BundleDefaults) {
    use crate::window::macos_objc::{
        Id, Sel, cls, msg_id0, nsstring_from_str, nsstring_to_string, objc_msgSend, sel,
        with_autorelease_pool,
    };
    with_autorelease_pool(|| {
        // SAFETY: Standard Foundation calls on `NSBundle.mainBundle.infoDictionary` inside an
        // autorelease pool, checking `isKindOfClass:` before sending typed accessors.
        unsafe {
            let bundle_cls = cls(b"NSBundle\0");
            let main = if bundle_cls.is_null() { std::ptr::null_mut() } else { msg_id0(bundle_cls, sel(b"mainBundle\0")) };
            let info = if main.is_null() { std::ptr::null_mut() } else { msg_id0(main, sel(b"infoDictionary\0")) };
            if info.is_null() { return; }
            let (str_cls, num_cls) = (cls(b"NSString\0"), cls(b"NSNumber\0"));
            let (s_get, s_kind, s_f64) = (sel(b"objectForKey:\0"), sel(b"isKindOfClass:\0"), sel(b"doubleValue\0"));
            let get_fn: unsafe extern "C" fn(Id, Sel, Id) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let kind_fn: unsafe extern "C" fn(Id, Sel, Id) -> i8 = std::mem::transmute(objc_msgSend as *const ());
            let f64_fn: unsafe extern "C" fn(Id, Sel) -> f64 = std::mem::transmute(objc_msgSend as *const ());
            let get_typed = |key: &str, klass: Id| -> Option<Id> {
                let k = nsstring_from_str(key);
                let v = if k.is_null() { std::ptr::null_mut() } else { get_fn(info, s_get, k) };
                (!v.is_null() && !klass.is_null() && kind_fn(v, s_kind, klass) != 0).then_some(v)
            };
            let dict_str = |key: &str| get_typed(key, str_cls).and_then(|v| nsstring_to_string(v)).filter(|s| !s.is_empty());
            let dict_pos = |key: &str| get_typed(key, num_cls).map(|v| f64_fn(v, s_f64)).filter(|n| n.is_finite() && *n >= 1.0).map(|n| n as f32);
            out.title = dict_str("CFBundleDisplayName").or_else(|| dict_str("CFBundleName"));
            out.presence = dict_str("NvePresence").and_then(|raw| parse_presence_str(&raw).ok());
            out.width = dict_pos("NveWindowWidth");
            out.height = dict_pos("NveWindowHeight");
        }
    });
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
}
