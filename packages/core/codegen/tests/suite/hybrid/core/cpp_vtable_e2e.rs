use super::*;

#[test]
fn real_cross_language_cpp20_calls_generated_rust_vtable_end_to_end() {
    if !common::require_tool("clang++") {
        return;
    }

    let spec = parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).unwrap();
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).unwrap();
    let cpp_out = generate_hybrid_target(&spec, HybridTarget::Cpp).unwrap();

    let dir = temp_test_dir("cross_lang_e2e");
    rust_out.write_to_dir(&dir).unwrap();
    cpp_out.write_to_dir(&dir).unwrap();

    let rustc = common::rustc::Rustc::locate();

    // 1. Compile generated `crypto_hybrid.generated.rs` as an rlib
    let hybrid_rlib = rustc.build_lib(&dir, "crypto_hybrid", &dir.join("crypto_hybrid.generated.rs"));

    // 2. Compile a Rust staticlib exporting `nv_get_interface` backed by `build_crypto_vtable` & `build_video_surface_vtable`
    let provider_rs = dir.join("provider.rs");
    std::fs::write(
        &provider_rs,
        r#"
use std::ffi::c_void;
use crypto_hybrid::*;

#[derive(Default)]
struct LiveCrypto;

impl CryptoHybrid for LiveCrypto {
    fn version(&mut self) -> String { "nv-hybrid-1.0".to_string() }
    fn add(&mut self, a: i64, b: i64) -> i64 { a + b }
    fn blake3(&mut self, data: &[u8]) -> Vec<u8> { data.iter().map(|b| b ^ 0x5A).collect() }
    fn hash_with(&mut self, algo: HashAlgorithm, data: &[u8]) -> DigestHeader {
        DigestHeader {
            algorithm: algo,
            byte_len: data.len() as u32,
            verified: true,
            anchor: FramePoint { x: 12.5, y: -4.25 },
        }
    }
    fn verify_payload(&mut self, payload: SignedPayload) -> Result<bool, String> {
        if payload.label.is_empty() {
            return Err("missing payload label".to_string());
        }
        Ok(payload.header.algorithm == HashAlgorithm::Sha256
            && payload.tags == vec!["alpha".to_string(), "beta".to_string()]
            && payload.nonce == Some(1337))
    }
    fn find_nonce(&mut self, label: &str, hint: Option<u64>) -> Option<u64> {
        hint.map(|h| h + label.len() as u64)
    }
    fn lookup_payload(&mut self, id: u32) -> Option<SignedPayload> {
        if id == 0 { return None; }
        Some(SignedPayload {
            header: DigestHeader {
                algorithm: HashAlgorithm::Blake3,
                byte_len: id * 4,
                verified: true,
                anchor: FramePoint { x: 7.0, y: 8.0 },
            },
            label: format!("rec-{id}"),
            digest: vec![0xDE, 0xAD, 0xBE, 0xEF],
            tags: vec!["fast".to_string(), "binary".to_string()],
            nonce: Some(4242),
        })
    }
    fn batch_sign(&mut self, inputs: Vec<String>, algo: HashAlgorithm) -> Result<Vec<SignedPayload>, String> {
        if inputs.is_empty() { return Err("empty batch".to_string()); }
        Ok(inputs.into_iter().map(|label| SignedPayload {
            header: DigestHeader {
                algorithm: algo,
                byte_len: label.len() as u32,
                verified: true,
                anchor: FramePoint { x: 1.0, y: 2.0 },
            },
            label,
            digest: vec![1, 2],
            tags: vec!["signed".to_string()],
            nonce: Some(1),
        }).collect())
    }
    fn inspect_dynamic(&mut self, meta: NvHybridValue) -> NvHybridValue { meta }
    fn transpose(&mut self, cursor: Cursor) -> Cursor {
        let cols = cursor.grid.first().map_or(0, Vec::len);
        let grid = (0..cols).map(|c| cursor.grid.iter().map(|row| row[c]).collect()).collect();
        Cursor {
            mark: cursor.mark + 1,
            w: cursor.w.iter().rev().copied().collect(),
            r: cursor.r.map(|s| s.to_uppercase()),
            count: cursor.count * 2,
            tag: cursor.tag.map(|v| -v),
            grid,
        }
    }
    fn reset_cache(&mut self) -> Result<(), String> { Ok(()) }
}

#[derive(Default)]
struct LiveVideo {
    props: VideoSurfaceProps,
    seek_pos: u64,
}

impl VideoSurfaceHybrid for LiveVideo {
    fn apply_props(&mut self, props: VideoSurfaceProps) { self.props = props; }
    fn seek(&mut self, position_ms: u64) { self.seek_pos = position_ms; }
    fn capture_frame(&mut self, at_point: FramePoint) -> Result<Vec<u8>, String> {
        if at_point.x < 0.0 {
            return Err("bad \u{1F600}".to_string());
        }
        if !self.props.muted || self.seek_pos != 9876 {
            return Err("unexpected view state".to_string());
        }
        let mut frame = vec![at_point.x as u8, at_point.y as u8, self.props.source_url.len() as u8];
        if let Some(focus) = self.props.focus_point {
            frame.push(focus.x as u8);
        }
        if let Some(poster) = &self.props.poster_url {
            frame.push(poster.len() as u8);
        }
        frame.extend_from_slice(&self.props.drm_key);
        for &ch in &self.props.chapters {
            frame.push(ch as u8);
        }
        Ok(frame)
    }
    fn current_metadata(&mut self) -> NvHybridValue { self.props.metadata.clone() }
}

static CRYPTO_VTABLE: NvHybridCryptoVTable = build_crypto_vtable::<LiveCrypto>();
static VIDEO_VTABLE: NvHybridVideoSurfaceVTable = build_video_surface_vtable::<LiveVideo>();

#[unsafe(no_mangle)]
pub extern "C" fn nv_get_interface(interface_id: u32) -> *const c_void {
    match interface_id {
        NV_HYBRID_CRYPTO_INTERFACE_ID => (&CRYPTO_VTABLE as *const NvHybridCryptoVTable).cast(),
        NV_HYBRID_VIDEO_SURFACE_INTERFACE_ID => (&VIDEO_VTABLE as *const NvHybridVideoSurfaceVTable).cast(),
        _ => std::ptr::null(),
    }
}
"#,
    )
    .unwrap();

    let staticlib = dir.join("liblive_provider.a");
    rustc.build(
        &dir,
        &["--crate-type=staticlib"],
        &[("crypto_hybrid", &hybrid_rlib)],
        &provider_rs,
        &staticlib,
    );

    // 3. Compile & link a real C++20 executable calling into the Rust staticlib via generated C++20 clients!
    let cpp_main = dir.join("main.cpp");
    std::fs::write(
        &cpp_main,
        r#"
#include <cassert>
#include <stdexcept>
#include "CryptoHybridSpec.generated.hpp"

int main() {
  using namespace nv::hybrid;
  auto crypto = CryptoClient::resolve(&nv_get_interface);
  assert(crypto.version() == "nv-hybrid-1.0");
  assert(crypto.add(19, 23) == 42);

  std::vector<uint8_t> input{0x10, 0x20, 0x30};
  auto hashed = crypto.blake3(input);
  assert(hashed.size() == 3 && hashed[0] == 0x4A && hashed[1] == 0x7A && hashed[2] == 0x6A);

  auto hdr = crypto.hashWith(HashAlgorithm::Sha512, input);
  assert(hdr.algorithm == HashAlgorithm::Sha512);
  assert(hdr.byteLen == 3u);
  assert(hdr.verified == true);
  assert(hdr.anchor.x == 12.5f && hdr.anchor.y == -4.25f);

  auto nonce_some = crypto.findNonce("hello", 100u);
  assert(nonce_some.has_value() && *nonce_some == 105u);
  assert(!crypto.findNonce("hello", std::nullopt).has_value());

  SignedPayload p;
  p.header = DigestHeader{HashAlgorithm::Sha256, 8u, true, FramePoint{1.0f, 2.0f}};
  p.label = "ok";
  p.digest = {1, 2, 3};
  p.tags = {"alpha", "beta"};
  p.nonce = 1337u;
  assert(crypto.verifyPayload(p) == true);

  bool caught = false;
  try {
    SignedPayload bad;
    (void)crypto.verifyPayload(bad);
  } catch (const std::runtime_error& e) {
    caught = std::string(e.what()) == "missing payload label";
  }
  assert(caught);

  assert(!crypto.lookupPayload(0).has_value());
  auto found = crypto.lookupPayload(7);
  assert(found.has_value());
  assert(found->header.algorithm == HashAlgorithm::Blake3);
  assert(found->header.byteLen == 28u);
  assert(found->label == "rec-7");
  assert(found->digest.size() == 4 && found->digest[0] == 0xDE && found->digest[3] == 0xEF);
  assert(found->tags.size() == 2 && found->tags[0] == "fast" && found->tags[1] == "binary");
  assert(found->nonce.has_value() && *found->nonce == 4242u);

  auto batch = crypto.batchSign({"one", "two"}, HashAlgorithm::Sha256);
  assert(batch.size() == 2 && batch[0].label == "one" && batch[1].label == "two");
  crypto.resetCache();

  auto video = VideoSurfaceClient::resolve(&nv_get_interface);
  VideoSurfaceProps props;
  props.sourceUrl = "https://nv.dev/clips.mp4";
  props.muted = true;
  props.quality = VideoQuality::Uhd4k;
  video.setProps(props);
  video.seek(9876u);
  auto frame = video.captureFrame(FramePoint{5.0f, 9.0f});
  assert(frame.size() == 3 && frame[0] == 5 && frame[1] == 9 && frame[2] == 24);
  // A dynamic value crosses as an `NvValue` tree and comes back byte-identical.
  BinWriter dw;
  const auto dmap = dw.begin_map(2);
  dw.write_map_key("k");
  const auto darr = dw.begin_array(3);
  dw.write_i64(1);
  dw.write_str("x");
  dw.write_null();
  dw.end(darr);
  dw.write_map_key("f");
  dw.write_f64(2.5);
  dw.end(dmap);
  const auto meta = DynamicValue::from_bytes(dw.bytes());
  assert(meta.has_value());
  assert(crypto.inspectDynamic(*meta) == *meta);

  // Absent non-direct options cross as `Null`; present ones, `Bytes`, `Vec`, and `NvValue`
  // props round-trip losslessly (nested `NvValue` is never double-wrapped as `Bytes`).
  props.posterUrl = "p.png";
  props.focusPoint = FramePoint{7.0f, 0.0f};
  props.drmKey = {0xAA, 0xBB};
  props.chapters = {10, 20, 30};
  props.metadata = *meta;
  video.setProps(props);
  frame = video.captureFrame(FramePoint{5.0f, 9.0f});
  assert(frame.size() == 10 && frame[3] == 7 && frame[4] == 5);
  assert(frame[5] == 0xAA && frame[6] == 0xBB && frame[7] == 10 && frame[8] == 20 && frame[9] == 30);
  assert(video.currentMetadata() == *meta);
  props.posterUrl = std::nullopt;
  props.focusPoint = std::nullopt;
  props.drmKey.clear();
  props.chapters.clear();
  props.metadata = DynamicValue{};
  video.setProps(props);
  assert(video.captureFrame(FramePoint{5.0f, 9.0f}).size() == 3);
  assert(video.currentMetadata().is_null());

  // Field names shadowing codec names (`w`, `mark`, `r`, `count`), two `Option`s, and a nested sequence.
  Cursor cursor;
  cursor.mark = 1u;
  cursor.w = {1, 2, 3};
  cursor.r = "ab";
  cursor.count = 4u;
  cursor.tag = 42;
  cursor.grid = {{1, 2, 3}, {4, 5, 6}};
  const Cursor t = crypto.transpose(cursor);
  assert(t.mark == 2u && t.count == 8u && t.r == std::optional<std::string>("AB"));
  assert(t.tag == std::optional<int32_t>(-42));
  assert((t.w == std::vector<uint8_t>{3, 2, 1}));
  assert((t.grid == std::vector<std::vector<int32_t>>{{1, 4}, {2, 5}, {3, 6}}));

  // Invalid UTF-8 never crosses the ABI: the encoding fails before the call.
  bool utf8_caught = false;
  try {
    (void)crypto.batchSign({"\xff"}, HashAlgorithm::Sha256);
  } catch (const std::runtime_error& e) {
    utf8_caught = std::string(e.what()).find("InvalidUtf8") != std::string::npos;
  }
  assert(utf8_caught);
  return 0;
}
"#,
    )
    .unwrap();

    common::write_generated_c_abi_headers(&dir);
    let cpp_bin = dir.join("cpp_e2e_bin");
    let cpp_link = Command::new("clang++")
        .args(["-std=c++20", "-Wall", "-Wextra", "-Werror"])
        .arg(format!("-I{}", dir.display()))
        .arg(&cpp_main)
        .arg(&staticlib)
        .arg("-o")
        .arg(&cpp_bin)
        .output()
        .expect("link C++20 binary against Rust staticlib");
    assert!(
        cpp_link.status.success(),
        "C++20 <-> Rust link failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&cpp_link.stdout),
        String::from_utf8_lossy(&cpp_link.stderr)
    );

    let run = Command::new(&cpp_bin)
        .output()
        .expect("execute C++20 <-> Rust live binary");
    assert!(
        run.status.success(),
        "C++20 <-> Rust live execution failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );

    // 4. The Android JNI glue, linked against the same Rust staticlib and *run* on a fake `JNIEnv`
    //    that records what Java would see (pending exceptions, arrays, strings).
    generate_hybrid_target(&spec, HybridTarget::Kotlin)
        .unwrap()
        .write_to_dir(&dir)
        .unwrap();
    std::fs::write(dir.join("jni.h"), FAKE_JNI_H).unwrap();
    std::fs::write(dir.join("jni_test_support.h"), JNI_TEST_SUPPORT_H).unwrap();
    let jni_main = dir.join("jni_main.cpp");
    std::fs::write(&jni_main, JNI_HARNESS_CPP).unwrap();
    let jni_bin = dir.join("jni_e2e_bin");
    // ASan/UBSan: the glue borrows the direct buffer for every prop, so a dangling slice fails.
    let jni_link = Command::new("clang++")
        .args(["-std=c++20", "-Wall", "-Wextra", "-Werror", "-g"])
        .args(["-fsanitize=address,undefined", "-fno-sanitize-recover=all"])
        .arg(format!("-I{}", dir.display()))
        .arg(&jni_main)
        .arg(dir.join("CryptoHybridJni.generated.cpp"))
        .arg(&staticlib)
        .arg("-o")
        .arg(&jni_bin)
        .output()
        .expect("link the JNI glue against the Rust staticlib");
    assert!(
        jni_link.status.success(),
        "JNI glue <-> Rust link failed:\n{}",
        String::from_utf8_lossy(&jni_link.stderr)
    );
    let jni_run = Command::new(&jni_bin)
        .output()
        .expect("run the JNI harness");
    assert!(
        jni_run.status.success(),
        "JNI harness failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&jni_run.stdout),
        String::from_utf8_lossy(&jni_run.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Drives the generated JNI entry points like the Kotlin client does (direct buffers, Java
/// strings), against the live Rust provider, through every success and error path.
const JNI_HARNESS_CPP: &str = include_str!("../../../fixtures/jni_harness.cpp");
const JNI_TEST_SUPPORT_H: &str = include_str!("../../../fixtures/jni_test_support.h");
