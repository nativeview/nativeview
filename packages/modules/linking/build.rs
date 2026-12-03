use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use nve_module_build::{
    AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_pkg_core, compile_win_core, rerun_if_changed,
};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return Ok(());
    }
    const POLICY_H: &str = "cxx/include/nve/linking/nve_deep_link_policy.generated.h";
    rerun_if_changed(&["cxx/include/nve/linking/url_validate_c.h", POLICY_H]);

    // On a fresh clone/worktree before `nve codegen abi` has run, `nve-cli` depends on
    // `nve-linking` and needs `nve_deep_link_policy.generated.h` on the include path to bootstrap.
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let bootstrap_inc = if !Path::new(POLICY_H).exists() {
        let fallback = out_dir.join("nve_deep_link_policy.generated.h");
        fs::write(
            &fallback,
            "#ifndef NVE_DEEP_LINK_POLICY_GENERATED_H\n#define NVE_DEEP_LINK_POLICY_GENERATED_H\n#define NVE_MAX_PENDING_URLS 16u\n#define NVE_MAX_URL_BYTES 8192u\n#endif\n",
        )?;
        Some(out_dir)
    } else {
        None
    };
    let extra_inc: Vec<&Path> = bootstrap_inc.as_deref().into_iter().collect();

    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NveLinkingAppleCore/nve_linking_apple_core.m",
        header: "apple/Sources/NveLinkingAppleCore/include/nve_linking_apple_core.h",
        include_dir: "apple/Sources/NveLinkingAppleCore/include",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[("NVE_LINKING_APPLE_RUST_BUILD", "1")],
        lib_name: "nve_linking_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/nve_linking_win_core.c",
        header: "windows/nve_linking_win_core.h",
        include_dir: "windows",
        extra_includes: &extra_inc,
        defines: &[("NVE_LINKING_WIN_RUST_BUILD", "1")],
        lib_name: "nve_linking_win_core",
        link_libs: &["shell32", "shlwapi", "ole32"],
    });
    compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nve_linux_gio",
        source: "linux/nve_linking_linux_core.c",
        header: "linux/nve_linking_linux_core.h",
        include_dir: "linux",
        extra_includes: &extra_inc,
        defines: &[
            ("NVE_LINKING_LINUX_HAS_GIO", "1"),
            ("NVE_LINKING_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nve_linking_linux_core",
    });

    Ok(())
}
