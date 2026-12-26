//! Deterministic [`InstallOrigin`] detector with injectable filesystem/environment probes for
//! 100% unit test coverage across macOS, Windows, Linux, iOS, Android, and Web.

use std::path::{Path, PathBuf};

use crate::spec::InstallOrigin;

/// Target OS family evaluated by [`detect_install_origin`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostOsKind {
    /// macOS desktop.
    MacOs,
    /// iOS / iPadOS.
    Ios,
    /// Windows desktop.
    Windows,
    /// Linux desktop.
    Linux,
    /// Android.
    Android,
    /// Browser / WebAssembly.
    Web,
    /// Other or unknown OS.
    Other,
}

/// Injectable OS probe allowing deterministic unit testing of every [`InstallOrigin`] branch.
pub trait OriginProbe {
    /// Returns the OS family under inspection.
    fn os_kind(&self) -> HostOsKind;

    /// Returns the resolved path of the running executable, if available.
    fn exe_path(&self) -> Option<PathBuf>;

    /// Reads an environment variable by name.
    fn env_var(&self, key: &str) -> Option<String>;

    /// Returns `true` if `path` exists on disk.
    fn path_exists(&self, path: &Path) -> bool;

    /// Returns Windows MSIX package full name (`GetCurrentPackageFullName`) when packaged.
    fn msix_package_full_name(&self) -> Option<String> {
        None
    }

    /// Returns `true` when an MSIX package carries a Microsoft Store signature/origin.
    fn is_microsoft_store_msix(&self) -> bool {
        false
    }
}

/// Live OS probe backed by `std::env` and `std::fs`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemOriginProbe;

impl OriginProbe for SystemOriginProbe {
    fn os_kind(&self) -> HostOsKind {
        #[cfg(target_os = "macos")]
        {
            HostOsKind::MacOs
        }
        #[cfg(target_os = "ios")]
        {
            HostOsKind::Ios
        }
        #[cfg(target_os = "windows")]
        {
            HostOsKind::Windows
        }
        #[cfg(target_os = "linux")]
        {
            HostOsKind::Linux
        }
        #[cfg(target_os = "android")]
        {
            HostOsKind::Android
        }
        #[cfg(target_arch = "wasm32")]
        {
            HostOsKind::Web
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "windows",
            target_os = "linux",
            target_os = "android",
            target_arch = "wasm32"
        )))]
        {
            HostOsKind::Other
        }
    }

    fn exe_path(&self) -> Option<PathBuf> {
        std::env::current_exe().ok()
    }

    fn env_var(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }

    fn path_exists(&self, path: &Path) -> bool {
        path.exists()
    }

    #[cfg(target_os = "windows")]
    fn msix_package_full_name(&self) -> Option<String> {
        windows_msix_package_full_name()
    }

    #[cfg(target_os = "windows")]
    fn is_microsoft_store_msix(&self) -> bool {
        windows_is_microsoft_store_msix(self.exe_path().as_deref())
    }
}

/// Detects the [`InstallOrigin`] of the currently running process.
#[must_use]
pub fn detect_current_origin() -> InstallOrigin {
    detect_install_origin(&SystemOriginProbe)
}

/// Deterministically classifies the application's [`InstallOrigin`] using `probe`.
#[must_use]
pub fn detect_install_origin(probe: &dyn OriginProbe) -> InstallOrigin {
    match probe.os_kind() {
        HostOsKind::Ios => InstallOrigin::IosAppStore,
        HostOsKind::Android => {
            if let Some(installer) = probe.env_var("NV_ANDROID_INSTALLER_PACKAGE")
                && installer != "com.android.vending"
            {
                return InstallOrigin::Standalone;
            }
            InstallOrigin::GooglePlay
        }
        HostOsKind::Web => InstallOrigin::WebPwa,
        HostOsKind::MacOs => detect_macos_origin(probe),
        HostOsKind::Windows => detect_windows_origin(probe),
        HostOsKind::Linux => detect_linux_origin(probe),
        HostOsKind::Other => InstallOrigin::Unknown,
    }
}

fn detect_macos_origin(probe: &dyn OriginProbe) -> InstallOrigin {
    let exe = probe.exe_path();
    if let Some(ref exe_path) = exe {
        let exe_str = exe_path.to_string_lossy();
        if exe_str.contains("/AppTranslocation/") {
            return InstallOrigin::AppTranslocation;
        }
        if let Some(contents_dir) = find_macos_bundle_contents(exe_path) {
            let receipt = contents_dir.join("_MASReceipt").join("receipt");
            if probe.path_exists(&receipt) {
                return InstallOrigin::MacAppStore;
            }
        }
        if exe_str.contains("/Caskroom/") || exe_str.contains("/Cellar/") {
            return InstallOrigin::Homebrew;
        }
    }
    if probe.env_var("HOMEBREW_PREFIX").is_some_and(|prefix| {
        let trimmed = prefix.trim_end_matches('/');
        !trimmed.is_empty()
            && exe.as_ref().is_some_and(|p| {
                let s = p.to_string_lossy();
                s == trimmed
                    || (s.len() > trimmed.len()
                        && s.starts_with(trimmed)
                        && s.as_bytes()[trimmed.len()] == b'/')
            })
    }) {
        return InstallOrigin::Homebrew;
    }
    InstallOrigin::Standalone
}

