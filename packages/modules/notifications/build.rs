use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};

use nativeview_module_build::{
    AppleCoreConfig, LinuxCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_core, compile_linux_pkg_core, compile_win_core, core_include_dir,
    native_feature_enabled, rerun_if_changed,
};

fn main() -> Result<(), Box<dyn Error>> {
    if !native_feature_enabled() {
        return Ok(());
    }

    // Every core reads the generated policy caps; the Windows core also uses the generated hybrid
    // C ABI (`NvHybrid*`) and the host XXH64, whose core C runtime headers the compile helpers take
    // from `nativeview_module_build::core_include_dir()`.
    let required = [
        "cxx/include/nv/notifications/nv_notifications_policy.generated.h",
        "cxx/include/nv/notifications/NotificationsHybridAbi.generated.h",
        "cxx/include/nv/notifications/validation.h",
        "apple/Sources/NativeViewNotificationsAppleCore/shared.h",
    ];
    rerun_if_changed(&required);
    let core = [
        "nv/generated/nv_abi.generated.h",
        "nv/generated/nv_wire_c11.generated.h",
        "nv/host/xxh64.h",
    ]
    .map(|h| core_include_dir().join(h));
    let mut headers = required
        .iter()
        .map(Path::new)
        .chain(core.iter().map(PathBuf::as_path));
    if let Some(missing) = headers.find(|h| !h.is_file()) {
        return Err(format!(
            "missing generated C header `{}`; run `cargo run --locked -p nativeview-xtask -- codegen abi` first",
            missing.display()
        )
        .into());
    }
    let extra_inc = [Path::new("cxx/include")];

    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewNotificationsAppleCore/core.m",
        header: "apple/Sources/NativeViewNotificationsAppleCore/include/nv/notifications/apple/core.h",
        include_dir: "apple/Sources/NativeViewNotificationsAppleCore/include",
        extra_files: &[
            "apple/Sources/NativeViewNotificationsAppleCore/content.m",
            "apple/Sources/NativeViewNotificationsAppleCore/push.m",
            "apple/Sources/NativeViewNotificationsAppleCore/hosts.m",
            "apple/Sources/NativeViewNotificationsAppleCore/attachments.m",
        ],
        extra_includes: &extra_inc,
        defines: &[("NV_NOTIFICATIONS_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_notifications_apple_core",
        frameworks: &["Foundation", "UserNotifications"],
        macos_frameworks: &[],
        ios_frameworks: &[],
    });

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        rerun_if_changed(&[
            "windows/balloon.h",
            "windows/toast_engine.h",
            "windows/toast_winrt.h",
            "windows/toast_xml.h",
            "windows/winrt_abi.h",
        ]);
    }
    compile_win_core(&WinCoreConfig {
        source: "windows/core.c",
        header: "windows/core.h",
        include_dir: "windows",
        extra_files: &[
            "windows/balloon.c",
            "windows/activation.c",
            "windows/toast_args.c",
            "windows/toast_ops.c",
            "windows/toast_push.c",
            "windows/toast_winrt.c",
            "windows/toast_xml.c",
            "windows/validate.c",
            "windows/winrt.c",
        ],
        extra_includes: &extra_inc,
        defines: &[("NV_NOTIFICATIONS_WIN_RUST_BUILD", "1")],
        lib_name: "nv_notifications_win_core",
        link_libs: &["shell32", "user32", "kernel32", "ole32", "advapi32"],
    });

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        compile_linux(&extra_inc)?;
    }
    Ok(())
}

/// Linux core: GIO translation units only when `gio-2.0` is available, plus the pure-C11 state
/// model (`request.c`, `tracker.c`, `scheduler.c`) on every build.
fn compile_linux(includes: &[&Path]) -> Result<(), Box<dyn Error>> {
    const CORE_ABI_H: &str = "cxx/include/nv/notifications/nv_notifications_core_abi.generated.h";
    if !Path::new(CORE_ABI_H).is_file() {
        return Err(format!(
            "missing generated C header `{CORE_ABI_H}`; run `cargo run --locked -p nativeview-xtask -- codegen abi` first"
        )
        .into());
    }
    rerun_if_changed(&[
        CORE_ABI_H,
        "linux/internal.h",
        "linux/include/nv/notifications/linux/dbus.h",
        "linux/include/nv/notifications/linux/model.h",
        "cxx/include/nv/notifications/calendar.h",
    ]);
    const PURE: &[&str] = &["linux/request.c", "linux/tracker.c", "linux/scheduler.c"];
    const GIO: &[&str] = &[
        "linux/request.c",
        "linux/tracker.c",
        "linux/scheduler.c",
        "linux/deliver.c",
        "linux/freedesktop.c",
        "linux/portal.c",
        "linux/desktop.c",
        "linux/unified_push.c",
        "linux/connector.c",
        "linux/files.c",
    ];
    let compiled_gio = compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/core.c",
        header: "linux/include/nv/notifications/linux/core.h",
        include_dir: "linux/include",
        extra_files: GIO,
        extra_includes: includes,
        defines: &[
            ("NV_NOTIFICATIONS_LINUX_HAS_GIO", "1"),
            ("NV_NOTIFICATIONS_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nv_notifications_linux_core",
    });
    if !compiled_gio {
        compile_linux_core(&LinuxCoreConfig {
            source: "linux/core.c",
            header: "linux/include/nv/notifications/linux/core.h",
            include_dir: "linux/include",
            extra_files: PURE,
            extra_includes: includes,
            defines: &[("NV_NOTIFICATIONS_LINUX_RUST_BUILD", "1")],
            lib_name: "nv_notifications_linux_core",
        });
    }
    println!("cargo:rustc-link-lib=pthread");
    Ok(())
}
