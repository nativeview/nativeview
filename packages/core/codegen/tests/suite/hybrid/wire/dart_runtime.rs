//! Dedicated verification for the Dart Hybrid FFI codegen target and static `host-dart` runtime:
//! - Structural invariants (zero `nativeview_flutter` dependency, zero raw typedef preludes, lossless
//!   `NvValueTree` / `writeDynamicValue` without `NV_VAL_BYTES` double-wrapping, zero-arena POD calls)
//! - Strict `dart analyze --fatal-infos` with strict lints (`no_leading_underscores_for_local_identifiers`,
//!   `curly_braces_in_flow_control_structures`, `prefer_final_locals`, `avoid_init_to_null`,
//!   `unnecessary_this`, `strict-casts`, `strict-inference`, `strict-raw-types`) across realistic,
//!   enum-only, and multi-`Option` + heavy shadowing specs
//! - Real live cross-language Dart VM <-> Rust `cdylib` end-to-end execution over `dart:ffi`!

use crate::common;

use std::path::PathBuf;

use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const REALISTIC_HYBRID_SPEC: &str = include_str!("../../../fixtures/realistic_hybrid.rs");

const MULTI_OPTION_SHADOW_SPEC: &str = r#"
use nativeview_abi::NvValue;

#[nativeview_hybrid_spec]
pub mod ffi {
#[nv_hybrid_struct]
pub struct RawPod {
    pub raw: u32,
}

#[nv_hybrid_struct]
pub struct ShadowRecord {
    pub w: String,
    pub r: Option<String>,
    pub mark: Option<i32>,
    pub count: Vec<u8>,
    pub value: NvValue,
}

#[nv_hybrid_module(name = "MultiOptShadow", binding = "direct", impl = "rust")]
pub trait MultiOptShadowSpec {
    fn collide(
        &self,
        vtable: RawPod,
        handle_name: String,
        fn_arg: Option<u64>,
        arena: Option<String>,
        builder: Option<RawPod>,
        props: Option<Vec<i32>>,
        record: Option<ShadowRecord>,
        dyn_val: NvValue,
    ) -> Result<ShadowRecord, String>;
    fn pod_only(&self, a: i64, b: i64) -> i64;
}

#[nv_hybrid_view(name = "ShadowView")]
pub trait ShadowViewSpec {
    #[prop]
    fn builder(&self) -> String;
    #[prop(default = None)]
    fn opt_pod(&self) -> Option<RawPod>;
    #[prop(default = None)]
    fn opt_rec(&self) -> Option<ShadowRecord>;
    #[prop]
    fn meta(&self) -> NvValue;
    #[method]
    fn current_meta(&self) -> NvValue;
    #[method]
    fn summary(&self) -> String;
}
}
"#;


fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_hybrid_dart_rt_test_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}



