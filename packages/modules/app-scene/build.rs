use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let spec_path = PathBuf::from("spec/app_scene.nve.rs");
    println!("cargo:rerun-if-changed={}", spec_path.display());

    let spec = nve_codegen::parse_hybrid_rust_spec_file(&spec_path)?;
    let files = nve_codegen::generate_hybrid_rust(&spec)?;
    let [file] = files.as_slice() else {
        return Err(format!("expected 1 generated Rust file, got {}", files.len()).into());
    };

    let out_path = PathBuf::from(env::var("OUT_DIR")?).join("app_scene_hybrid.generated.rs");
    fs::write(&out_path, &file.content)?;

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" || target_os == "ios" {
        let core_m =
            PathBuf::from("apple/Sources/NveAppSceneAppleCore/nve_app_scene_apple_core.m");
        let flyout_m =
            PathBuf::from("apple/Sources/NveAppSceneAppleCore/nve_app_scene_apple_flyout.m");
        let internal_h =
            PathBuf::from("apple/Sources/NveAppSceneAppleCore/nve_app_scene_apple_core_internal.h");
        let core_h = PathBuf::from(
            "apple/Sources/NveAppSceneAppleCore/include/nve_app_scene_apple_core.h",
        );
        println!("cargo:rerun-if-changed={}", core_m.display());
        println!("cargo:rerun-if-changed={}", flyout_m.display());
        println!("cargo:rerun-if-changed={}", internal_h.display());
        println!("cargo:rerun-if-changed={}", core_h.display());
        cc::Build::new()
            .file(&core_m)
            .file(&flyout_m)
            .include("apple/Sources/NveAppSceneAppleCore/include")
            .include("apple/Sources/NveAppSceneAppleCore")
            .define("NVE_APP_SCENE_APPLE_RUST_BUILD", "1")
            .flag("-fobjc-arc")
            .flag("-Wall")
            .flag("-Wextra")
            .flag("-Werror")
            .compile("nve_app_scene_apple_core");
        println!("cargo:rustc-link-lib=framework=Foundation");
        if target_os == "macos" {
            println!("cargo:rustc-link-lib=framework=AppKit");
            println!("cargo:rustc-link-lib=framework=QuartzCore");
        }
    }

    Ok(())
}
