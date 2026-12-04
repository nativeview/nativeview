use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};

fn require_generated_headers() -> Result<(PathBuf, PathBuf), Box<dyn Error>> {
    let host_cxx_inc = PathBuf::from("../../core/host-cxx/include");
    let camera_cxx_inc = PathBuf::from("cxx/include");
    let required = [
        host_cxx_inc.join("nv/host/api.h"),
        host_cxx_inc.join("nv/generated/nv_abi.generated.h"),
        host_cxx_inc.join("nv/generated/nv_wire_c11.generated.h"),
        camera_cxx_inc.join("nv/camera/CameraHybridAbi.generated.h"),
        camera_cxx_inc.join("nv/camera/CameraHybridWire.generated.h"),
        camera_cxx_inc.join("nv/camera/nv_camera_policy.generated.h"),
    ];
    for hdr in &required {
        println!("cargo:rerun-if-changed={}", hdr.display());
        if !Path::new(hdr).is_file() {
            return Err(format!(
                "missing generated C11 header `{}`; run `cargo run --locked -p nativeview-xtask -- codegen abi` first",
                hdr.display()
            )
            .into());
        }
    }
    Ok((host_cxx_inc, camera_cxx_inc))
}

fn apply_pkg_config(
    build: &mut cc::Build,
    pkg: &str,
    define_name: &str,
    link_tokens: &mut Vec<String>,
) {
    if let Some((cflags, libs)) = nativeview_module_build::probe_pkg_config(pkg) {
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
    println!("cargo:rerun-if-changed=src/spec.rs");
    println!("cargo:rerun-if-changed=src/policy.rs");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");

    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return Ok(());
    }

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" || target_os == "ios" {
        let (host_cxx_inc, camera_cxx_inc) = require_generated_headers()?;
        let core_dir = PathBuf::from("apple/Sources/NativeViewCameraAppleCore");
        for h in [
            "apple/Sources/NativeViewCameraAppleCore/include/nv_camera_apple_core.h",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_internal.h",
        ] {
            println!("cargo:rerun-if-changed={h}");
        }

        let sources = [
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_ops.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_continuity.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_effects.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_discovery.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_format.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_session.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_controls.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_preview.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_photo.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_photo_exif.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_snapshot.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_recorder.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_recorder_api.m",
            "apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_frame.m",
        ];

        let mut build = cc::Build::new();
        for src in sources {
            println!("cargo:rerun-if-changed={src}");
            build.file(src);
        }
        build
            .include(core_dir.join("include"))
            .include(&core_dir)
            .include(&host_cxx_inc)
            .include(&camera_cxx_inc)
            .define("NV_CAMERA_APPLE_RUST_BUILD", "1")
            .flag("-std=c11")
            .flag("-fobjc-arc")
            .flag("-Wall")
            .flag("-Wextra")
            .flag("-Werror")
            .compile("nv_camera_apple_core");
        nativeview_module_build::link_apple_clang_rt(&build);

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
        let (host_cxx_inc, camera_cxx_inc) = require_generated_headers()?;
        let core_dir = PathBuf::from("windows");
        for h in [
            "windows/include/nv_camera_win_core.h",
            "windows/nv_camera_win_internal.h",
        ] {
            println!("cargo:rerun-if-changed={h}");
        }

        let sources = [
            "windows/nv_camera_win_logic.c",
            "windows/nv_camera_win_core_state.c",
            "windows/nv_camera_win_ops.c",
            "windows/nv_camera_win_discovery.c",
            "windows/nv_camera_win_d3d11.c",
            "windows/nv_camera_win_frame.c",
            "windows/nv_camera_win_format.c",
            "windows/nv_camera_win_session.c",
            "windows/nv_camera_win_controls.c",
            "windows/nv_camera_win_capture.c",
            "windows/nv_camera_win_recorder.c",
        ];

        let mut build = cc::Build::new();
        for src in sources {
            println!("cargo:rerun-if-changed={src}");
            build.file(src);
        }
        build
            .include(core_dir.join("include"))
            .include(&core_dir)
            .include(&host_cxx_inc)
            .include(&camera_cxx_inc)
            .define("NV_CAMERA_WIN_RUST_BUILD", "1");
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
        build.compile("nv_camera_win_core");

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
        let (host_cxx_inc, camera_cxx_inc) = require_generated_headers()?;
        let core_dir = PathBuf::from("linux");
        for h in [
            "linux/include/nv_camera_linux_core.h",
            "linux/include/nv_camera_linux_logic.h",
            "linux/nv_camera_linux_internal.h",
        ] {
            println!("cargo:rerun-if-changed={h}");
        }
        let sources = [
            "linux/nv_camera_linux_logic.c",
            "linux/nv_camera_linux_policy.c",
            "linux/nv_camera_linux_discovery.c",
            "linux/nv_camera_linux_ops.c",
            "linux/nv_camera_linux_session.c",
            "linux/nv_camera_linux_frame.c",
            "linux/nv_camera_linux_controls.c",
            "linux/nv_camera_linux_portal.c",
            "linux/nv_camera_linux_pipewire_discovery.c",
            "linux/nv_camera_linux_pipewire.c",
            "linux/nv_camera_linux_v4l2.c",
            "linux/nv_camera_linux_v4l2_controls.c",
            "linux/nv_camera_linux_jpeg.c",
            "linux/nv_camera_linux_capture.c",
        ];

        let mut build = cc::Build::new();
        for src in sources {
            println!("cargo:rerun-if-changed={src}");
            build.file(src);
        }
        build
            .include(core_dir.join("include"))
            .include(&core_dir)
            .include(&host_cxx_inc)
            .include(&camera_cxx_inc)
            .define("NV_CAMERA_LINUX_RUST_BUILD", "1")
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
                "NV_CAMERA_LINUX_HAS_PIPEWIRE",
                &mut link_tokens,
            );
            apply_pkg_config(
                &mut build,
                "gio-unix-2.0",
                "NV_CAMERA_LINUX_HAS_GIO",
                &mut link_tokens,
            );
        }

        build.compile("nv_camera_linux_core");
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
