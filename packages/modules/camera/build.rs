use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "src/policy.rs"]
mod camera_policy;

fn write_if_changed(path: &Path, content: &str) -> Result<(), Box<dyn Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::read_to_string(path).ok().as_deref() != Some(content) {
        fs::write(path, content)?;
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let spec_path = PathBuf::from("spec/camera.nve.rs");
    println!("cargo:rerun-if-changed={}", spec_path.display());
    println!("cargo:rerun-if-changed=src/policy.rs");

    let spec = nve_codegen::parse_hybrid_rust_spec_file(&spec_path)?;
    let files = nve_codegen::generate_hybrid_rust(&spec)?;
    let [file] = files.as_slice() else {
        return Err(format!("expected 1 generated Rust file, got {}", files.len()).into());
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let out_path = out_dir.join("camera_hybrid.generated.rs");
    write_if_changed(&out_path, &file.content)?;

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" || target_os == "ios" {
        // Generate the 4 pure-C11 ABI/wire headers into `OUT_DIR/nve_inc/` so Cargo builds are
        // completely self-contained even before `nve codegen abi` is run on a clean clone.
        let inc_dir = out_dir.join("nve_inc");
        let host_api_h = PathBuf::from("../../core/host-cxx/include/nve/host/api.h");
        println!("cargo:rerun-if-changed={}", host_api_h.display());
        write_if_changed(
            &inc_dir.join("nve/host/api.h"),
            &fs::read_to_string(&host_api_h)?,
        )?;
        let mut wrote = 0usize;
        for abi_file in nve_codegen::generate_abi_files()? {
            let name = Path::new(&abi_file.relative_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if matches!(name, "nve_abi.generated.h" | "nve_wire_c11.generated.h") {
                write_if_changed(&inc_dir.join("nve/generated").join(name), &abi_file.content)?;
                wrote += 1;
            }
        }
        for hdr in nve_codegen::generate_hybrid_cpp(&spec)? {
            let name = Path::new(&hdr.relative_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if matches!(
                name,
                "CameraHybridAbi.generated.h" | "CameraHybridWire.generated.h"
            ) {
                write_if_changed(&inc_dir.join("nve/camera").join(name), &hdr.content)?;
                wrote += 1;
            }
        }
        let direct_spec = nve_codegen::DirectSpec {
            spec_rel: "packages/modules/camera/spec/camera.nve.rs".to_owned(),
            path: spec_path.clone(),
            cap_dir: "camera".to_owned(),
            stem: "camera".to_owned(),
            swift_target: "NveCameraApple".to_owned(),
        };
        for pol in nve_codegen::generate_policy_files(
            &[&camera_policy::CAMERA_POLICY],
            &[direct_spec],
        )? {
            let name = Path::new(&pol.relative_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if name == "nve_camera_policy.generated.h" {
                write_if_changed(&inc_dir.join("nve/camera").join(name), &pol.content)?;
                wrote += 1;
            }
        }
        if wrote != 5 {
            return Err(format!(
                "expected 5 generated C11 headers for NveCameraAppleCore, wrote {wrote}"
            )
            .into());
        }

        let core_dir = PathBuf::from("apple/Sources/NveCameraAppleCore");
        let headers = [
            "apple/Sources/NveCameraAppleCore/include/nve_camera_apple_core.h",
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_internal.h",
        ];
        for h in headers {
            println!("cargo:rerun-if-changed={h}");
        }

        let sources = [
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_ops.m",
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_discovery.m",
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_format.m",
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_session.m",
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_controls.m",
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_preview.m",
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_photo.m",
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_recorder.m",
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_recorder_api.m",
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_frame.m",
        ];

        let mut build = cc::Build::new();
        for src in sources {
            println!("cargo:rerun-if-changed={src}");
            build.file(src);
        }
        build
            .include(core_dir.join("include"))
            .include(&core_dir)
            .include(&inc_dir)
            .define("NVE_CAMERA_APPLE_RUST_BUILD", "1")
            .flag("-std=c11")
            .flag("-fobjc-arc")
            .flag("-Wall")
            .flag("-Wextra")
            .flag("-Werror")
            .compile("nve_camera_apple_core");

        for fw in [
            "Foundation",
            "AVFoundation",
            "CoreMedia",
            "CoreVideo",
            "ImageIO",
            "QuartzCore",
            "VideoToolbox",
        ] {
            println!("cargo:rustc-link-lib=framework={fw}");
        }
        if target_os == "macos" {
            println!("cargo:rustc-link-lib=framework=AppKit");
        } else {
            println!("cargo:rustc-link-lib=framework=UIKit");
        }
    }

    Ok(())
}
