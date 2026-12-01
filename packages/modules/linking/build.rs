use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rustc-check-cfg=cfg(nve_linux_gio)");

    let spec_path = PathBuf::from("spec/linking.nve.rs");
    println!("cargo:rerun-if-changed={}", spec_path.display());

    let spec = nve_codegen::parse_hybrid_rust_spec_file(&spec_path)?;
    let files = nve_codegen::generate_hybrid_rust(&spec)?;
    let [file] = files.as_slice() else {
        return Err(format!("expected 1 generated Rust file, got {}", files.len()).into());
    };

    let out_path = PathBuf::from(env::var("OUT_DIR")?).join("linking_hybrid.generated.rs");
    fs::write(&out_path, &file.content)?;

    let validate_h = PathBuf::from("cxx/include/nve/linking/url_validate_c.h");
    let policy_h = PathBuf::from("cxx/include/nve/linking/nve_deep_link_policy.generated.h");
    println!("cargo:rerun-if-changed={}", validate_h.display());
    println!("cargo:rerun-if-changed={}", policy_h.display());

    // On a fresh clone/worktree before `nve codegen abi` has run, `nve-cli` depends on
    // `nve-linking` and needs `nve_deep_link_policy.generated.h` on the include path to bootstrap.
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let bootstrap_inc = if !policy_h.exists() {
        let fallback = out_dir.join("nve_deep_link_policy.generated.h");
        fs::write(
            &fallback,
            "#ifndef NVE_DEEP_LINK_POLICY_GENERATED_H\n#define NVE_DEEP_LINK_POLICY_GENERATED_H\n#define NVE_MAX_PENDING_URLS 16u\n#define NVE_MAX_URL_BYTES 8192u\n#endif\n",
        )?;
        Some(out_dir)
    } else {
        None
    };

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" || target_os == "ios" {
        let core_m = PathBuf::from("apple/Sources/NveLinkingAppleCore/nve_linking_apple_core.m");
        let core_h =
            PathBuf::from("apple/Sources/NveLinkingAppleCore/include/nve_linking_apple_core.h");
        println!("cargo:rerun-if-changed={}", core_m.display());
        println!("cargo:rerun-if-changed={}", core_h.display());
        let mut build = cc::Build::new();
        build
            .file(&core_m)
            .include("apple/Sources/NveLinkingAppleCore/include")
            .define("NVE_LINKING_APPLE_RUST_BUILD", "1")
            .flag("-fobjc-arc")
            .flag("-Wall")
            .flag("-Wextra")
            .flag("-Werror");
        if let Some(inc) = &bootstrap_inc {
            build.include(inc);
        }
        build.compile("nve_linking_apple_core");
        println!("cargo:rustc-link-lib=framework=Foundation");
        if target_os == "macos" {
            println!("cargo:rustc-link-lib=framework=AppKit");
        } else {
            println!("cargo:rustc-link-lib=framework=UIKit");
        }
    } else if target_os == "windows" {
        let core_c = PathBuf::from("windows/nve_linking_win_core.c");
        let core_h = PathBuf::from("windows/nve_linking_win_core.h");
        println!("cargo:rerun-if-changed={}", core_c.display());
        println!("cargo:rerun-if-changed={}", core_h.display());
        let mut build = cc::Build::new();
        build
            .file(&core_c)
            .include("windows")
            .define("NVE_LINKING_WIN_RUST_BUILD", "1");
        if let Some(inc) = &bootstrap_inc {
            build.include(inc);
        }
        if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            build.flag("/W4").flag("/WX").flag("/utf-8");
        } else {
            build.flag("-Wall").flag("-Wextra").flag("-Werror");
        }
        build.compile("nve_linking_win_core");
        println!("cargo:rustc-link-lib=shell32");
        println!("cargo:rustc-link-lib=shlwapi");
        println!("cargo:rustc-link-lib=ole32");
    } else if target_os == "linux" {
        let host = env::var("HOST").unwrap_or_default();
        let target = env::var("TARGET").unwrap_or_default();
        if host == target
            && let Some((cflags, libs)) = nve_codegen::probe_pkg_config("gio-2.0")
        {
            let core_c = PathBuf::from("linux/nve_linking_linux_core.c");
            let core_h = PathBuf::from("linux/nve_linking_linux_core.h");
            println!("cargo:rerun-if-changed={}", core_c.display());
            println!("cargo:rerun-if-changed={}", core_h.display());
            let mut build = cc::Build::new();
            build
                .file(&core_c)
                .include("linux")
                .define("NVE_LINKING_LINUX_HAS_GIO", "1")
                .define("NVE_LINKING_LINUX_RUST_BUILD", "1")
                .flag("-Wall")
                .flag("-Wextra")
                .flag("-Werror");
            if let Some(inc) = &bootstrap_inc {
                build.include(inc);
            }
            for token in cflags {
                if let Some(dir) = token.strip_prefix("-I") {
                    build.include(dir);
                } else if let Some(def) = token.strip_prefix("-D") {
                    if let Some((k, v)) = def.split_once('=') {
                        build.define(k, v);
                    } else {
                        build.define(def, None);
                    }
                }
            }
            build.compile("nve_linking_linux_core");
            for token in libs {
                if let Some(lib) = token.strip_prefix("-l") {
                    println!("cargo:rustc-link-lib={lib}");
                } else if let Some(dir) = token.strip_prefix("-L") {
                    println!("cargo:rustc-link-search=native={dir}");
                }
            }
            println!("cargo:rustc-cfg=nve_linux_gio");
        }
    }

    Ok(())
}
