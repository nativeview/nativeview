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

/// Emits the 5 pure-C11 ABI/wire/policy headers into `out_dir/nve_inc/` so Cargo builds of
/// Apple, Windows, and Linux camera cores are self-contained even before `nve codegen abi` runs.
fn emit_c11_headers(
    out_dir: &Path,
    spec_path: &Path,
    spec: &nve_codegen::HybridFileSpec,
) -> Result<PathBuf, Box<dyn Error>> {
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
    for hdr in nve_codegen::generate_hybrid_cpp(spec)? {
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
        path: spec_path.to_path_buf(),
        cap_dir: "camera".to_owned(),
        stem: "camera".to_owned(),
        swift_target: "NveCameraApple".to_owned(),
    };
    for pol in
        nve_codegen::generate_policy_files(&[&camera_policy::CAMERA_POLICY], &[direct_spec])?
    {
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
        return Err(format!("expected 5 generated C11 headers for camera core, wrote {wrote}").into());
    }
    Ok(inc_dir)
}

fn apply_pkg_config(
    build: &mut cc::Build,
    pkg: &str,
    define_name: &str,
    link_tokens: &mut Vec<String>,
) {
    if let Some((cflags, libs)) = nve_codegen::probe_pkg_config(pkg) {
        build.define(define_name, "1");
        let mut iter = cflags.into_iter();
        while let Some(token) = iter.next() {
            if token == "-I" {
                if let Some(dir) = iter.next() {
                    build.flag("-isystem").flag(&dir);
                }
            } else if let Some(dir) = token.strip_prefix("-I") {
                build.flag("-isystem").flag(dir);
            } else if token == "-isystem" {
                if let Some(dir) = iter.next() {
                    build.flag("-isystem").flag(&dir);
                }
            } else if token == "-pthread" {
                build.flag("-pthread");
            } else if let Some(def) = token.strip_prefix("-D") {
                if let Some((k, v)) = def.split_once('=') {
                    build.define(k, v);
                } else {
                    build.define(def, None);
                }
            }
        }
        link_tokens.extend(libs);
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let spec_path = PathBuf::from("spec/camera.nve.rs");
    println!("cargo:rerun-if-changed={}", spec_path.display());
    println!("cargo:rerun-if-changed=src/policy.rs");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");

    let spec = nve_codegen::parse_hybrid_rust_spec_file(&spec_path)?;
    let files = nve_codegen::generate_hybrid_rust(&spec)?;
    let [file] = files.as_slice() else {
        return Err(format!("expected 1 generated Rust file, got {}", files.len()).into());
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let out_path = out_dir.join("camera_hybrid.generated.rs");
    write_if_changed(&out_path, &file.content)?;

    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return Ok(());
    }

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" || target_os == "ios" {
        let inc_dir = emit_c11_headers(&out_dir, &spec_path, &spec)?;
        let core_dir = PathBuf::from("apple/Sources/NveCameraAppleCore");
        for h in [
            "apple/Sources/NveCameraAppleCore/include/nve_camera_apple_core.h",
            "apple/Sources/NveCameraAppleCore/nve_camera_apple_internal.h",
        ] {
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
    } else if target_os == "windows" {
        let inc_dir = emit_c11_headers(&out_dir, &spec_path, &spec)?;
        let core_dir = PathBuf::from("windows");
        for h in [
            "windows/include/nve_camera_win_core.h",
            "windows/nve_camera_win_internal.h",
        ] {
            println!("cargo:rerun-if-changed={h}");
        }

        let sources = [
            "windows/nve_camera_win_logic.c",
            "windows/nve_camera_win_core_state.c",
            "windows/nve_camera_win_ops.c",
            "windows/nve_camera_win_discovery.c",
            "windows/nve_camera_win_d3d11.c",
            "windows/nve_camera_win_frame.c",
            "windows/nve_camera_win_session.c",
            "windows/nve_camera_win_controls.c",
            "windows/nve_camera_win_capture.c",
            "windows/nve_camera_win_recorder.c",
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
            .define("NVE_CAMERA_WIN_RUST_BUILD", "1");
        if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            build
                .define("_CRT_SECURE_NO_WARNINGS", "1")
                .flag("/std:c11")
                .flag("/W4")
                .flag("/WX")
                .flag("/utf-8");
        } else {
            build
                .flag("-std=c11")
                .flag("-Wall")
                .flag("-Wextra")
                .flag("-Werror");
        }
        build.compile("nve_camera_win_core");

        for lib in [
            "mf",
            "mfplat",
            "mfreadwrite",
            "mfuuid",
            "d3d11",
            "dxgi",
            "dxguid",
            "ole32",
            "oleaut32",
            "uuid",
            "shlwapi",
            "propsys",
            "windowscodecs",
            "strmiids",
            "advapi32",
        ] {
            println!("cargo:rustc-link-lib={lib}");
        }
    } else if target_os == "linux" {
        let inc_dir = emit_c11_headers(&out_dir, &spec_path, &spec)?;
        let core_dir = PathBuf::from("linux");
        for h in [
            "linux/include/nve_camera_linux_core.h",
            "linux/include/nve_camera_linux_logic.h",
            "linux/nve_camera_linux_internal.h",
        ] {
            println!("cargo:rerun-if-changed={h}");
        }
        let sources = [
            "linux/nve_camera_linux_logic.c",
            "linux/nve_camera_linux_policy.c",
            "linux/nve_camera_linux_discovery.c",
            "linux/nve_camera_linux_ops.c",
            "linux/nve_camera_linux_frame.c",
            "linux/nve_camera_linux_controls.c",
            "linux/nve_camera_linux_portal.c",
            "linux/nve_camera_linux_pipewire_discovery.c",
            "linux/nve_camera_linux_pipewire.c",
            "linux/nve_camera_linux_v4l2.c",
            "linux/nve_camera_linux_v4l2_controls.c",
            "linux/nve_camera_linux_jpeg.c",
            "linux/nve_camera_linux_capture.c",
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
            .define("NVE_CAMERA_LINUX_RUST_BUILD", "1")
            .flag("-std=gnu11")
            .flag("-Wall")
            .flag("-Wextra")
            .flag("-Werror");

        let mut link_tokens = Vec::new();
        let host = env::var("HOST").unwrap_or_default();
        let target = env::var("TARGET").unwrap_or_default();
        if host == target {
            apply_pkg_config(
                &mut build,
                "libpipewire-0.3",
                "NVE_CAMERA_LINUX_HAS_PIPEWIRE",
                &mut link_tokens,
            );
            apply_pkg_config(
                &mut build,
                "gio-2.0",
                "NVE_CAMERA_LINUX_HAS_GIO",
                &mut link_tokens,
            );
        }

        build.compile("nve_camera_linux_core");
        for token in link_tokens {
            if let Some(lib) = token.strip_prefix("-l") {
                println!("cargo:rustc-link-lib={lib}");
            } else if let Some(dir) = token.strip_prefix("-L") {
                println!("cargo:rustc-link-search=native={dir}");
            }
        }
        println!("cargo:rustc-link-lib=pthread");
        println!("cargo:rustc-link-lib=m");
    }

    Ok(())
}