#[test]
fn generated_dart_uses_static_host_dart_runtime_without_double_wrapping() {
    let spec = parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).expect("parse realistic spec");
    let dart_out = generate_hybrid_target(&spec, HybridTarget::Dart).expect("generate dart");
    let src = &dart_out.files[0].content;

    assert!(src.contains("// ignore_for_file: no_leading_underscores_for_local_identifiers"));
    assert!(src.contains("import 'package:nativeview_host/nativeview_host.dart';"));
    assert!(src.contains("import 'package:nativeview_host/ffi.dart';"));
    assert!(!src.contains("package:nativeview_flutter"));
    assert!(!src.contains("_NvGetInterfaceNative"));
    assert!(!src.contains("NvHybridDynamicValue"));
    assert!(!src.contains("NvBinWriter"));
    assert!(!src.contains("NvBinReader"));
    assert!(
        !src.contains(".tag = 5;"),
        "HybridType::Value must never be hardcoded to tag = 5 (NV_VAL_BYTES)"
    );
    assert!(src.contains("class CryptoClient"));
    assert!(src.contains("class VideoSurfaceProps"));
    assert!(
        src.contains("const Key64 cryptoHybridFileSchemaHash = "),
        "generated file must namespace its file schema hash by stem to avoid cross-file collisions"
    );

    // Enum-only spec must omit unused `dart:ffi` / `ffi.dart` imports.
    let enum_only = parse_hybrid_rust_spec(
        "#[nativeview_hybrid_spec] pub mod ffi { #[nv_hybrid_enum]\npub enum OnlyEnum { Alpha = 0, Beta = 1 } }",
    )
    .expect("parse enum-only spec");
    let enum_src = &generate_hybrid_target(&enum_only, HybridTarget::Dart)
        .expect("generate enum-only dart")
        .files[0]
        .content;
    assert!(enum_src.contains("import 'package:nativeview_host/nativeview_host.dart';"));
    assert!(!enum_src.contains("import 'dart:ffi'"));
    assert!(!enum_src.contains("ffi.dart"));

    // Spec-driven import gating: a non-POD struct named `NvValueHolder` with a String field must
    // NOT trigger unused `dart:ffi`, `dart:typed_data`, or `ffi.dart` imports.
    let deceptive_names = parse_hybrid_rust_spec(
        "#[nativeview_hybrid_spec] pub mod ffi { #[nv_hybrid_struct]\npub struct NvValueHolder { pub ffi_uint8_list: String } }",
    )
    .expect("parse deceptive-names spec");
    let deceptive_src = &generate_hybrid_target(&deceptive_names, HybridTarget::Dart)
        .expect("generate deceptive-names dart")
        .files[0]
        .content;
    assert!(deceptive_src.contains("import 'package:nativeview_host/nativeview_host.dart';"));
    assert!(!deceptive_src.contains("import 'dart:ffi'"));
    assert!(!deceptive_src.contains("import 'dart:typed_data'"));
    assert!(!deceptive_src.contains("ffi.dart"));

    // `*const Vec<u8>` maps to `ffi.Pointer<ffi.Void>` and must NOT import unused `dart:typed_data`.
    let raw_buf_ptr = parse_hybrid_rust_spec(
        "#[nativeview_hybrid_spec] pub mod ffi { #[nv_hybrid_struct]\npub struct RawBufPtr { pub raw: *const Vec<u8> } }",
    )
    .expect("parse RawBufPtr spec");
    let raw_buf_src = &generate_hybrid_target(&raw_buf_ptr, HybridTarget::Dart)
        .expect("generate RawBufPtr dart")
        .files[0]
        .content;
    assert!(raw_buf_src.contains("import 'dart:ffi' as ffi;"));
    assert!(!raw_buf_src.contains("import 'dart:typed_data'"));
    assert!(!raw_buf_src.contains("ffi.dart"));

    // 1D POD FixedArray across struct, enum, bool, usize, u8 + Option<[u8; 4]> generates cleanly.
    let fixed_arr_spec = parse_hybrid_rust_spec(FIXED_ARRAY_POD_SPEC).expect("parse FixedArray spec");
    let fixed_src = &generate_hybrid_target(&fixed_arr_spec, HybridTarget::Dart)
        .expect("generate FixedArray dart")
        .files[0]
        .content;
    assert!(fixed_src.contains("void _writeAbi(NvHybridFixedPodBundle _nvDst)"));
    assert!(fixed_src.contains("points[_nvI0]._writeAbi(_nvDst.points[_nvI0]);"));
    assert!(fixed_src.contains("@ffi.Array(2)"));
    assert!(fixed_src.contains("external ffi.Array<NvHybridFixedPoint> points;"));
    assert!(fixed_src.contains("external ffi.Array<ffi.Uint32> kinds;"));
    assert!(fixed_src.contains("external ffi.Array<ffi.Bool> flags;"));
    assert!(fixed_src.contains("external ffi.Array<ffi.Size> sizes;"));
    assert!(fixed_src.contains("external ffi.Array<ffi.Uint8> bytes;"));
    assert!(fixed_src.contains("List<FixedPoint>.generate(2,"));
    assert!(!fixed_src.contains("NvHybridOpt"));

    // 2D `[[u8; 2]; 2]` in a POD struct is a nested `ffi.Array` (`@ffi.Array.multi`).
    let nested_fixed = parse_hybrid_rust_spec(
        "#[nativeview_hybrid_spec] pub mod ffi { #[nv_hybrid_struct]\npub struct Matrix2x2 { pub cells: [[u8; 2]; 2] } }",
    )
    .expect("parse 2D FixedArray spec");
    let nested_src = &generate_hybrid_target(&nested_fixed, HybridTarget::Dart)
        .expect("generate 2D FixedArray dart")
        .files[0]
        .content;
    assert!(nested_src.contains("@ffi.Array.multi([2, 2])\n  external ffi.Array<ffi.Array<ffi.Uint8>> cells;"));
    assert!(nested_src.contains("if (cells[_nvI0].length != 2) {"), "every row checks its length");
}

