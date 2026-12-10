use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_module_build::{
    AppleCoreConfig, LinuxCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_core, compile_linux_pkg_core, compile_win_core, native_feature_enabled,
    rerun_if_changed,
};

fn main() -> Result<(), Box<dyn Error>> {
    if !native_feature_enabled() {
        return Ok(());
    }

    const POLICY_H: &str = "cxx/include/nv/notifications/nv_notifications_policy.generated.h";
    const VALIDATION_H: &str = "cxx/include/nv/notifications/validation.h";
    rerun_if_changed(&[POLICY_H, VALIDATION_H]);

    // On a fresh clone/worktree before `nv codegen abi` has run, provide a bootstrap policy header
    // in `OUT_DIR` so `nativeview-notifications --features native` still compiles cleanly.
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let bootstrap_inc = if !Path::new(POLICY_H).exists() {
        let fallback = out_dir.join("nv_notifications_policy.generated.h");
        fs::write(
            &fallback,
            concat!(
                "#ifndef NV_NOTIFICATIONS_POLICY_GENERATED_H\n",
                "#define NV_NOTIFICATIONS_POLICY_GENERATED_H\n",
                "#include <stdint.h>\n",
                "#define NV_MAX_NOTIFICATION_PENDING_EVENTS 64u\n",
                "#define NV_MAX_NOTIFICATION_ACTIONS 4u\n",
                "#define NV_MAX_NOTIFICATION_ID_BYTES 128u\n",
                "#define NV_MAX_NOTIFICATION_TITLE_BYTES 256u\n",
                "#define NV_MAX_NOTIFICATION_BODY_BYTES 2048u\n",
                "#define NV_MAX_NOTIFICATION_SUBTITLE_BYTES 256u\n",
                "#define NV_MAX_NOTIFICATION_TAG_BYTES 128u\n",
                "#define NV_MAX_NOTIFICATION_ACTION_ID_BYTES 64u\n",
                "#define NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES 64u\n",
                "#define NV_MAX_NOTIFICATION_REPLY_BYTES 1024u\n",
                "#define NV_MAX_NOTIFICATION_ATTACHMENTS 4u\n",
                "#define NV_MAX_NOTIFICATION_ATTACHMENT_URI_BYTES 1024u\n",
                "#define NV_MAX_NOTIFICATION_URL_BYTES 2048u\n",
                "#define NV_MAX_NOTIFICATION_CHANNEL_ID_BYTES 64u\n",
                "#define NV_MAX_NOTIFICATION_CHANNEL_NAME_BYTES 128u\n",
                "#define NV_MAX_NOTIFICATION_CHANNEL_DESC_BYTES 512u\n",
                "#define NV_MAX_NOTIFICATION_DATA_ENTRIES 16u\n",
                "#define NV_MAX_NOTIFICATION_DATA_KEY_BYTES 64u\n",
                "#define NV_MAX_NOTIFICATION_DATA_VALUE_BYTES 512u\n",
                "#define NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES 4096u\n",
                "#define NV_MAX_NOTIFICATION_PENDING_LIST 64u\n",
                "#endif\n",
            ),
        )?;
        Some(out_dir)
    } else {
        None
    };
    let mut extra_inc: Vec<&Path> = vec![Path::new("cxx/include")];
    if let Some(dir) = bootstrap_inc.as_deref() {
        extra_inc.push(dir);
    }

    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewNotificationsAppleCore/core.m",
        header: "apple/Sources/NativeViewNotificationsAppleCore/include/nv/notifications/apple/core.h",
        include_dir: "apple/Sources/NativeViewNotificationsAppleCore/include",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[("NV_NOTIFICATIONS_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_notifications_apple_core",
        frameworks: &["Foundation", "UserNotifications"],
        macos_frameworks: &[],
        ios_frameworks: &[],
    });

    compile_win_core(&WinCoreConfig {
        source: "windows/core.c",
        header: "windows/core.h",
        include_dir: "windows",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[("NV_NOTIFICATIONS_WIN_RUST_BUILD", "1")],
        lib_name: "nv_notifications_win_core",
        link_libs: &["shell32", "user32", "kernel32"],
    });

    let compiled_gio = compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/core.c",
        header: "linux/include/nv/notifications/linux/core.h",
        include_dir: "linux/include",
        extra_files: &[],
        extra_includes: &extra_inc,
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
            extra_files: &[],
            extra_includes: &extra_inc,
            defines: &[("NV_NOTIFICATIONS_LINUX_RUST_BUILD", "1")],
            lib_name: "nv_notifications_linux_core",
        });
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=pthread");
    }
    Ok(())
}
