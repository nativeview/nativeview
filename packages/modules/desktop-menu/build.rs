use std::path::Path;

use nativeview_module_build::{
    AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_pkg_core, compile_win_core, native_feature_enabled, require_headers, MissingHeader,
};

fn main() -> Result<(), MissingHeader> {
    nativeview_codegen::build::emit_spec_bindings();
    if !native_feature_enabled() {
        return Ok(());
    }
    require_headers([
        "cxx/include/nv/desktop_menu/nv_desktop_menu_core_abi.generated.h",
        "cxx/include/nv/desktop_menu/helpers_c.h",
        "cxx/include/nv/desktop_menu/accel_c.h",
        "apple/Sources/NativeViewDesktopMenuAppleCore/internal.h",
        "windows/internal.h",
        "linux/sni_internal.h",
    ])?;
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewDesktopMenuAppleCore/core.m",
        header: "apple/Sources/NativeViewDesktopMenuAppleCore/include/nv/desktop_menu/apple/core.h",
        include_dir: "apple/Sources/NativeViewDesktopMenuAppleCore/include",
        extra_files: &[
            "apple/Sources/NativeViewDesktopMenuAppleCore/target.m",
            "apple/Sources/NativeViewDesktopMenuAppleCore/menu.m",
            "apple/Sources/NativeViewDesktopMenuAppleCore/tray.m",
            "apple/Sources/NativeViewDesktopMenuAppleCore/inspect.m",
        ],
        extra_includes: &[
            Path::new("apple/Sources/NativeViewDesktopMenuAppleCore"),
            Path::new("cxx/include"),
            Path::new("../../core/host-cxx/include"),
        ],
        defines: &[("NV_DESKTOP_MENU_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_desktop_menu_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit", "CoreFoundation"],
        ios_frameworks: &[],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/core.c",
        header: "windows/core.h",
        include_dir: "windows",
        extra_files: &[
            "windows/state.c",
            "windows/ui.c",
            "windows/window.c",
            "windows/menu.c",
            "windows/tray_anchor.c",
            "windows/tray.c",
        ],
        extra_includes: &[
            Path::new("cxx/include"),
            Path::new("../../core/host-cxx/include"),
            Path::new("../../../cxx/include"),
        ],
        defines: &[("NV_DESKTOP_MENU_WIN_RUST_BUILD", "1")],
        lib_name: "nv_desktop_menu_win_core",
        link_libs: &["user32", "gdi32", "shell32", "kernel32"],
    });
    compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/sni_core.c",
        header: "linux/include/nv/desktop_menu/linux/sni_core.h",
        include_dir: "linux/include",
        extra_files: &["linux/sni_dbusmenu.c", "linux/sni_tray.c"],
        extra_includes: &[
            Path::new("linux"),
            Path::new("cxx/include"),
            Path::new("../../core/host-cxx/include"),
        ],
        defines: &[
            ("NV_DESKTOP_MENU_LINUX_HAS_GIO", "1"),
            ("NV_DESKTOP_MENU_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nv_desktop_menu_linux_sni_core",
    });
    Ok(())
}