pub(crate) fn find_macos_bundle_contents(exe_path: &Path) -> Option<PathBuf> {
    // Typical path: `/Applications/Foo.app/Contents/MacOS/Foo`
    let mut cur = exe_path.parent();
    while let Some(dir) = cur {
        if dir.file_name().and_then(|n| n.to_str()) == Some("Contents")
            && dir
                .parent()
                .and_then(|p| p.extension())
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

/// Returns `true` when `path` resides under a Windows `WindowsApps` package directory.
#[must_use]
pub fn is_windows_apps_path(path: &Path) -> bool {
    let mut normalized = path.to_string_lossy().replace('/', "\\");
    normalized.make_ascii_lowercase();
    normalized.contains("\\windowsapps\\")
}

fn detect_windows_origin(probe: &dyn OriginProbe) -> InstallOrigin {
    if probe.msix_package_full_name().is_some() {
        return if probe.is_microsoft_store_msix() {
            InstallOrigin::MicrosoftStore
        } else {
            InstallOrigin::MsixSideload
        };
    }
    if let Some(exe_path) = probe.exe_path() {
        let mut normalized = exe_path.to_string_lossy().replace('/', "\\");
        normalized.make_ascii_lowercase();
        if normalized.contains("\\scoop\\apps\\") || normalized.contains("\\scoop\\shims\\") {
            return InstallOrigin::Scoop;
        }
        if normalized.contains("\\microsoft\\winget\\packages\\")
            || normalized.contains("\\microsoft\\winget\\links\\")
        {
            return InstallOrigin::WinGet;
        }
        if is_windows_apps_path(&exe_path) {
            return InstallOrigin::MicrosoftStore;
        }
    }
    InstallOrigin::Standalone
}

fn detect_linux_origin(probe: &dyn OriginProbe) -> InstallOrigin {
    if probe.path_exists(Path::new("/.flatpak-info"))
        || probe.env_var("FLATPAK_ID").is_some_and(|v| !v.is_empty())
    {
        return InstallOrigin::Flatpak;
    }
    if probe.env_var("SNAP").is_some_and(|v| !v.is_empty())
        || probe.env_var("SNAP_NAME").is_some_and(|v| !v.is_empty())
    {
        return InstallOrigin::Snap;
    }
    if probe.env_var("APPIMAGE").is_some_and(|v| !v.is_empty()) {
        return InstallOrigin::AppImage;
    }
    if let Some(exe_path) = probe.exe_path() {
        let s = exe_path.to_string_lossy();
        if (s.starts_with("/usr/bin/")
            || s.starts_with("/usr/lib/")
            || s.starts_with("/usr/libexec/"))
            && (probe.path_exists(Path::new("/var/lib/dpkg/status"))
                || probe.path_exists(Path::new("/var/lib/rpm"))
                || probe.path_exists(Path::new("/var/lib/pacman")))
        {
            return InstallOrigin::SystemPackageManager;
        }
    }
    InstallOrigin::Standalone
}

#[cfg(target_os = "windows")]
fn windows_msix_package_full_name() -> Option<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentPackageFullName(package_full_name_length: *mut u32, package_full_name: *mut u16) -> i32;
    }
    const ERROR_INSUFFICIENT_BUFFER: i32 = 122;
    let mut len: u32 = 0;
    // SAFETY: Standard Win32 two-call buffer size probe with null output pointer.
    let rc = unsafe { GetCurrentPackageFullName(&mut len, core::ptr::null_mut()) };
    if rc != ERROR_INSUFFICIENT_BUFFER || len == 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    // SAFETY: `buf` has capacity `len` UTF-16 code units as reported by the probe call.
    let rc2 = unsafe { GetCurrentPackageFullName(&mut len, buf.as_mut_ptr()) };
    if rc2 != 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16(&buf[..end]).ok()
}

#[cfg(target_os = "windows")]
fn windows_is_microsoft_store_msix(exe_path: Option<&Path>) -> bool {
    type GetStagedPackageOriginFn = unsafe extern "system" fn(*const u16, *mut i32) -> i32;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut core::ffi::c_void;
        fn GetProcAddress(module: *mut core::ffi::c_void, proc_name: *const u8) -> *const core::ffi::c_void;
    }
    const PACKAGE_ORIGIN_STORE: i32 = 2;
    if let Some(full_name) = windows_msix_package_full_name() {
        let kb: Vec<u16> = "kernelbase.dll\0".encode_utf16().collect();
        // SAFETY: Null-terminated UTF-16 module name and ASCII export name.
        let hmod = unsafe { GetModuleHandleW(kb.as_ptr()) };
        if !hmod.is_null() {
            let sym = unsafe { GetProcAddress(hmod, b"GetStagedPackageOrigin\0".as_ptr()) };
            if !sym.is_null() {
                let func: GetStagedPackageOriginFn = unsafe { core::mem::transmute(sym) };
                let wide_pkg: Vec<u16> = full_name.encode_utf16().chain(core::iter::once(0)).collect();
                let mut origin: i32 = 0;
                if unsafe { func(wide_pkg.as_ptr(), &mut origin) } == 0 {
                    return origin == PACKAGE_ORIGIN_STORE;
                }
            }
        }
    }
    exe_path.is_some_and(is_windows_apps_path)
}
