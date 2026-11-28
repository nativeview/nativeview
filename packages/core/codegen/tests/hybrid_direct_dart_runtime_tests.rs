//! Real Dart (`dart analyze --fatal-infos` + Dart VM <-> Rust `cdylib`) tests for Direct-First
//! Hybrid FFI:
//! - Rejects `binding = "direct"` + `impl = "host"` cleanly at validation time (Dart isolates
//!   cannot safely receive arbitrary-thread synchronous C callbacks)
//! - Generates & strictly analyzes `impl = "rust"` direct clients (`DirectMath`, `DirectCounter`)
//!   with `#[repr(u8)]` non-zero enums, 12-byte POD structs, `Option<String>`, `NveModStatus`,
//!   and `DirectBytesSink` (`NativeCallable<NveBytesSinkNative>.isolateLocal`) — zero vtables,
//!   zero `free_bytes`
//! - Executes live Dart VM <-> Rust `cdylib` roundtrip end-to-end!

mod common;

use std::path::PathBuf;

use common::rustc::Rustc;
use nve_codegen::{CodegenError, HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const DIRECT_SERVICES_SPEC: &str = include_str!("fixtures/direct_services.nve.rs");

const DART_RUST_DIRECT_SPEC: &str = r#"
#![nve_hybrid_namespace(name = "dart_direct")]

#[nve_hybrid_enum]
#[repr(u8)]
pub enum ColorScheme {
    Light = 1,
    Dark = 2,
    System = 3,
}

#[nve_hybrid_struct]
#[repr(C)]
pub struct ThemeSnapshot {
    pub scheme: ColorScheme,
    pub high_contrast: bool,
    pub pad0: u8,
    pub pad1: u8,
    pub accent_rgba: u32,
    pub font_scale: f32,
}

#[nve_hybrid_module(name = "DirectMath", binding = "direct", impl = "rust", stateless = true)]
pub trait DirectMathSpec {
    fn add(a: i64, b: i64) -> i64;
    fn format_label(prefix: &str, value: i32) -> String;
    fn xor_bytes(data: &[u8], key: u8) -> Vec<u8>;
    fn checked_div(a: i64, b: i64) -> Result<i64, NveModStatus>;
    fn parse_non_empty(raw: Option<String>) -> Result<Option<String>, String>;
    fn echo_theme(snapshot: ThemeSnapshot) -> ThemeSnapshot;
}

#[nve_hybrid_module(name = "DirectCounter", binding = "direct", impl = "rust", wire = false)]
pub trait DirectCounterSpec {
    fn increment(&mut self, delta: i32) -> i32;
    fn get_tag(&self) -> Result<Option<String>, NveModStatus>;
    fn set_tag(&mut self, tag: Option<String>) -> Result<(), NveModStatus>;
}
"#;

const RUST_CDYLIB_SRC: &str = r#"
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};
use dart_direct::{DirectCounterHybrid, DirectMathHybrid, ThemeSnapshot};
use nve_abi::NveModStatus;

struct MathImpl;
impl DirectMathHybrid for MathImpl {
    fn add(a: i64, b: i64) -> i64 { a + b }
    fn format_label(prefix: &str, value: i32) -> String { format!("{prefix}:{value}") }
    fn xor_bytes(data: &[u8], key: u8) -> Vec<u8> { data.iter().map(|b| b ^ key).collect() }
    fn checked_div(a: i64, b: i64) -> Result<i64, NveModStatus> {
        if b == 0 { Err(NveModStatus::InvalidArg) } else { Ok(a / b) }
    }
    fn parse_non_empty(raw: Option<String>) -> Result<Option<String>, String> {
        match raw {
            None => Ok(None),
            Some(s) if s == "bad" => Err("bad input".to_owned()),
            Some(s) => Ok(Some(s)),
        }
    }
    fn echo_theme(snapshot: ThemeSnapshot) -> ThemeSnapshot { snapshot }
}
dart_direct::export_direct_math_direct!(MathImpl);

struct CounterImpl {
    count: AtomicI32,
    tag: Mutex<Option<String>>,
}
impl Default for CounterImpl {
    fn default() -> Self {
        Self { count: AtomicI32::new(0), tag: Mutex::new(None) }
    }
}
impl DirectCounterHybrid for CounterImpl {
    fn increment(&mut self, delta: i32) -> i32 {
        self.count.fetch_add(delta, Ordering::SeqCst) + delta
    }
    fn get_tag(&mut self) -> Result<Option<String>, NveModStatus> {
        Ok(self.tag.lock().unwrap().clone())
    }
    fn set_tag(&mut self, tag: Option<String>) -> Result<(), NveModStatus> {
        *self.tag.lock().unwrap() = tag;
        Ok(())
    }
}
dart_direct::export_direct_counter_direct!(CounterImpl);
"#;

const DART_E2E_DRIVER: &str = r#"
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nve_direct_dart_e2e/dart_direct_hybrid.generated.dart';
import 'package:nve_host/nve_host.dart';

void expect(bool cond, String msg) {
  if (!cond) {
    throw StateError('assertion failed: $msg');
  }
}

