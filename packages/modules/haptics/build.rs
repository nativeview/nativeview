use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let spec_path = PathBuf::from("spec/haptics.nve.rs");
    println!("cargo:rerun-if-changed={}", spec_path.display());

    let spec = nve_codegen::parse_hybrid_rust_spec_file(&spec_path)?;
    let files = nve_codegen::generate_hybrid_rust(&spec)?;
    let [file] = files.as_slice() else {
        return Err(format!("expected 1 generated Rust file, got {}", files.len()).into());
    };

    let out_path = PathBuf::from(env::var("OUT_DIR")?).join("haptics_hybrid.generated.rs");
    fs::write(&out_path, &file.content)?;

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" || target_os == "ios" {
        let core_m = PathBuf::from("apple/Sources/NveHapticsAppleCore/nve_haptics_apple_core.m");
        let core_h = PathBuf::from(
            "apple/Sources/NveHapticsAppleCore/include/nve_haptics_apple_core.h",
        );
        println!("cargo:rerun-if-changed={}", core_m.display());
        println!("cargo:rerun-if-changed={}", core_h.display());
        cc::Build::new()
            .file(&core_m)
            .include("apple/Sources/NveHapticsAppleCore/include")
            .define("NVE_HAPTICS_APPLE_RUST_BUILD", "1")
            .flag("-fobjc-arc")
            .flag("-Wall")
            .flag("-Wextra")
            .flag("-Werror")
            .compile("nve_haptics_apple_core");
        println!("cargo:rustc-link-lib=framework=Foundation");
        if target_os == "macos" {
            println!("cargo:rustc-link-lib=framework=AppKit");
        } else {
            println!("cargo:rustc-link-lib=framework=UIKit");
        }
    }

    Ok(())
}
