use std::env;
use std::path::PathBuf;

fn main() {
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
}
