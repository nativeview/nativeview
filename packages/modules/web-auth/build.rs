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

    const POLICY_H: &str = "cxx/include/nv/web_auth/nv_web_auth_policy.generated.h";
    const VALIDATION_H: &str = "cxx/include/nv/web_auth/validation.h";
    const LOOPBACK_H: &str = "cxx/include/nv/web_auth/loopback_http.h";
    const LINUX_IO_H: &str = "linux/loopback_io.h";
    const WIN_IO_H: &str = "windows/loopback_io.h";
    rerun_if_changed(&[POLICY_H, VALIDATION_H, LOOPBACK_H, LINUX_IO_H, WIN_IO_H]);

    // On a fresh clone/worktree before `nv codegen abi` has run, provide a bootstrap policy header
    // in `OUT_DIR` so `nativeview-web-auth --features native` still compiles cleanly.
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let bootstrap_inc = if !Path::new(POLICY_H).exists() {
        let fallback = out_dir.join("nv_web_auth_policy.generated.h");
        fs::write(
            &fallback,
            concat!(
                "#ifndef NV_WEB_AUTH_POLICY_GENERATED_H\n",
                "#define NV_WEB_AUTH_POLICY_GENERATED_H\n",
                "#include <stdint.h>\n",
                "#define NV_MAX_WEB_AUTH_URL_BYTES 8192u\n",
                "#define NV_MAX_WEB_AUTH_CALLBACK_SCHEME_BYTES 64u\n",
                "#define NV_MAX_WEB_AUTH_CALLBACK_URL_BYTES 8192u\n",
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
        source: "apple/Sources/NativeViewWebAuthAppleCore/core.m",
        header: "apple/Sources/NativeViewWebAuthAppleCore/include/nv/web_auth/apple/core.h",
        include_dir: "apple/Sources/NativeViewWebAuthAppleCore/include",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[("NV_WEB_AUTH_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_web_auth_apple_core",
        frameworks: &["Foundation", "AuthenticationServices"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });

    compile_win_core(&WinCoreConfig {
        source: "windows/core.c",
        header: "windows/core.h",
        include_dir: "windows",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[("NV_WEB_AUTH_WIN_RUST_BUILD", "1")],
        lib_name: "nv_web_auth_win_core",
        link_libs: &["ws2_32", "shell32", "ole32", "kernel32"],
    });

    let compiled_gio = compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/core.c",
        header: "linux/include/nv/web_auth/linux/core.h",
        include_dir: "linux/include",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[
            ("NV_WEB_AUTH_LINUX_HAS_GIO", "1"),
            ("NV_WEB_AUTH_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nv_web_auth_linux_core",
    });
    if !compiled_gio {
        compile_linux_core(&LinuxCoreConfig {
            source: "linux/core.c",
            header: "linux/include/nv/web_auth/linux/core.h",
            include_dir: "linux/include",
            extra_files: &[],
            extra_includes: &extra_inc,
            defines: &[("NV_WEB_AUTH_LINUX_RUST_BUILD", "1")],
            lib_name: "nv_web_auth_linux_core",
        });
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=pthread");
    }
    Ok(())
}