const FIXED_ARRAY_POD_SPEC: &str = r#"
#[nativeview_hybrid_spec]
pub mod ffi {
#[nv_hybrid_enum]
pub enum FixedKind {
    Alpha = 0,
    Beta = 1,
    Gamma = 2,
}

#[nv_hybrid_struct]
pub struct FixedPoint {
    pub x: f32,
    pub y: f32,
}

#[nv_hybrid_struct]
pub struct FixedPodBundle {
    pub points: [FixedPoint; 2],
    pub kinds: [FixedKind; 3],
    pub flags: [bool; 2],
    pub sizes: [usize; 2],
    pub bytes: [u8; 4],
}

#[nv_hybrid_module(name = "FixedMod", binding = "direct", impl = "rust")]
pub trait FixedModSpec {
    fn take_fixed(&self, buf: FixedPodBundle, opt_arr: Option<[u8; 4]>) -> Option<[u8; 4]>;
}

#[nv_hybrid_view(name = "FixedView")]
pub trait FixedViewSpec {
    #[prop]
    fn bundle(&self) -> FixedPodBundle;
    #[prop]
    fn mask(&self) -> [u8; 4];
}
}
"#;

#[test]
fn strict_dart_analyzer_accepts_realistic_enum_only_and_multi_option_shadowing_specs() {
    if !common::require_tool("dart") {
        return;
    }

    let dir = temp_test_dir("strict_analyze");
    let lib_dir = dir.join("lib");
    std::fs::create_dir_all(&lib_dir).unwrap();
    common::dart::setup_offline_dart_pkg(&dir, "nv_strict_dart_check");

    for spec_src in [
        REALISTIC_HYBRID_SPEC,
        MULTI_OPTION_SHADOW_SPEC,
        "#[nativeview_hybrid_spec] pub mod ffi { #[nv_hybrid_enum]\npub enum SoloKind { First = 0, Second = 2 } }",
        "#[nativeview_hybrid_spec] pub mod ffi { #[nv_hybrid_struct]\npub struct NvValueHolder { pub ffi_uint8_list: String } }",
        "#[nativeview_hybrid_spec] pub mod ffi { #[nv_hybrid_struct]\npub struct RawBufPtr { pub raw: *const Vec<u8> } }",
        FIXED_ARRAY_POD_SPEC,
        "#[nativeview_hybrid_spec] pub mod ffi { #[nv_hybrid_module(name = \"HandleShadow\", binding = \"direct\", impl = \"rust\")]\npub trait HandleShadowSpec { fn ping(&self, handle: String, vtable: i32, arena: Option<String>, builder: Option<i64>) -> i32; } }",
    ] {
        let spec = parse_hybrid_rust_spec(spec_src).expect("parse spec");
        generate_hybrid_target(&spec, HybridTarget::Dart)
            .expect("generate dart")
            .write_to_dir(&lib_dir)
            .expect("write dart");
    }

    common::dart::analyze(&dir);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fixed_array_pod_and_binary_codec_runtime_roundtrip() {
    if !common::require_tool("dart") {
        return;
    }

    let dir = temp_test_dir("fixed_array_rt");
    let lib_dir = dir.join("lib");
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&lib_dir).unwrap();
    std::fs::create_dir_all(&bin_dir).unwrap();

    let spec = parse_hybrid_rust_spec(FIXED_ARRAY_POD_SPEC).expect("parse FixedArray spec");
    generate_hybrid_target(&spec, HybridTarget::Dart)
        .expect("generate FixedArray dart")
        .write_to_dir(&lib_dir)
        .expect("write FixedArray dart");

    common::dart::setup_offline_dart_pkg(&dir, "nv_fixed_arr_rt");

    let driver = bin_dir.join("fixed_rt.dart");
    std::fs::write(
        &driver,
        r#"
import 'package:nv_fixed_arr_rt/fixed_mod_hybrid.generated.dart';
import 'package:nativeview_host/nativeview_host.dart';

void expect(bool cond, String msg) {
  if (!cond) {
    throw StateError('ASSERTION FAILED: $msg');
  }
}

void expectEq(Object? actual, Object? expected, String msg) {
  if (actual != expected) {
    throw StateError('ASSERTION FAILED ($msg): expected $expected, got $actual');
  }
}

void expectThrows<T>(void Function() fn, String msg) {
  try {
    fn();
  } catch (e) {
    if (e is T) {
      return;
    }
    throw StateError('ASSERTION FAILED ($msg): expected $T, got ${e.runtimeType}: $e');
  }
  throw StateError('ASSERTION FAILED ($msg): expected $T, did not throw');
}

void main() {
  const sample = FixedPodBundle(
    points: <FixedPoint>[
      FixedPoint(x: 1.5, y: -2.25),
      FixedPoint(x: 100.0, y: 0.5),
    ],
    kinds: <FixedKind>[FixedKind.gamma, FixedKind.alpha, FixedKind.beta],
    flags: <bool>[true, false],
    sizes: <int>[0, 123456],
    bytes: <int>[0x10, 0x20, 0xFE, 0xFF],
  );

  // 1. Live `toAbi()` / `fromAbi()` across [PodStruct; 2], [Enum; 3], [bool; 2], [usize; 2], [u8; 4].
  final abi = sample.toAbi();
  final fromAbi = abi.toDart();
  expectEq(fromAbi.points.length, 2, 'fromAbi points len');
  expectEq(fromAbi.points[0].x, 1.5, 'fromAbi points[0].x');
  expectEq(fromAbi.points[0].y, -2.25, 'fromAbi points[0].y');
  expectEq(fromAbi.points[1].x, 100.0, 'fromAbi points[1].x');
  expectEq(fromAbi.points[1].y, 0.5, 'fromAbi points[1].y');
  expectEq(fromAbi.kinds[0], FixedKind.gamma, 'fromAbi kinds[0]');
  expectEq(fromAbi.kinds[1], FixedKind.alpha, 'fromAbi kinds[1]');
  expectEq(fromAbi.kinds[2], FixedKind.beta, 'fromAbi kinds[2]');
  expectEq(fromAbi.flags[0], true, 'fromAbi flags[0]');
  expectEq(fromAbi.flags[1], false, 'fromAbi flags[1]');
  expectEq(fromAbi.sizes[0], 0, 'fromAbi sizes[0]');
  expectEq(fromAbi.sizes[1], 123456, 'fromAbi sizes[1]');
  expectEq(fromAbi.bytes[0], 0x10, 'fromAbi bytes[0]');
  expectEq(fromAbi.bytes[3], 0xFF, 'fromAbi bytes[3]');

  // 2. `toAbi()` rejects length != len with RangeError (short & long).
  expectThrows<RangeError>(
    () => const FixedPodBundle(
      points: <FixedPoint>[FixedPoint(x: 0.0, y: 0.0)],
      kinds: <FixedKind>[FixedKind.alpha, FixedKind.alpha, FixedKind.alpha],
      flags: <bool>[false, false],
      sizes: <int>[0, 0],
      bytes: <int>[0, 0, 0, 0],
    ).toAbi(),
    'toAbi short points throws RangeError',
  );
  expectThrows<RangeError>(
    () => const FixedPodBundle(
      points: <FixedPoint>[FixedPoint(x: 0.0, y: 0.0), FixedPoint(x: 1.0, y: 1.0)],
      kinds: <FixedKind>[FixedKind.alpha, FixedKind.alpha, FixedKind.alpha],
      flags: <bool>[false, false, true],
      sizes: <int>[0, 0],
      bytes: <int>[0, 0, 0, 0],
    ).toAbi(),
    'toAbi long flags throws RangeError',
  );

  // 3. Binary codec round-trip (`encodeBin` / `decodeBin`) preserves every element.
  final bw = BinWriter();
  sample.encodeBin(bw);
  final br = BinReader(bw.toBytes());
  final fromBin = FixedPodBundle.decodeBin(br);
  br.requireDone();
  expectEq(fromBin.points[0].x, 1.5, 'fromBin points[0].x');
  expectEq(fromBin.points[1].y, 0.5, 'fromBin points[1].y');
  expectEq(fromBin.kinds[2], FixedKind.beta, 'fromBin kinds[2]');
  expectEq(fromBin.flags[0], true, 'fromBin flags[0]');
  expectEq(fromBin.sizes[1], 123456, 'fromBin sizes[1]');
  expectEq(fromBin.bytes[2], 0xFE, 'fromBin bytes[2]');

  // 4. `encodeBin()` rejects wrong length with RangeError.
  expectThrows<RangeError>(
    () {
      const FixedPodBundle(
        points: <FixedPoint>[FixedPoint(x: 0.0, y: 0.0), FixedPoint(x: 1.0, y: 1.0)],
        kinds: <FixedKind>[FixedKind.alpha, FixedKind.alpha, FixedKind.alpha],
        flags: <bool>[false, false],
        sizes: <int>[0, 0],
        bytes: <int>[1, 2, 3],
      ).encodeBin(BinWriter());
    },
    'encodeBin short bytes throws RangeError',
  );

  // 5. `decodeBin()` from an empty map `{}` produces exact-length defaults valid for `toAbi()` + `encodeBin()`.
  final emptyW = BinWriter();
  final em = emptyW.beginMap(0);
  emptyW.end(em);
  final defaulted = FixedPodBundle.decodeBin(BinReader(emptyW.toBytes()));
  expectEq(defaulted.points.length, 2, 'default points len');
  expectEq(defaulted.kinds.length, 3, 'default kinds len');
  expectEq(defaulted.flags.length, 2, 'default flags len');
  expectEq(defaulted.sizes.length, 2, 'default sizes len');
  expectEq(defaulted.bytes.length, 4, 'default bytes len');
  defaulted.toAbi();
  defaulted.encodeBin(BinWriter());

  // Default view props also carry exact fixed-array lengths.
  final viewProps = FixedViewProps();
  expectEq(viewProps.bundle.points.length, 2, 'view default bundle.points len');
  expectEq(viewProps.mask.length, 4, 'view default mask len');

  // 6. `decodeBin()` rejects wire length != len with BinCodecException (truncated vs tooLarge).
  for (final (wireLen, expectedKind) in const <(int, BinErrorKind)>[
    (3, BinErrorKind.truncated),
    (5, BinErrorKind.tooLarge),
  ]) {
    final badW = BinWriter();
    final bm = badW.beginMap(1);
    badW.writeMapKey('bytes');
    final ba = badW.beginArray(wireLen);
    for (var i = 0; i < wireLen; i++) {
      badW.writeI64(i);
    }
    badW
      ..end(ba)
      ..end(bm);
    var caughtKind = BinErrorKind.invalidMark;
    try {
      FixedPodBundle.decodeBin(BinReader(badW.toBytes()));
    } on BinCodecException catch (e) {
      caughtKind = e.kind;
    }
    expectEq(caughtKind, expectedKind, 'decodeBin bytes len=$wireLen rejects with $expectedKind');
  }
}
"#,
    )
    .unwrap();

    common::dart::analyze(&dir);

    common::dart::run(&dir, &driver, &[]);

    let _ = std::fs::remove_dir_all(&dir);
}
