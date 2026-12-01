use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let spec_path = PathBuf::from("spec/clipboard.nve.rs");
    println!("cargo:rerun-if-changed={}", spec_path.display());

    let spec = nve_codegen::parse_hybrid_rust_spec_file(&spec_path)?;
    let files = nve_codegen::generate_hybrid_rust(&spec)?;
    let [file] = files.as_slice() else {
        return Err(format!("expected 1 generated Rust file, got {}", files.len()).into());
    };

    let out_path = PathBuf::from(env::var("OUT_DIR")?).join("clipboard_hybrid.generated.rs");
    fs::write(&out_path, &file.content)?;

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" || target_os == "ios" {
        let core_m = PathBuf::from("apple/Sources/NveClipboardAppleCore/nve_clipboard_apple_core.m");
        let core_h = PathBuf::from(
            "apple/Sources/NveClipboardAppleCore/include/nve_clipboard_apple_core.h",
        );
        println!("cargo:rerun-if-changed={}", core_m.display());
        println!("cargo:rerun-if-changed={}", core_h.display());
        cc::Build::new()
            .file(&core_m)
            .include("apple/Sources/NveClipboardAppleCore/include")
            .define("NVE_CLIP_APPLE_RUST_BUILD", "1")
            .flag("-fobjc-arc")
            .flag("-Wall")
            .flag("-Wextra")
            .flag("-Werror")
            .compile("nve_clipboard_apple_core");
        println!("cargo:rustc-link-lib=framework=Foundation");
        if target_os == "macos" {
            println!("cargo:rustc-link-lib=framework=AppKit");
        } else {
            println!("cargo:rustc-link-lib=framework=UIKit");
        }
    } else if target_os == "windows" {
        let core_c = PathBuf::from("windows/nve_clipboard_win_core.c");
        let core_h = PathBuf::from("windows/nve_clipboard_win_core.h");
        println!("cargo:rerun-if-changed={}", core_c.display());
        println!("cargo:rerun-if-changed={}", core_h.display());
        let mut build = cc::Build::new();
        build
            .file(&core_c)
            .include("windows")
            .define("NVE_CLIP_WIN_RUST_BUILD", "1");
        if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            build.flag("/W4").flag("/WX").flag("/utf-8");
        } else {
            build.flag("-Wall").flag("-Wextra").flag("-Werror");
        }
        build.compile("nve_clipboard_win_core");
        println!("cargo:rustc-link-lib=user32");
        println!("cargo:rustc-link-lib=kernel32");
    }

    Ok(())
}
