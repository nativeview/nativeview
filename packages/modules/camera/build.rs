use std::env;
use std::error::Error;
use std::path::PathBuf;

fn require_generated_headers() -> Result<(PathBuf, PathBuf, PathBuf), Box<dyn Error>> {
    let host_cxx_inc = nativeview_module_build::core_include_dir().to_path_buf();
    let camera_cxx_inc = PathBuf::from("cxx/include");
    let media_fit_inc = env::var_os("DEP_NV_MEDIA_FIT_INCLUDE")
        .map(PathBuf::from)
        .ok_or("DEP_NV_MEDIA_FIT_INCLUDE not set by nativeview-media-fit")?;
    let required = [
        host_cxx_inc.join("nv/host/api.h"),
        host_cxx_inc.join("nv/generated/nv_abi.generated.h"),
        host_cxx_inc.join("nv/generated/nv_wire_c11.generated.h"),
        camera_cxx_inc.join("nv/camera/CameraHybridAbi.generated.h"),
        camera_cxx_inc.join("nv/camera/CameraHybridWire.generated.h"),
        camera_cxx_inc.join("nv/camera/nv_camera_policy.generated.h"),
        media_fit_inc.join("nv/media_fit/placement_c.h"),
    ];
    nativeview_module_build::require_headers(&required)?;
    Ok((host_cxx_inc, camera_cxx_inc, media_fit_inc))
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
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    println!("cargo:rerun-if-changed=src/policy.rs");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");

    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return Ok(());
    }

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" || target_os == "ios" {
        let (host_cxx_inc, camera_cxx_inc, media_fit_inc) = require_generated_headers()?;
        let core_dir = PathBuf::from("apple/Sources/NativeViewCameraAppleCore");
        for h in [
            "apple/Sources/NativeViewCameraAppleCore/include/nv/camera/apple/core.h",
            "apple/Sources/NativeViewCameraAppleCore/internal.h",
            "apple/Sources/NativeViewCameraAppleCore/internal_rust_syms.h",
        ] {
            println!("cargo:rerun-if-changed={h}");
        }

        let sources = [
            "apple/Sources/NativeViewCameraAppleCore/ops.m",
            "apple/Sources/NativeViewCameraAppleCore/sink.m",
            "apple/Sources/NativeViewCameraAppleCore/continuity.m",
            "apple/Sources/NativeViewCameraAppleCore/effects.m",
            "apple/Sources/NativeViewCameraAppleCore/discovery.m",
            "apple/Sources/NativeViewCameraAppleCore/format.m",
            "apple/Sources/NativeViewCameraAppleCore/session.m",
            "apple/Sources/NativeViewCameraAppleCore/session_events.m",
            "apple/Sources/NativeViewCameraAppleCore/barcode.m",
            "apple/Sources/NativeViewCameraAppleCore/controls.m",
            "apple/Sources/NativeViewCameraAppleCore/preview.m",
            "apple/Sources/NativeViewCameraAppleCore/photo.m",
            "apple/Sources/NativeViewCameraAppleCore/photo_exif.m",
            "apple/Sources/NativeViewCameraAppleCore/snapshot.m",
            "apple/Sources/NativeViewCameraAppleCore/recorder.m",
            "apple/Sources/NativeViewCameraAppleCore/recorder_api.m",
            "apple/Sources/NativeViewCameraAppleCore/frame.m",
            "apple/Sources/NativeViewCameraAppleCore/unsupported.m",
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
            .include(&media_fit_inc)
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
        let (host_cxx_inc, camera_cxx_inc, media_fit_inc) = require_generated_headers()?;
        let core_dir = PathBuf::from("windows");
        for h in [
            "windows/include/nv/camera/windows/core.h",
            "windows/internal.h",
        ] {
            println!("cargo:rerun-if-changed={h}");
        }

        let sources = [
            "windows/logic.c",
            "windows/core_state.c",
            "windows/ops.c",
            "windows/discovery.c",
            "windows/d3d11.c",
            "windows/frame.c",
            "windows/format.c",
            "windows/session.c",
            "windows/controls.c",
            "windows/capture.c",
            "windows/recorder.c",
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
            .include(&media_fit_inc)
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
            "user32",
        ] {
            println!("cargo:rustc-link-lib={lib}");
        }
    } else if target_os == "linux" {
        let (host_cxx_inc, camera_cxx_inc, media_fit_inc) = require_generated_headers()?;
        let core_dir = PathBuf::from("linux");
        for h in [
            "linux/include/nv/camera/linux/core.h",
            "linux/include/nv/camera/linux/logic.h",
            "linux/internal.h",
        ] {
            println!("cargo:rerun-if-changed={h}");
        }
        let sources = [
            "linux/logic.c",
            "linux/policy.c",
            "linux/discovery.c",
            "linux/ops.c",
            "linux/session.c",
            "linux/frame.c",
            "linux/controls.c",
            "linux/portal.c",
            "linux/pipewire_discovery.c",
            "linux/pipewire.c",
            "linux/v4l2.c",
            "linux/v4l2_controls.c",
            "linux/jpeg.c",
            "linux/capture.c",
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
            .include(&media_fit_inc)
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
