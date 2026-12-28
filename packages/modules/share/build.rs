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
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    if !native_feature_enabled() {
        return Ok(());
    }

    const POLICY_H: &str = "cxx/include/nv/share/nv_share_policy.generated.h";
    const VALIDATION_H: &str = "cxx/include/nv/share/validation.h";
    rerun_if_changed(&[
        POLICY_H,
        VALIDATION_H,
        "apple/Sources/NativeViewShareAppleCore/internal_rust_syms.h",
        "windows/winrt_abi.h",
        "windows/attachments.h",
        "linux/portal.h",
    ]);

    // On a fresh clone/worktree before `nv codegen abi` has run, provide a bootstrap policy header
    // in `OUT_DIR` so `nativeview-share --features native` still compiles cleanly.
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let bootstrap_inc = if !Path::new(POLICY_H).exists() {
        let policy_dir = out_dir.join("nv/share");
        fs::create_dir_all(&policy_dir)?;
        let fallback = policy_dir.join("nv_share_policy.generated.h");
        fs::write(
            &fallback,
            concat!(
                "#ifndef NV_SHARE_POLICY_GENERATED_H\n",
                "#define NV_SHARE_POLICY_GENERATED_H\n",
                "#include <stdint.h>\n",
                "#define NV_MAX_SHARE_TITLE_BYTES 256u\n",
                "#define NV_MAX_SHARE_SUBJECT_BYTES 256u\n",
                "#define NV_MAX_SHARE_TEXT_BYTES 32768u\n",
                "#define NV_MAX_SHARE_URL_BYTES 8192u\n",
                "#define NV_MAX_SHARE_FILE_PATHS 16u\n",
                "#define NV_MAX_SHARE_FILE_NAME_BYTES 255u\n",
                "#define NV_MAX_SHARE_FILE_PATH_BYTES 4096u\n",
                "#define NV_MAX_SHARE_ACTIVITY_TYPE_BYTES 256u\n",
                "#endif\n",
            ),
        )?;
        Some(out_dir)
    } else {
        None
    };
    let mut extra_inc: Vec<&Path> = vec![Path::new("cxx/include")];
    let bootstrap_sub = bootstrap_inc.as_ref().map(|d| d.join("nv/share"));
    if let Some(dir) = bootstrap_inc.as_deref() {
        extra_inc.push(dir);
    }
    if let Some(sub) = bootstrap_sub.as_deref() {
        extra_inc.push(sub);
    }

    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewShareAppleCore/core.m",
        header: "apple/Sources/NativeViewShareAppleCore/include/nv/share/apple/core.h",
        include_dir: "apple/Sources/NativeViewShareAppleCore/include",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[("NV_SHARE_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_share_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });

    compile_win_core(&WinCoreConfig {
        source: "windows/core.c",
        header: "windows/include/nv/share/windows/core.h",
        include_dir: "windows/include",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[("NV_SHARE_WIN_RUST_BUILD", "1")],
        lib_name: "nv_share_win_core",
        link_libs: &["ole32", "shell32", "user32", "kernel32"],
    });

    let compiled_gio = compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-unix-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/core.c",
        header: "linux/include/nv/share/linux/core.h",
        include_dir: "linux/include",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[
            ("NV_SHARE_LINUX_HAS_GIO", "1"),
            ("NV_SHARE_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nv_share_linux_core",
    });
    if !compiled_gio {
        compile_linux_core(&LinuxCoreConfig {
            source: "linux/core.c",
            header: "linux/include/nv/share/linux/core.h",
            include_dir: "linux/include",
            extra_files: &[],
            extra_includes: &extra_inc,
            defines: &[("NV_SHARE_LINUX_RUST_BUILD", "1")],
            lib_name: "nv_share_linux_core",
        });
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=pthread");
    }
    Ok(())
}
