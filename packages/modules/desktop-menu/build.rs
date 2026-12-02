use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rustc-check-cfg=cfg(nve_linux_gio)");

    let spec_path = PathBuf::from("spec/desktop_menu.nve.rs");
    println!("cargo:rerun-if-changed={}", spec_path.display());

    let spec = nve_codegen::parse_hybrid_rust_spec_file(&spec_path)?;
    let files = nve_codegen::generate_hybrid_rust(&spec)?;
    let [file] = files.as_slice() else {
        return Err(format!("expected 1 generated Rust file, got {}", files.len()).into());
    };

    let out_path = PathBuf::from(env::var("OUT_DIR")?).join("desktop_menu_hybrid.generated.rs");
    fs::write(&out_path, &file.content)?;

    let helpers_h = PathBuf::from("cxx/include/nve/desktop_menu/desktop_menu_helpers_c.h");
    println!("cargo:rerun-if-changed={}", helpers_h.display());

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" || target_os == "ios" {
        let core_m =
            PathBuf::from("apple/Sources/NveDesktopMenuAppleCore/nve_desktop_menu_apple_core.m");
        let core_h = PathBuf::from(
            "apple/Sources/NveDesktopMenuAppleCore/include/nve_desktop_menu_apple_core.h",
        );
        println!("cargo:rerun-if-changed={}", core_m.display());
        println!("cargo:rerun-if-changed={}", core_h.display());
        cc::Build::new()
            .file(&core_m)
            .include("apple/Sources/NveDesktopMenuAppleCore/include")
            .define("NVE_DESKTOP_MENU_APPLE_RUST_BUILD", "1")
            .flag("-fobjc-arc")
            .flag("-Wall")
            .flag("-Wextra")
            .flag("-Werror")
            .compile("nve_desktop_menu_apple_core");
        println!("cargo:rustc-link-lib=framework=Foundation");
        if target_os == "macos" {
            println!("cargo:rustc-link-lib=framework=AppKit");
            println!("cargo:rustc-link-lib=framework=CoreFoundation");
        }
    } else if target_os == "windows" {
        let core_c = PathBuf::from("windows/nve_desktop_menu_win_core.c");
        let core_h = PathBuf::from("windows/nve_desktop_menu_win_core.h");
        println!("cargo:rerun-if-changed={}", core_c.display());
        println!("cargo:rerun-if-changed={}", core_h.display());
        let mut build = cc::Build::new();
        build
            .file(&core_c)
            .include("windows")
            .include("../../../cxx/include")
            .define("NVE_DESKTOP_MENU_WIN_RUST_BUILD", "1");
        if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            build.flag("/std:c11").flag("/W4").flag("/WX").flag("/utf-8");
        } else {
            build.flag("-Wall").flag("-Wextra").flag("-Werror");
        }
        build.compile("nve_desktop_menu_win_core");
        println!("cargo:rustc-link-lib=user32");
        println!("cargo:rustc-link-lib=gdi32");
        println!("cargo:rustc-link-lib=shell32");
        println!("cargo:rustc-link-lib=kernel32");
    } else if target_os == "linux" {
        let host = env::var("HOST").unwrap_or_default();
        let target = env::var("TARGET").unwrap_or_default();
        if host == target
            && let Some((cflags, libs)) = nve_codegen::probe_pkg_config("gio-2.0")
        {
            let core_c = PathBuf::from("linux/nve_desktop_menu_linux_sni_core.c");
            let core_h = PathBuf::from("linux/nve_desktop_menu_linux_sni_core.h");
            println!("cargo:rerun-if-changed={}", core_c.display());
            println!("cargo:rerun-if-changed={}", core_h.display());
            let mut build = cc::Build::new();
            build
                .file(&core_c)
                .include("linux")
                .define("NVE_DESKTOP_MENU_LINUX_HAS_GIO", "1")
                .define("NVE_DESKTOP_MENU_LINUX_RUST_BUILD", "1")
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
            build.compile("nve_desktop_menu_linux_sni_core");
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