void main(List<String> args) {
  final lib = ffi.DynamicLibrary.open(args[0]);
  final math = DirectMathDirectClient.resolve(lib);
  expect(math.add(17, 25) == 42, 'add');
  expect(math.formatLabel('v', -9) == 'v:-9', 'formatLabel');
  final xored = math.xorBytes(Uint8List.fromList([0x10, 0x20, 0xFF]), 0xAA);
  expect(xored.length == 3 && xored[0] == 0xBA && xored[1] == 0x8A && xored[2] == 0x55, 'xorBytes');
  expect(math.checkedDiv(84, 2) == 42, 'checkedDiv');

  var caughtZero = false;
  try {
    math.checkedDiv(1, 0);
  } on DirectException catch (e) {
    caughtZero = e.statusCode == ModStatus.invalidArg.code;
  }
  expect(caughtZero, 'checkedDiv zero');

  expect(math.parseNonEmpty(null) == null, 'parseNonEmpty null');
  expect(math.parseNonEmpty('') == '', 'parseNonEmpty empty');
  expect(math.parseNonEmpty('café 🚀') == 'café 🚀', 'parseNonEmpty utf8');
  var caughtBad = false;
  try {
    math.parseNonEmpty('bad');
  } on DirectException catch (e) {
    caughtBad = e.message == 'bad input';
  }
  expect(caughtBad, 'parseNonEmpty bad');

  const snap = ThemeSnapshot(
    scheme: ColorScheme.dark,
    highContrast: true,
    pad0: 0,
    pad1: 0,
    accentRgba: 0x11223344,
    fontScale: 1.5,
  );
  final echoed = math.echoTheme(snap);
  expect(echoed.scheme == ColorScheme.dark && echoed.highContrast && echoed.accentRgba == 0x11223344, 'echoTheme');

  final w = WireWriter();
  snap.encodeWire(w);
  expect(w.length == 12, 'ThemeSnapshot wire length is 12 bytes');
  final r = WireReader(w.toBytes());
  final decoded = ThemeSnapshot.decodeWire(r);
  r.requireEnd();
  expect(decoded.scheme == ColorScheme.dark && decoded.accentRgba == 0x11223344, 'wire roundtrip');

  final counter = DirectCounterDirectClient.resolve(lib);
  expect(counter.increment(5) == 5, 'inc 5');
  expect(counter.increment(-2) == 3, 'inc -2');
  expect(counter.getTag() == null, 'tag initially null');
  counter.setTag('');
  expect(counter.getTag() == '', 'tag empty string');
  counter.setTag('alpha');
  expect(counter.getTag() == 'alpha', 'tag alpha');
  counter.setTag(null);
  expect(counter.getTag() == null, 'tag cleared');
  counter.dispose();
  counter.dispose();

  print('DIRECT_DART_E2E_OK');
}
"#;

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nve_direct_dart_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn dart_target_rejects_direct_host_modules() {
    let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("parse direct_services");
    let err = generate_hybrid_target(&spec, HybridTarget::Dart)
        .expect_err("Dart must reject impl = \"host\" direct modules");
    assert!(
        matches!(&err, CodegenError::Validation(msg) if msg.contains("impl = \"host\"") && msg.contains("Dart")),
        "unexpected error: {err:?}"
    );
}

#[test]
fn dart_direct_rust_client_passes_strict_analyze_and_runs_against_rust_cdylib() {
    if !common::require_tool("dart") {
        return;
    }
    let dir = temp_test_dir("e2e");
    let lib_dir = dir.join("lib");
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&lib_dir).unwrap();
    std::fs::create_dir_all(&bin_dir).unwrap();
    common::dart::setup_offline_dart_pkg(&dir, "nve_direct_dart_e2e");

    let spec = parse_hybrid_rust_spec(DART_RUST_DIRECT_SPEC).expect("parse dart_direct spec");
    let dart_out = generate_hybrid_target(&spec, HybridTarget::Dart).expect("generate Dart");
    let dart_src = &dart_out.files[0].content;
    assert!(!dart_src.contains("NveHybridDirectMathVTable"));
    assert!(!dart_src.contains("freeBytes"));
    assert!(dart_src.contains("DirectMathDirectClient"));
    assert!(dart_src.contains("DirectBytesSink"));
    dart_out.write_to_dir(&lib_dir).expect("write Dart");

    let driver = bin_dir.join("main.dart");
    std::fs::write(&driver, DART_E2E_DRIVER).unwrap();
    common::dart::analyze(&dir);

    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
    rust_out.write_to_dir(&dir).expect("write Rust");
    let rustc = Rustc::locate();
    let gen_rs = dir.join(&rust_out.files[0].relative_path);
    let rlib = rustc.build_lib(&dir, "dart_direct", &gen_rs);
    let cdylib_src = dir.join("provider.rs");
    std::fs::write(&cdylib_src, RUST_CDYLIB_SRC).unwrap();
    let cdylib = dir.join(format!(
        "{}dart_direct_provider.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    ));
    rustc.build(
        &dir,
        &["--crate-type=cdylib"],
        &[("dart_direct", rlib.as_path())],
        &cdylib_src,
        &cdylib,
    );

    let stdout = common::dart::run(&dir, &driver, &[&cdylib]);
    assert!(stdout.contains("DIRECT_DART_E2E_OK"), "unexpected stdout:\n{stdout}");

    let _ = std::fs::remove_dir_all(&dir);
}
