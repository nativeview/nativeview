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
    const POLICY_H: &str = "cxx/include/nv/linking/nv_deep_link_policy.generated.h";
    rerun_if_changed(&["cxx/include/nv/linking/url_validate_c.h", POLICY_H]);

    // On a fresh clone/worktree before `nv codegen abi` has run, `nativeview-cli` depends on
    // `nativeview-linking` and needs `nv_deep_link_policy.generated.h` on the include path to bootstrap.
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let bootstrap_inc = if !Path::new(POLICY_H).exists() {
        let fallback = out_dir.join("nv_deep_link_policy.generated.h");
        fs::write(
            &fallback,
            "#ifndef NV_DEEP_LINK_POLICY_GENERATED_H\n#define NV_DEEP_LINK_POLICY_GENERATED_H\n#define NV_MAX_PENDING_URLS 16u\n#define NV_MAX_URL_BYTES 8192u\n#endif\n",
        )?;
        Some(out_dir)
    } else {
        None
    };
    let extra_inc: Vec<&Path> = bootstrap_inc.as_deref().into_iter().collect();

    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewLinkingAppleCore/core.m",
        header: "apple/Sources/NativeViewLinkingAppleCore/include/nv/linking/apple/core.h",
        include_dir: "apple/Sources/NativeViewLinkingAppleCore/include",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[("NV_LINKING_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_linking_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit", "StoreKit"],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/core.c",
        header: "windows/core.h",
        include_dir: "windows",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[("NV_LINKING_WIN_RUST_BUILD", "1")],
        lib_name: "nv_linking_win_core",
        link_libs: &["shell32", "shlwapi", "ole32", "user32"],
    });
    let compiled_gio = compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/core.c",
        header: "linux/include/nv/linking/linux/core.h",
        include_dir: "linux/include",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[
            ("NV_LINKING_LINUX_HAS_GIO", "1"),
            ("NV_LINKING_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nv_linking_linux_core",
    });
    if !compiled_gio {
        compile_linux_core(&LinuxCoreConfig {
            source: "linux/core.c",
            header: "linux/include/nv/linking/linux/core.h",
            include_dir: "linux/include",
            extra_files: &[],
            extra_includes: &extra_inc,
            defines: &[("NV_LINKING_LINUX_RUST_BUILD", "1")],
            lib_name: "nv_linking_linux_core",
        });
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=pthread");
    }

    Ok(())
}
