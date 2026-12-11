//! End-to-end pure-C11 hybrid wire codec (`nv_wire_c11.generated.h` + `<Stem>HybridWire.generated.h`)
//! compiler checks across all discovered module specs and live bit-for-bit Rust <-> C11 round-trip
//! + adversarial ASan/UBSan tests on `packages/modules/camera/spec/camera.nv.rs`.

use crate::common;

use std::path::PathBuf;
use std::process::Command;

use nativeview_codegen::{
    HybridTarget, discover_direct_specs, generate_hybrid_target, parse_hybrid_rust_spec_file,
};

fn scratch_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_c11_wire_{label}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

#[test]
fn all_discovered_module_wire_headers_compile_c11_objc_and_cpp20() {
    if !common::require_tool("clang") || !common::require_tool("clang++") {
        return;
    }
    let dir = scratch_dir("all_modules");
    let inc = dir.join("include");
    common::write_generated_c_abi_headers(&inc);
    assert!(
        inc.join("nv/generated/nv_wire_c11.generated.h").is_file(),
        "generate_all_abi_files must emit nv_wire_c11.generated.h"
    );

    let specs = discover_direct_specs(&common::workspace_root()).expect("discover module specs");
    assert!(specs.len() >= 9, "expected all >= 9 module specs, found {}", specs.len());

    for ds in &specs {
        let parsed = parse_hybrid_rust_spec_file(&ds.path).expect("parse module spec");
        let out = generate_hybrid_target(&parsed, HybridTarget::Cpp).expect("generate C/C++");
        let mod_inc = dir.join("mods").join(&ds.stem);
        let mod_hdr_dir = mod_inc.join("nv").join(&ds.stem);
        std::fs::create_dir_all(&mod_hdr_dir).expect("mkdir mod hdrs");
        out.write_to_dir(&mod_hdr_dir).expect("write module headers");

        let stem = parsed.stem_pascal();
        let rel_wire = format!("nv/{}/{stem}HybridWire.generated.h", ds.stem);
        assert!(mod_inc.join(&rel_wire).is_file(), "missing {rel_wire}");

        let c_tu = dir.join(format!("{}_check.c", ds.stem));
        std::fs::write(&c_tu, format!("#include <{rel_wire}>\nint main(void) {{ return 0; }}\n"))
            .expect("write C TU");
        let c_out = Command::new("clang")
            .args([
                "-std=c11",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-pedantic",
                "-Wstrict-prototypes",
                "-Wconversion",
                "-Wsign-conversion",
                "-Wshadow",
                "-fsyntax-only",
            ])
            .arg(format!("-I{}", inc.display()))
            .arg(format!("-I{}", mod_inc.display()))
            .arg(&c_tu)
            .output()
            .expect("run clang -std=c11");
        assert!(
            c_out.status.success(),
            "C11 compile failed for {rel_wire}:\n{}",
            String::from_utf8_lossy(&c_out.stderr)
        );

        let cpp_tu = dir.join(format!("{}_check.cpp", ds.stem));
        std::fs::write(&cpp_tu, format!("#include <{rel_wire}>\nint main() {{ return 0; }}\n"))
            .expect("write C++ TU");
        let cpp_out = Command::new("clang++")
            .args(["-std=c++20", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
            .arg(format!("-I{}", inc.display()))
            .arg(format!("-I{}", mod_inc.display()))
            .arg(&cpp_tu)
            .output()
            .expect("run clang++ -std=c++20");
        assert!(
            cpp_out.status.success(),
            "C++20 compile failed for {rel_wire}:\n{}",
            String::from_utf8_lossy(&cpp_out.stderr)
        );

        if cfg!(target_os = "macos") {
            let m_tu = dir.join(format!("{}_check.m", ds.stem));
            std::fs::write(
                &m_tu,
                format!("#import <Foundation/Foundation.h>\n#include <{rel_wire}>\nint main(void) {{ return 0; }}\n"),
            )
            .expect("write ObjC TU");
            let m_out = Command::new("clang")
                .args([
                    "-x",
                    "objective-c",
                    "-fobjc-arc",
                    "-Wstrict-prototypes",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-fsyntax-only",
                ])
                .arg(format!("-I{}", inc.display()))
                .arg(format!("-I{}", mod_inc.display()))
                .arg(&m_tu)
                .output()
                .expect("run clang -x objective-c");
            assert!(
                m_out.status.success(),
                "Objective-C ARC compile failed for {rel_wire}:\n{}",
                String::from_utf8_lossy(&m_out.stderr)
            );
        }
    }

    if cfg!(target_os = "macos") {
        // Also compile-check all real `packages/modules/*/cxx/include/module.modulemap` files with `-fmodules`.
        let ws = common::workspace_root();
        let host_cxx_inc = ws.join("packages/core/host-cxx/include");
        let host_swift_inc = ws.join("packages/core/host-swift/Sources/CNvAbi/include");
        let mod_cache = dir.join("clang_mod_cache");
        std::fs::create_dir_all(&mod_cache).expect("mkdir clang_mod_cache");

        for ds in &specs {
            let cap_root = ws.join("packages/modules").join(&ds.cap_dir);
            let mod_cxx_inc = cap_root.join("cxx/include");
            if !mod_cxx_inc.join("module.modulemap").is_file() {
                continue;
            }
            let parsed = parse_hybrid_rust_spec_file(&ds.path).expect("parse module spec");
            let mod_name = format!("{}HybridAbi", parsed.stem_pascal());
            let tu = dir.join(format!("{}_fmodules.m", ds.stem));
            std::fs::write(&tu, format!("@import CNvAbi;\n@import {mod_name};\n"))
                .expect("write fmodules TU");
            let out = Command::new("clang")
                .args([
                    "-x",
                    "objective-c",
                    "-fobjc-arc",
                    "-fmodules",
                    "-Wstrict-prototypes",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-fsyntax-only",
                ])
                .arg(format!("-fmodules-cache-path={}", mod_cache.display()))
                .arg(format!("-I{}", host_cxx_inc.display()))
                .arg(format!("-I{}", mod_cxx_inc.display()))
                .arg(&tu)
                .output()
                .expect("run clang -fmodules cxx/include");
            assert!(
                out.status.success(),
                "Clang -fmodules failed for {mod_name} via cxx/include:\n{}",
                String::from_utf8_lossy(&out.stderr)
            );

            let apple_inc = cap_root.join(format!("apple/Sources/{mod_name}/include"));
            if apple_inc.join("module.modulemap").is_file() {
                let apple_out = Command::new("clang")
                    .args([
                        "-x",
                        "objective-c",
                        "-fobjc-arc",
                        "-fmodules",
                        "-Wstrict-prototypes",
                        "-Wall",
                        "-Wextra",
                        "-Werror",
                        "-fsyntax-only",
                    ])
                    .arg(format!("-fmodules-cache-path={}", mod_cache.display()))
                    .arg(format!("-I{}", host_swift_inc.display()))
                    .arg(format!("-I{}", apple_inc.display()))
                    .arg(&tu)
                    .output()
                    .expect("run clang -fmodules apple extern");
                assert!(
                    apple_out.status.success(),
                    "Clang -fmodules failed for {mod_name} via apple extern modulemap:\n{}",
                    String::from_utf8_lossy(&apple_out.stderr)
                );
            }
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn camera_c11_rust_byte_identical_roundtrip_and_adversarial() {
    if !common::require_tool("clang") {
        return;
    }
    let dir = scratch_dir("camera_rust_c11");
    let inc = dir.join("include");
    common::write_generated_c_abi_headers(&inc);

    let spec_path = common::workspace_root().join("packages/modules/camera/src/spec.rs");
    let spec = parse_hybrid_rust_spec_file(&spec_path).expect("parse camera/src/spec.rs");
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("rust codegen");
    let cpp_out = generate_hybrid_target(&spec, HybridTarget::Cpp).expect("cpp codegen");
    rust_out.write_to_dir(&dir).expect("write rust");
    cpp_out.write_to_dir(&dir).expect("write c/cpp");

    // Build generated Rust camera bindings as rlib, then build a Rust staticlib exposing
    // canonical Rust-encoded bytes and Rust decode verifiers across C ABI.
    let rustc = common::rustc::Rustc::locate();
    let cam_wrapper = dir.join("camera_hybrid_wrapper.rs");
    std::fs::write(
        &cam_wrapper,
        "include!(\"camera_hybrid.generated.rs\");\npub struct CameraRules;\nimpl CameraContract for CameraRules {}\n",
    )
    .expect("write camera hybrid wrapper");
    let cam_rlib = rustc.build_lib(&dir, "camera_hybrid", &cam_wrapper);

    let rust_bridge = dir.join("rust_bridge.rs");
    std::fs::write(&rust_bridge, RUST_BRIDGE_SRC).expect("write rust bridge");
    let rust_lib = dir.join("libcamera_rust_bridge.a");
    rustc.build(
        &dir,
        &["--crate-type=staticlib", "--crate-name=camera_rust_bridge"],
        &[("camera_hybrid", &cam_rlib)],
        &rust_bridge,
        &rust_lib,
    );

    let c_driver = dir.join("c11_rust_parity.c");
    std::fs::write(&c_driver, C11_PARITY_DRIVER_SRC).expect("write C11 driver");
    let exe = dir.join(if cfg!(windows) { "c11_rust_parity.exe" } else { "c11_rust_parity" });

    // Probe ASan/UBSan availability before linking with Rust staticlib.
    let mut cmd = Command::new("clang");
    cmd.args([
        "-std=c11",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-pedantic",
        "-Wconversion",
        "-Wsign-conversion",
        "-Wshadow",
    ]);
    if cfg!(any(target_os = "macos", target_os = "linux")) {
        cmd.args(["-fsanitize=address,undefined", "-fno-sanitize-recover=all"]);
    }
    cmd.arg(format!("-I{}", inc.display()))
        .arg(format!("-I{}", dir.display()))
        .arg(&c_driver)
        .arg(&rust_lib)
        .arg("-o")
        .arg(&exe);
    if cfg!(target_os = "linux") {
        cmd.args(["-lpthread", "-ldl", "-lm"]);
    } else if cfg!(target_os = "macos") {
        cmd.args(["-framework", "Security", "-framework", "CoreFoundation"]);
    }
    let build = cmd.output().expect("compile C11 + Rust staticlib parity harness");
    assert!(
        build.status.success(),
        "C11+Rust parity compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );

    let run = Command::new(&exe).output().expect("run C11+Rust parity harness");
    assert!(
        run.status.success(),
        "C11+Rust parity harness failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

const RUST_BRIDGE_SRC: &str = r#"
use camera_hybrid::*;
use nativeview_abi::codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode};

fn write_out(src: &[u8], out_ptr: *mut u8, cap: usize) -> usize {
    assert!(src.len() <= cap, "buffer too small: {} > {cap}", src.len());
    unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), out_ptr, src.len()) };
    src.len()
}

fn sample_session_config() -> CameraSessionConfig {
    CameraSessionConfig {
        device_id: "cam-wide-é".to_owned(),
        position: CameraPosition::Back,
        lens_kind: CameraLensKind::UltraWide,
        format_id: Some(77),
        constraints: vec![
            CameraConstraint {
                kind: CameraConstraintKind::VideoResolution,
                target_width: 3840,
                target_height: 2160,
                target_fps: 60.0,
                target_bool: true,
                stabilization: CameraStabilizationMode::Cinematic,
            },
            CameraConstraint {
                kind: CameraConstraintKind::VideoHdr,
                target_width: 0,
                target_height: 0,
                target_fps: 30.0,
                target_bool: false,
                stabilization: CameraStabilizationMode::Off,
            },
        ],
        enable_photo: true,
        enable_video: true,
        enable_audio: false,
        enable_frame_processor: true,
        target_fps: 60.0,
        zoom: 1.75,
        torch: CameraTorchMode::Auto,
        stabilization: CameraStabilizationMode::Standard,
        active: true,
        enable_hdr: true,
        enable_multi_cam: true,
        photo_quality_prioritization: CameraPhotoQualityPrioritization::Quality,
        max_photo_dimensions: Some(CameraDimensions {
            width: 3024,
            height: 2268,
        }),
        barcode_scan: BarcodeScanConfig {
            enabled: true,
            formats: vec![
                BarcodeFormat::Qr,
                BarcodeFormat::Code128,
            ],
            throttle_ms: 250,
        },
    }
}

fn sample_devices() -> Vec<CameraDeviceInfo> {
    vec![CameraDeviceInfo {
        id: "dev-back-0".to_owned(),
        name: "Back Wide 📷".to_owned(),
        position: CameraPosition::Back,
        lens_kind: CameraLensKind::Triple,
        has_flash: true,
        has_torch: true,
        is_multi_cam: true,
        min_zoom: 0.5,
        max_zoom: 15.0,
        neutral_zoom: 1.0,
        min_exposure_bias: -2.5,
        max_exposure_bias: 2.5,
        sensor_orientation_deg: 90,
        min_iso: 50.0,
        max_iso: 6400.0,
        min_exposure_duration_ns: 100_000,
        max_exposure_duration_ns: 500_000_000,
        supports_manual_3a: true,
        supports_wb_gains: true,
        supports_raw: true,
        virtual_switch_over_zoom_factors: vec![2.0, 6.0],
    }]
}

fn sample_formats() -> Vec<CameraFormatInfo> {
    vec![CameraFormatInfo {
        format_id: 11,
        photo_width: 4032,
        photo_height: 3024,
        supported_photo_dimensions: vec![
            CameraDimensions {
                width: 1920,
                height: 1080,
            },
            CameraDimensions {
                width: 4032,
                height: 3024,
            },
        ],
        video_width: 3840,
        video_height: 2160,
        min_fps: 24.0,
        max_fps: 60.0,
        supports_video_hdr: true,
        supports_photo_hdr: true,
        supports_low_light_boost: false,
        pixel_format: CameraPixelFormatKind::Nv12,
        supported_stabilization: vec![
            CameraStabilizationMode::Off,
            CameraStabilizationMode::Standard,
            CameraStabilizationMode::Cinematic,
        ],
    }]
}

fn sample_photo_opts() -> PhotoCaptureOptions {
    PhotoCaptureOptions {
        flash: CameraFlashMode::Auto,
        quality: 95,
        enable_hdr: true,
        enable_shutter_sound: false,
        output_path: Some("/tmp/capture.jpg".to_owned()),
        format: PhotoCaptureFormat::RawPlusJpeg,
        preserve_exif: true,
    }
}

fn sample_captured_photo() -> CapturedPhoto {
    CapturedPhoto {
        file_path: "/tmp/capture.jpg".to_owned(),
        width: 4032,
        height: 3024,
        orientation_deg: 90,
        is_mirrored: true,
        timestamp_ns: 9876543210,
        raw_file_path: Some("/tmp/capture.dng".to_owned()),
        iso: 250.0,
        exposure_duration_ns: 8_333_333,
        aperture_f_number: 1.78,
        focal_length_mm: 24.0,
    }
}

fn sample_recording_opts() -> RecordingOptions {
    RecordingOptions {
        output_path: "/tmp/video.mov".to_owned(),
        enable_audio: true,
        max_duration_ms: 120000,
        max_file_size_bytes: 100_000_000,
        video_bitrate_bps: 16_000_000,
    }
}

fn sample_recorded_video() -> RecordedVideo {
    RecordedVideo {
        file_path: "/tmp/video.mov".to_owned(),
        duration_ms: 4250,
        bytes_written: 8_388_608,
        width: 3840,
        height: 2160,
        has_audio: true,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_encode_case(case_id: u32, out_ptr: *mut u8, cap: usize) -> usize {
    let mut w = ByteWriter::new();
    match case_id {
        0 => sample_session_config().encode(&mut w).unwrap(),
        1 => {
            let devs = sample_devices();
            w.put_len(devs.len()).unwrap();
            for d in &devs { d.encode(&mut w).unwrap(); }
        }
        2 => {
            let fmts = sample_formats();
            w.put_len(fmts.len()).unwrap();
            for f in &fmts { f.encode(&mut w).unwrap(); }
        }
        3 => sample_photo_opts().encode(&mut w).unwrap(),
        4 => sample_captured_photo().encode(&mut w).unwrap(),
        5 => sample_recording_opts().encode(&mut w).unwrap(),
        6 => sample_recorded_video().encode(&mut w).unwrap(),
        10..=15 => {
            let mut captured = Vec::<u8>::new();
            unsafe extern "C" fn cap_fn(
                ctx: *mut core::ffi::c_void,
                _t: nativeview_abi::SurfaceToken,
                _s: nativeview_abi::HostServiceId,
                _e: u32,
                _f: u32,
                ptr: *const u8,
                len: usize,
            ) -> i32 {
                let v = unsafe { &mut *(ctx as *mut Vec<u8>) };
                if len > 0 {
                    v.extend_from_slice(unsafe { core::slice::from_raw_parts(ptr, len) });
                }
                0
            }
            let sink = nativeview_abi::NvDirectEventSink {
                sink_ctx: (&mut captured as *mut Vec<u8>).cast(),
                emit_fn: Some(cap_fn),
            };
            let tok = nativeview_abi::SurfaceToken { surface_id: nativeview_abi::SurfaceId::from_raw_or_null(1), reload_gen: 1 };
            match case_id {
                10 => { emit_camera_device_list_changed(sink, tok); }
                11 => { emit_camera_session_state_changed(sink, tok, 9, CameraSessionState::Active); }
                12 => { emit_camera_interrupted(sink, tok, 9, CameraInterruptionReason::DeviceDisconnected); }
                13 => { emit_camera_thermal_state_changed(sink, tok, CameraThermalState::Critical); }
                14 => { emit_camera_recording_progress(sink, tok, 9, 4444, 777777); }
                15 => { emit_camera_error(sink, tok, 9, 500, "pipeline stalled"); }
                _ => unreachable!(),
            }
            return write_out(&captured, out_ptr, cap);
        }
        _ => panic!("unknown case_id {case_id}"),
    }
    write_out(w.as_slice(), out_ptr, cap)
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_verify_c11_bytes(case_id: u32, ptr: *const u8, len: usize) -> i32 {
    let bytes = if len == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(ptr, len) } };
    let ok = match case_id {
        0 => {
            let mut r = ByteReader::new(bytes);
            CameraSessionConfig::decode(&mut r).ok().filter(|v| *v == sample_session_config() && r.finish().is_ok()).is_some()
        }
        1 => {
            let mut r = ByteReader::new(bytes);
            r.read_vec(65536, 1, CameraDeviceInfo::decode).ok().filter(|v| *v == sample_devices() && r.finish().is_ok()).is_some()
        }
        2 => {
            let mut r = ByteReader::new(bytes);
            r.read_vec(65536, 1, CameraFormatInfo::decode).ok().filter(|v| *v == sample_formats() && r.finish().is_ok()).is_some()
        }
        3 => {
            let mut r = ByteReader::new(bytes);
            PhotoCaptureOptions::decode(&mut r).ok().filter(|v| *v == sample_photo_opts() && r.finish().is_ok()).is_some()
        }
        4 => {
            let mut r = ByteReader::new(bytes);
            CapturedPhoto::decode(&mut r).ok().filter(|v| *v == sample_captured_photo() && r.finish().is_ok()).is_some()
        }
        5 => {
            let mut r = ByteReader::new(bytes);
            RecordingOptions::decode(&mut r).ok().filter(|v| *v == sample_recording_opts() && r.finish().is_ok()).is_some()
        }
        6 => {
            let mut r = ByteReader::new(bytes);
            RecordedVideo::decode(&mut r).ok().filter(|v| *v == sample_recorded_video() && r.finish().is_ok()).is_some()
        }
        10 => decode_camera_device_list_changed(bytes).is_ok(),
        11 => decode_camera_session_state_changed(bytes).ok().is_some_and(|e| e.session_id == 9 && e.state == CameraSessionState::Active),
        12 => decode_camera_interrupted(bytes).ok().is_some_and(|e| e.session_id == 9 && e.reason == CameraInterruptionReason::DeviceDisconnected),
        13 => decode_camera_thermal_state_changed(bytes).ok().is_some_and(|e| e.state == CameraThermalState::Critical),
        14 => decode_camera_recording_progress(bytes).ok().is_some_and(|e| e.session_id == 9 && e.duration_ms == 4444 && e.bytes_written == 777777),
        15 => decode_camera_error(bytes).ok().is_some_and(|e| e.session_id == 9 && e.code == 500 && e.message == "pipeline stalled"),
        _ => false,
    };
    if ok { 1 } else { 0 }
}
"#;

const C11_PARITY_DRIVER_SRC: &str = r#"
#include "CameraHybridWire.generated.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern size_t rust_encode_case(uint32_t case_id, uint8_t* out_ptr, size_t cap);
extern int32_t rust_verify_c11_bytes(uint32_t case_id, const uint8_t* ptr, size_t len);

#define CHECK(expr) do { if (!(expr)) { fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #expr); abort(); } } while (0)

typedef struct Buf { uint8_t data[4096]; size_t len; } Buf;

static void sink_cb(void* ctx, const uint8_t* ptr, size_t len) {
  Buf* b = (Buf*)ctx;
  CHECK(len <= sizeof(b->data));
  b->len = len;
  if (len > 0u) memcpy(b->data, ptr, len);
}

static int32_t ev_cb(void* ctx, NvSurfaceToken t, NvHostServiceId s, uint32_t e, uint32_t f, const uint8_t* ptr, size_t len) {
  (void)t; (void)s; (void)e; (void)f;
  Buf* b = (Buf*)ctx;
  CHECK(len <= sizeof(b->data));
  b->len = len;
  if (len > 0u) memcpy(b->data, ptr, len);
  return NV_MOD_OK;
}

static void assert_parity(uint32_t case_id, const uint8_t* c11_ptr, size_t c11_len) {
  uint8_t rust_buf[4096];
  const size_t rust_len = rust_encode_case(case_id, rust_buf, sizeof(rust_buf));
  CHECK(c11_len == rust_len);
  if (c11_len > 0u) CHECK(memcmp(c11_ptr, rust_buf, c11_len) == 0);
  CHECK(rust_verify_c11_bytes(case_id, c11_ptr, c11_len) == 1);
}

int main(void) {
  NvC11WireWriter w;
  nv_c11_writer_init(&w);
  Buf buf = {0};

  /* 0: CameraSessionConfig */
  const NvHybridCameraConstraintView cs[2] = {
      {NV_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_RESOLUTION, 3840u, 2160u, 60.0f, true, NV_HYBRID_CAMERA_STABILIZATION_MODE_CINEMATIC},
      {NV_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_HDR, 0u, 0u, 30.0f, false, NV_HYBRID_CAMERA_STABILIZATION_MODE_OFF},
  };
  NvHybridCameraSessionConfigEncodeView cfg = {0};
  cfg.device_id = nv_c11_str_view("cam-wide-\xC3\xA9");
  cfg.position = NV_HYBRID_CAMERA_POSITION_BACK;
  cfg.lens_kind = NV_HYBRID_CAMERA_LENS_KIND_ULTRA_WIDE;
  cfg.has_format_id = true;
  cfg.format_id = 77u;
  cfg.constraints_ptr = cs;
  cfg.constraints_len = 2u;
  cfg.enable_photo = true;
  cfg.enable_video = true;
  cfg.enable_audio = false;
  cfg.enable_frame_processor = true;
  cfg.target_fps = 60.0f;
  cfg.zoom = 1.75f;
  cfg.torch = NV_HYBRID_CAMERA_TORCH_MODE_AUTO;
  cfg.stabilization = NV_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD;
  cfg.active = true;
  cfg.enable_hdr = true;
  cfg.enable_multi_cam = true;
  cfg.photo_quality_prioritization = NV_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_QUALITY;
  cfg.has_max_photo_dimensions = true;
  cfg.max_photo_dimensions = (NvHybridCameraDimensionsView){3024u, 2268u};
  const NvHybridBarcodeFormat bfmts[2] = {
      NV_HYBRID_BARCODE_FORMAT_QR, NV_HYBRID_BARCODE_FORMAT_CODE128};
  cfg.barcode_scan = (NvHybridBarcodeScanConfigEncodeView){true, bfmts, 2u, 250u};
  CHECK(nv_hybrid_camera_encode_camera_session_config(&w, &cfg));
  assert_parity(0u, nv_c11_writer_data(&w), nv_c11_writer_len(&w));
  /* Also decode Rust bytes in C11 + iterate constraints */
  NvHybridCameraSessionConfigDecodeView cfg_dec;
  CHECK(nv_hybrid_camera_decode_camera_session_config_exact(nv_c11_writer_data(&w), nv_c11_writer_len(&w), &cfg_dec));
  NvC11WireReader cr; uint32_t cc = 0u;
  CHECK(nv_hybrid_camera_camera_session_config_constraints_iter_init(&cfg_dec, &cr, &cc) && cc == 2u);

  /* 1: Vec<CameraDeviceInfo> */
  const float switch_zooms[2] = {2.0f, 6.0f};
  const NvHybridCameraDeviceInfoEncodeView dev = {
      nv_c11_str_view("dev-back-0"), nv_c11_str_view("Back Wide \xF0\x9F\x93\xB7"),
      NV_HYBRID_CAMERA_POSITION_BACK, NV_HYBRID_CAMERA_LENS_KIND_TRIPLE,
      true, true, true, 0.5f, 15.0f, 1.0f, -2.5f, 2.5f, 90u,
      50.0f, 6400.0f, 100000ull, 500000000ull, true, true, true, switch_zooms, 2u};
  CHECK(nv_mod_camera_list_devices_reply(&sink_cb, &buf, &dev, 1u) == NV_MOD_OK);
  assert_parity(1u, buf.data, buf.len);

  /* 2: Vec<CameraFormatInfo> */
  const NvHybridCameraDimensionsView photo_dims[2] = {{1920u, 1080u}, {4032u, 3024u}};
  const NvHybridCameraStabilizationMode stabs[3] = {
      NV_HYBRID_CAMERA_STABILIZATION_MODE_OFF,
      NV_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD,
      NV_HYBRID_CAMERA_STABILIZATION_MODE_CINEMATIC};
  const NvHybridCameraFormatInfoEncodeView fmt = {
      11u, 4032u, 3024u, 3840u, 2160u, 24.0f, 60.0f, true, true, false,
      NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12, stabs, 3u, photo_dims, 2u};
  CHECK(nv_mod_camera_list_formats_reply(&sink_cb, &buf, &fmt, 1u) == NV_MOD_OK);
  assert_parity(2u, buf.data, buf.len);

  /* 3..6: PhotoCaptureOptions, CapturedPhoto, RecordingOptions, RecordedVideo */
  nv_c11_writer_reset(&w);
  NvHybridPhotoCaptureOptionsView popts = {
      NV_HYBRID_CAMERA_FLASH_MODE_AUTO, 95u, true, false, true, nv_c11_str_view("/tmp/capture.jpg"),
      NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG, true};
  CHECK(nv_hybrid_camera_encode_photo_capture_options(&w, &popts));
  assert_parity(3u, nv_c11_writer_data(&w), nv_c11_writer_len(&w));

  nv_c11_writer_reset(&w);
  NvHybridCapturedPhotoView photo = {
      nv_c11_str_view("/tmp/capture.jpg"), 4032u, 3024u, 90u, true, 9876543210ull,
      true, nv_c11_str_view("/tmp/capture.dng"), 250.0f, 8333333ull, 1.78f, 24.0f};
  CHECK(nv_hybrid_camera_encode_captured_photo(&w, &photo));
  assert_parity(4u, nv_c11_writer_data(&w), nv_c11_writer_len(&w));

  nv_c11_writer_reset(&w);
  NvHybridRecordingOptionsView ropts = {
      nv_c11_str_view("/tmp/video.mov"), true, 120000ull, 100000000ull, 16000000u};
  CHECK(nv_hybrid_camera_encode_recording_options(&w, &ropts));
  assert_parity(5u, nv_c11_writer_data(&w), nv_c11_writer_len(&w));

  nv_c11_writer_reset(&w);
  NvHybridRecordedVideoView vid = {
      nv_c11_str_view("/tmp/video.mov"), 4250ull, 8388608ull, 3840u, 2160u, true};
  CHECK(nv_hybrid_camera_encode_recorded_video(&w, &vid));
  assert_parity(6u, nv_c11_writer_data(&w), nv_c11_writer_len(&w));

  /* 10..15: All 6 Camera events */
  NvDirectEventSink sink = {&buf, &ev_cb};
  NvSurfaceToken tok = {1u, 1u};
  CHECK(nv_mod_camera_push_device_list_changed(sink, tok) == NV_MOD_OK);
  assert_parity(10u, buf.data, buf.len);
  CHECK(nv_mod_camera_push_session_state_changed(sink, tok, 9u, NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE) == NV_MOD_OK);
  assert_parity(11u, buf.data, buf.len);
  CHECK(nv_mod_camera_push_interrupted(sink, tok, 9u, NV_HYBRID_CAMERA_INTERRUPTION_REASON_DEVICE_DISCONNECTED) == NV_MOD_OK);
  assert_parity(12u, buf.data, buf.len);
  CHECK(nv_mod_camera_push_thermal_state_changed(sink, tok, NV_HYBRID_CAMERA_THERMAL_STATE_CRITICAL) == NV_MOD_OK);
  assert_parity(13u, buf.data, buf.len);
  CHECK(nv_mod_camera_push_recording_progress(sink, tok, 9u, 4444ull, 777777ull) == NV_MOD_OK);
  assert_parity(14u, buf.data, buf.len);
  CHECK(nv_mod_camera_push_error(sink, tok, 9u, 500u, nv_c11_str_view("pipeline stalled")) == NV_MOD_OK);
  assert_parity(15u, buf.data, buf.len);

  /* Adversarial checks + > 512 B heap spill */
  NvHybridRecordedVideoView bad_vid_out;
  CHECK(!nv_hybrid_camera_decode_recorded_video_exact(nv_c11_writer_data(&w), nv_c11_writer_len(&w) - 1u, &bad_vid_out));
  const uint8_t huge[4] = {0xFFu, 0xFFu, 0xFFu, 0xFFu};
  CHECK(!nv_hybrid_camera_decode_recorded_video_exact(huge, sizeof(huge), &bad_vid_out));
  nv_c11_writer_reset(&w);
  char big[1024];
  memset(big, 'A', sizeof(big));
  NvHybridRecordedVideoView spill_vid = {{(const uint8_t*)big, sizeof(big)}, 1ull, 2ull, 3u, 4u, false};
  CHECK(nv_hybrid_camera_encode_recorded_video(&w, &spill_vid));
  CHECK(w.heap && nv_c11_writer_len(&w) > 512u);
  CHECK(nv_hybrid_camera_decode_recorded_video_exact(nv_c11_writer_data(&w), nv_c11_writer_len(&w), &bad_vid_out));
  CHECK(bad_vid_out.file_path.len == sizeof(big));
  nv_c11_writer_free(&w);
  return 0;
}
"#;
