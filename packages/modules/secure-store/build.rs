use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rustc-check-cfg=cfg(nve_linux_gio)");

    let spec_path = PathBuf::from("spec/secure_store.nve.rs");
    println!("cargo:rerun-if-changed={}", spec_path.display());

    let spec = nve_codegen::parse_hybrid_rust_spec_file(&spec_path)?;
    let files = nve_codegen::generate_hybrid_rust(&spec)?;
    let [file] = files.as_slice() else {
        return Err(format!("expected 1 generated Rust file, got {}", files.len()).into());
    };

    let out_path = PathBuf::from(env::var("OUT_DIR")?).join("secure_store_hybrid.generated.rs");
    fs::write(&out_path, &file.content)?;

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" || target_os == "ios" {
        let core_m = PathBuf::from(
            "apple/Sources/NveSecureStoreAppleCore/nve_secure_store_apple_core.m",
        );
        let core_h = PathBuf::from(
            "apple/Sources/NveSecureStoreAppleCore/include/nve_secure_store_apple_core.h",
        );
        println!("cargo:rerun-if-changed={}", core_m.display());
        println!("cargo:rerun-if-changed={}", core_h.display());
        cc::Build::new()
            .file(&core_m)
            .include("apple/Sources/NveSecureStoreAppleCore/include")
            .define("NVE_SECURE_STORE_APPLE_RUST_BUILD", "1")
            .flag("-fobjc-arc")
            .flag("-Wall")
            .flag("-Wextra")
            .flag("-Werror")
            .compile("nve_secure_store_apple_core");
        println!("cargo:rustc-link-lib=framework=Foundation");
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
        println!("cargo:rustc-link-lib=framework=Security");
    } else if target_os == "windows" {
        let core_c = PathBuf::from("windows/nve_secure_store_win_core.c");
        let core_h = PathBuf::from("windows/nve_secure_store_win_core.h");
        println!("cargo:rerun-if-changed={}", core_c.display());
        println!("cargo:rerun-if-changed={}", core_h.display());
        let mut build = cc::Build::new();
        build
            .file(&core_c)
            .include("windows")
            .define("NVE_SECURE_STORE_WIN_RUST_BUILD", "1");
        if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            build.flag("/W4").flag("/WX").flag("/utf-8");
        } else {
            build.flag("-Wall").flag("-Wextra").flag("-Werror");
        }
        build.compile("nve_secure_store_win_core");
        println!("cargo:rustc-link-lib=advapi32");
        println!("cargo:rustc-link-lib=kernel32");
    } else if target_os == "linux" {
        let host = env::var("HOST").unwrap_or_default();
        let target = env::var("TARGET").unwrap_or_default();
        if host == target
            && let Some((cflags, libs)) = probe_linux_gio()
        {
            let core_c = PathBuf::from("linux/nve_secure_store_linux_core.c");
            let core_h = PathBuf::from("linux/nve_secure_store_linux_core.h");
            println!("cargo:rerun-if-changed={}", core_c.display());
            println!("cargo:rerun-if-changed={}", core_h.display());
            let mut build = cc::Build::new();
            build
                .file(&core_c)
                .include("linux")
                .define("NVE_SECURE_STORE_LINUX_HAS_GIO", "1")
                .define("NVE_SECURE_STORE_LINUX_RUST_BUILD", "1")
                .flag("-Wall")
                .flag("-Wextra")
                .flag("-Werror");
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
            build.compile("nve_secure_store_linux_core");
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

fn probe_linux_gio() -> Option<(Vec<String>, Vec<String>)> {
    let cflags_out = Command::new("pkg-config")
        .args(["--cflags", "gio-2.0"])
        .output()
        .ok()?;
    if !cflags_out.status.success() {
        return None;
    }
    let libs_out = Command::new("pkg-config")
        .args(["--libs", "gio-2.0"])
        .output()
        .ok()?;
    if !libs_out.status.success() {
        return None;
    }
    let cflags = String::from_utf8(cflags_out.stdout)
        .ok()?
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let libs = String::from_utf8(libs_out.stdout)
        .ok()?
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    Some((cflags, libs))
}
