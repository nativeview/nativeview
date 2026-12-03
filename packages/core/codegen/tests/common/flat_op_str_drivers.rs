//! Compiled and executed 5-language runtime parity drivers (C++20, Swift 6, Java 11, Dart 3,
//! TypeScript/Node + strict `tsc --noEmit`) for `FlatOpFieldType::StrSlice` generated decoders.

use std::path::Path;
use std::process::Command;

use super::{dart, require_tool, ts, workspace_root, write_generated_c_abi_headers};

pub fn run_cxx_driver(dir: &Path, vec_dir: &Path, hpp: &str) {
    if !require_tool("clang++") {
        return;
    }
    let inc = dir.join("cxx_inc");
    write_generated_c_abi_headers(&inc);
    std::fs::write(inc.join("nve/generated/nve_text_scene.generated.hpp"), hpp).expect("write hpp");
    let src = dir.join("driver.cpp");
    std::fs::write(
        &src,
        r#"#include <cassert>
#include <fstream>
#include <string>
#include <vector>
#include <nve/generated/nve_text_scene.generated.hpp>

namespace ts = nve::generated::text_scene;

static std::vector<uint8_t> load(const std::string& path) {
  std::ifstream f(path, std::ios::binary);
  assert(f.good());
  return std::vector<uint8_t>((std::istreambuf_iterator<char>(f)), std::istreambuf_iterator<char>());
}

struct Sink {
  const uint8_t* buf_lo{};
  const uint8_t* buf_hi{};
  std::string log;
  std::string last_bare;
  void check_zero_copy(std::string_view sv) const {
    if (!sv.empty()) {
      const auto* p = reinterpret_cast<const uint8_t*>(sv.data());
      assert(p >= buf_lo && p + sv.size() <= buf_hi);
    }
  }
  void on_draw_text(const ts::DrawTextOp& op) {
    check_zero_copy(op.text);
    assert(op.x == 12.5f && op.size == 16.0f && op.color.to_u32() == 0xFF010203u);
    assert(op.text == "caf\xC3\xA9 \xE6\x97\xA5\xE6\x9C\xAC\xE8\xAA\x9E \xF0\x9F\x9A\x80");
    log += "D;";
  }
  void on_dual_text(const ts::DualTextOp& op) {
    check_zero_copy(op.font);
    check_zero_copy(op.body);
    assert(op.font == "0123456789abcdef");
    assert(op.body == "\xEF\xBB\xBF" "bom");
    assert(op.weight == 700u);
    log += "U;";
  }
  void on_bare_text(const ts::BareTextOp& op) {
    check_zero_copy(op.text);
    last_bare.assign(op.text.data(), op.text.size());
    log += "B;";
  }
  void on_labeled_poly(const ts::LabeledPolyOp& op) {
    check_zero_copy(op.label);
    assert(op.label == "A" && op.width == 2.0f && op.points.size() == 2u);
    assert(op.points[0].x == 1.0f && op.points[1].y == 4.0f);
    log += "L;";
  }
  void on_push_group(const ts::PushGroupOp& op) {
    check_zero_copy(op.name);
    log += "P(" + std::string(op.name) + ");";
  }
  void on_pop_group(const ts::PopGroupOp&) { log += "X;"; }
};

int main(int argc, char** argv) {
  assert(argc == 2);
  const std::string base = argv[1];
  const auto valid = load(base + "/valid.bin");
  Sink s{valid.data(), valid.data() + valid.size(), {}, {}};
  const auto res = ts::decode(valid, s);
  assert(res.ok() && res.ops_decoded == 8u && res.bytes_consumed == valid.size());
  assert(s.log == "D;U;B;L;P(g1);P(g2);X;X;");
  assert(s.last_bare.empty());

  const auto nul = load(base + "/embedded_nul.bin");
  Sink ns{nul.data(), nul.data() + nul.size(), {}, {}};
  assert(ts::decode(nul, ns).ok());
  assert(ns.last_bare.size() == 3u && ns.last_bare[0] == 'a' && ns.last_bare[1] == '\0' && ns.last_bare[2] == 'b');

  assert(ts::validate(load(base + "/over_max.bin")).error == ts::Error::SliceLenExceedsLimit);
  assert(ts::validate(load(base + "/u32_max.bin")).error == ts::Error::SliceLenExceedsLimit);
  assert(ts::validate(load(base + "/trunc_str_len.bin")).error == ts::Error::Truncated);
  assert(ts::validate(load(base + "/trunc_pad.bin")).error == ts::Error::Truncated);
  assert(ts::validate(load(base + "/non_zero_pad_rem1.bin")).error == ts::Error::NonZeroPadding);
  assert(ts::validate(load(base + "/non_zero_pad_rem2.bin")).error == ts::Error::NonZeroPadding);
  assert(ts::validate(load(base + "/non_zero_pad_rem3.bin")).error == ts::Error::NonZeroPadding);
  assert(ts::validate(load(base + "/bad_utf8_overlong.bin")).error == ts::Error::InvalidUtf8);
  assert(ts::validate(load(base + "/bad_utf8_overlong3.bin")).error == ts::Error::InvalidUtf8);
  assert(ts::validate(load(base + "/bad_utf8_overlong4.bin")).error == ts::Error::InvalidUtf8);
  assert(ts::validate(load(base + "/bad_utf8_surrogate.bin")).error == ts::Error::InvalidUtf8);
  assert(ts::validate(load(base + "/bad_utf8_gt_10ffff.bin")).error == ts::Error::InvalidUtf8);
  assert(ts::validate(load(base + "/bad_utf8_trunc.bin")).error == ts::Error::InvalidUtf8);
  assert(ts::validate(load(base + "/trailing.bin")).error == ts::Error::TrailingBytes);
  return 0;
}
"#,
    )
    .expect("write driver.cpp");
    let exe = dir.join("driver_cxx");
    let compile = Command::new("clang++")
        .args([
            "-std=c++20", "-Wall", "-Wextra", "-Werror", "-pedantic",
            "-Wconversion", "-Wsign-conversion", "-Wshadow",
        ])
        .arg(format!("-I{}", inc.display()))
        .arg(&src)
        .args(["-o"])
        .arg(&exe)
        .output()
        .expect("clang++");
    assert!(compile.status.success(), "clang++ failed:\n{}", String::from_utf8_lossy(&compile.stderr));
    let run = Command::new(&exe).arg(vec_dir).output().expect("run cxx driver");
    assert!(run.status.success(), "cxx driver failed:\n{}", String::from_utf8_lossy(&run.stderr));
}

pub fn run_swift_driver(dir: &Path, vec_dir: &Path, swift_code: &str) {
    if !require_tool("swiftc") {
        return;
    }
    let sdir = dir.join("swift_run");
    std::fs::create_dir_all(&sdir).expect("swift dir");
    let host_src = workspace_root().join("packages/core/host-swift/Sources/NveHost");
    let gen_file = sdir.join("NveTextScene.swift");
    let main_file = sdir.join("main.swift");
    std::fs::write(&gen_file, swift_code).expect("write swift gen");
    std::fs::write(
        &main_file,
        r#"import Foundation

func load(_ path: String) -> [UInt8] {
    let data = try! Data(contentsOf: URL(fileURLWithPath: path))
    return [UInt8](data)
}

struct Sink: NveTextSceneSink {
    var log = ""
    var lastBare = ""
    mutating func onDrawText(x: Float, size: Float, color: UInt32, text: String) {
        precondition(x == 12.5 && size == 16.0 && color == 0xFF010203)
        precondition(text == "caf\u{00E9} \u{65E5}\u{672C}\u{8A9E} \u{1F680}")
        log += "D;"
    }
    mutating func onDualText(font: String, body: String, weight: UInt32) {
        precondition(font == "0123456789abcdef" && body == "\u{FEFF}bom" && weight == 700)
        log += "U;"
    }
    mutating func onBareText(text: String) {
        lastBare = text
        log += "B;"
    }
    mutating func onLabeledPoly(label: String, width: Float, points: NveTextScenePointSlice) {
        precondition(label == "A" && width == 2.0 && points.count == 2 && points[1].y == 4.0)
        log += "L;"
    }
    mutating func onPushGroup(name: String) { log += "P(\(name));" }
    mutating func onPopGroup() { log += "X;" }
}

let base = CommandLine.arguments[1]
var sink = Sink()
precondition(NveTextScene.decode(load("\(base)/valid.bin"), into: &sink) == nil)
precondition(sink.log == "D;U;B;L;P(g1);P(g2);X;X;")
precondition(sink.lastBare.isEmpty)

var nulSink = Sink()
precondition(NveTextScene.decode(load("\(base)/embedded_nul.bin"), into: &nulSink) == nil)
precondition(Array(nulSink.lastBare.utf8) == [0x61, 0x00, 0x62])

precondition(NveTextScene.validate(load("\(base)/over_max.bin")) == .sliceLenExceedsLimit(33))
precondition(NveTextScene.validate(load("\(base)/u32_max.bin")) == .sliceLenExceedsLimit(UInt32.max))
precondition(NveTextScene.validate(load("\(base)/trunc_str_len.bin")) == .truncated)
precondition(NveTextScene.validate(load("\(base)/trunc_pad.bin")) == .truncated)
precondition(NveTextScene.validate(load("\(base)/non_zero_pad_rem1.bin")) == .nonZeroPadding)
precondition(NveTextScene.validate(load("\(base)/non_zero_pad_rem2.bin")) == .nonZeroPadding)
precondition(NveTextScene.validate(load("\(base)/non_zero_pad_rem3.bin")) == .nonZeroPadding)
precondition(NveTextScene.validate(load("\(base)/bad_utf8_overlong.bin")) == .invalidUtf8)
precondition(NveTextScene.validate(load("\(base)/bad_utf8_overlong3.bin")) == .invalidUtf8)
precondition(NveTextScene.validate(load("\(base)/bad_utf8_overlong4.bin")) == .invalidUtf8)
precondition(NveTextScene.validate(load("\(base)/bad_utf8_surrogate.bin")) == .invalidUtf8)
precondition(NveTextScene.validate(load("\(base)/bad_utf8_gt_10ffff.bin")) == .invalidUtf8)
precondition(NveTextScene.validate(load("\(base)/bad_utf8_trunc.bin")) == .invalidUtf8)
precondition(NveTextScene.validate(load("\(base)/trailing.bin")) == .trailingBytes(4))
"#,
    )
    .expect("write swift main");
    let exe = sdir.join("driver_swift");
    let compile = Command::new("swiftc")
        .args(["-swift-version", "6", "-warnings-as-errors", "-o"])
        .arg(&exe)
        .arg(host_src.join("Xxh64.swift"))
        .arg(host_src.join("Key64.swift"))
        .arg(host_src.join("BinCodec.swift"))
        .arg(&gen_file)
        .arg(&main_file)
        .output()
        .expect("swiftc");
    assert!(compile.status.success(), "swiftc failed:\n{}", String::from_utf8_lossy(&compile.stderr));
    let run = Command::new(&exe).arg(vec_dir).output().expect("run swift driver");
    assert!(run.status.success(), "swift driver failed:\n{}", String::from_utf8_lossy(&run.stderr));
}

pub fn run_java_driver(dir: &Path, vec_dir: &Path, java_code: &str) {
    if !require_tool("javac") || !require_tool("java") {
        return;
    }
    let jdir = dir.join("java_run");
    let jgen = jdir.join("dev/nve/host/generated");
    let jout = jdir.join("out");
    std::fs::create_dir_all(&jgen).expect("jgen");
    std::fs::create_dir_all(&jout).expect("jout");
    let host_java = workspace_root().join("packages/core/host-java/src/main/java/dev/nve/host");
    let jsrc = jgen.join("NveTextScene.java");
    let driver = jdir.join("Driver.java");
    std::fs::write(&jsrc, java_code).expect("write java gen");
    std::fs::write(
        &driver,
        r#"import dev.nve.host.generated.NveTextScene;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Path;

public final class Driver {
    private static byte[] load(Path base, String name) throws Exception {
        return Files.readAllBytes(base.resolve(name));
    }
    private static void check(boolean cond, String msg) {
        if (!cond) throw new AssertionError(msg);
    }
    public static void main(String[] args) throws Exception {
        Path base = Path.of(args[0]);
        byte[] valid = load(base, "valid.bin");
        ByteBuffer direct = ByteBuffer.allocateDirect(valid.length + 8);
        direct.position(8);
        direct.put(valid);
        direct.position(0);
        byte[] heapPadded = new byte[valid.length + 12];
        System.arraycopy(valid, 0, heapPadded, 5, valid.length);
        ByteBuffer slicedHeap = ByteBuffer.wrap(heapPadded, 5, valid.length).slice();
        check(slicedHeap.hasArray() && slicedHeap.arrayOffset() == 5, "slicedHeap arrayOffset");
        for (int mode = 0; mode < 3; mode++) {
            final StringBuilder log = new StringBuilder();
            NveTextScene.Sink sink = new NveTextScene.Sink() {
                public void onDrawText(float x, float size, int color, String text) {
                    check(x == 12.5f && size == 16.0f && color == 0xFF010203, "drawText scalars");
                    check(text.equals("caf\u00E9 \u65E5\u672C\u8A9E \uD83D\uDE80"), "drawText utf8: " + text);
                    log.append("D;");
                }
                public void onDualText(String font, String body, int weight) {
                    check(font.equals("0123456789abcdef") && body.equals("\uFEFFbom") && weight == 700, "dualText");
                    log.append("U;");
                }
                public void onBareText(String text) { check(text.isEmpty(), "bareText"); log.append("B;"); }
                public void onLabeledPolyStart(int count, String label, float width) {
                    check(count == 2 && label.equals("A") && width == 2.0f, "polyStart");
                    log.append("L(");
                }
                public void onLabeledPolyPoint(int idx, float x, float y) {
                    if (idx == 1) check(x == 3.0f && y == 4.0f, "polyPt1");
                }
                public void onLabeledPolyEnd() { log.append(");"); }
                public void onPushGroup(String name) { log.append("P(").append(name).append(");"); }
                public void onPopGroup() { log.append("X;"); }
            };
            NveTextScene.Error err;
            if (mode == 0) {
                err = NveTextScene.decode(ByteBuffer.wrap(valid), 0, valid.length, sink);
            } else if (mode == 1) {
                err = NveTextScene.decode(direct, 8, valid.length, sink);
                check(direct.position() == 0, "direct position must not mutate");
            } else {
                err = NveTextScene.decode(slicedHeap, 0, valid.length, sink);
            }
            check(err == null, "valid decode err=" + err + " mode=" + mode);
            check(log.toString().equals("D;U;B;L();P(g1);P(g2);X;X;"), "log=" + log);
        }

        byte[] nul = load(base, "embedded_nul.bin");
        final String[] nulOut = new String[1];
        NveTextScene.Error nulErr = NveTextScene.decode(ByteBuffer.wrap(nul), 0, nul.length, new NveTextScene.Sink() {
            public void onDrawText(float x, float size, int color, String text) {}
            public void onDualText(String font, String body, int weight) {}
            public void onBareText(String text) { nulOut[0] = text; }
            public void onLabeledPolyStart(int count, String label, float width) {}
            public void onLabeledPolyPoint(int idx, float x, float y) {}
            public void onLabeledPolyEnd() {}
            public void onPushGroup(String name) {}
            public void onPopGroup() {}
        });
        check(nulErr == null && "a\0b".equals(nulOut[0]) && nulOut[0].length() == 3, "embedded_nul");

        check(NveTextScene.validate(load(base, "over_max.bin")) == NveTextScene.Error.SLICE_LEN_EXCEEDS_LIMIT, "over_max");
        check(NveTextScene.validate(load(base, "u32_max.bin")) == NveTextScene.Error.SLICE_LEN_EXCEEDS_LIMIT, "u32_max");
        check(NveTextScene.validate(load(base, "trunc_str_len.bin")) == NveTextScene.Error.TRUNCATED, "trunc_str_len");
        check(NveTextScene.validate(load(base, "trunc_pad.bin")) == NveTextScene.Error.TRUNCATED, "trunc_pad");
        check(NveTextScene.validate(load(base, "non_zero_pad_rem1.bin")) == NveTextScene.Error.NON_ZERO_PADDING, "non_zero_pad_rem1");
        check(NveTextScene.validate(load(base, "non_zero_pad_rem2.bin")) == NveTextScene.Error.NON_ZERO_PADDING, "non_zero_pad_rem2");
        check(NveTextScene.validate(load(base, "non_zero_pad_rem3.bin")) == NveTextScene.Error.NON_ZERO_PADDING, "non_zero_pad_rem3");
        check(NveTextScene.validate(load(base, "bad_utf8_overlong.bin")) == NveTextScene.Error.INVALID_UTF8, "overlong");
        check(NveTextScene.validate(load(base, "bad_utf8_overlong3.bin")) == NveTextScene.Error.INVALID_UTF8, "overlong3");
        check(NveTextScene.validate(load(base, "bad_utf8_overlong4.bin")) == NveTextScene.Error.INVALID_UTF8, "overlong4");
        check(NveTextScene.validate(load(base, "bad_utf8_surrogate.bin")) == NveTextScene.Error.INVALID_UTF8, "surrogate");
        check(NveTextScene.validate(load(base, "bad_utf8_gt_10ffff.bin")) == NveTextScene.Error.INVALID_UTF8, "gt_10ffff");
        check(NveTextScene.validate(load(base, "bad_utf8_trunc.bin")) == NveTextScene.Error.INVALID_UTF8, "trunc");
        check(NveTextScene.validate(load(base, "trailing.bin")) == NveTextScene.Error.TRAILING_BYTES, "trailing");
    }
}
"#,
    )
    .expect("write Driver.java");
    let compile = Command::new("javac")
        .args(["--release", "11", "-Xlint:all", "-Werror", "-d"])
        .arg(&jout)
        .arg(host_java.join("Xxh64.java"))
        .arg(host_java.join("Key64.java"))
        .arg(host_java.join("BinCodecException.java"))
        .arg(host_java.join("Utf8.java"))
        .arg(&jsrc)
        .arg(&driver)
        .output()
        .expect("javac");
    assert!(compile.status.success(), "javac failed:\n{}", String::from_utf8_lossy(&compile.stderr));
    let run = Command::new("java")
        .arg("-cp")
        .arg(&jout)
        .arg("Driver")
        .arg(vec_dir)
        .output()
        .expect("java");
    assert!(run.status.success(), "java failed:\n{}", String::from_utf8_lossy(&run.stderr));
}

pub fn run_dart_driver(dir: &Path, vec_dir: &Path, dart_code: &str) {
    if !require_tool("dart") {
        return;
    }
    let ddir = dir.join("dart_run");
    std::fs::create_dir_all(ddir.join("bin")).expect("dart bin");
    std::fs::create_dir_all(ddir.join("lib")).expect("dart lib");
    dart::setup_offline_dart_pkg(&ddir, "nve_str_slice_test");
    std::fs::write(ddir.join("lib/nve_text_scene.generated.dart"), dart_code)
        .expect("write dart gen");
    let driver = ddir.join("bin/driver.dart");
    std::fs::write(
        &driver,
        r#"import 'dart:io';
import 'dart:typed_data';
import 'package:nve_str_slice_test/nve_text_scene.generated.dart';

Uint8List load(String base, String name) => File('$base/$name').readAsBytesSync();

final class Sink implements NveTextSceneSink {
  final StringBuffer log = StringBuffer();
  String lastBare = '';
  @override
  void onDrawText(double x, double size, int color, String text) {
    assert(x == 12.5 && size == 16.0 && color == 0xFF010203);
    assert(text == 'caf\u00E9 \u65E5\u672C\u8A9E \u{1F680}');
    log.write('D;');
  }
  @override
  void onDualText(String font, String body, int weight) {
    assert(font == '0123456789abcdef' && body == '\uFEFFbom' && weight == 700);
    log.write('U;');
  }
  @override
  void onBareText(String text) {
    lastBare = text;
    log.write('B;');
  }
  @override
  void onLabeledPolyStart(int count, String label, double width) {
    assert(count == 2 && label == 'A' && width == 2.0);
    log.write('L(');
  }
  @override
  void onLabeledPolyPoint(int index, double x, double y) {
    if (index == 1) {
      assert(x == 3.0 && y == 4.0);
    }
  }
  @override
  void onLabeledPolyEnd() => log.write(');');
  @override
  void onPushGroup(String name) => log.write('P($name);');
  @override
  void onPopGroup() => log.write('X;');
}

void main(List<String> args) {
  final String base = args[0];
  final Uint8List valid = load(base, 'valid.bin');
  final Uint8List padded = Uint8List(valid.length + 8)..setRange(8, 8 + valid.length, valid);
  final Uint8List sliced = Uint8List.sublistView(padded, 8);
  for (final Uint8List buf in <Uint8List>[valid, sliced]) {
    final Sink s = Sink();
    assert(NveTextScene.decode(buf, s) == null);
    assert(s.log.toString() == 'D;U;B;L();P(g1);P(g2);X;X;');
    assert(s.lastBare.isEmpty);
  }
  final Sink nulSink = Sink();
  assert(NveTextScene.decode(load(base, 'embedded_nul.bin'), nulSink) == null);
  assert(nulSink.lastBare == 'a\x00b' && nulSink.lastBare.length == 3);

  assert(NveTextScene.validate(load(base, 'over_max.bin')) == NveTextSceneError.sliceLenExceedsLimit);
  assert(NveTextScene.validate(load(base, 'u32_max.bin')) == NveTextSceneError.sliceLenExceedsLimit);
  assert(NveTextScene.validate(load(base, 'trunc_str_len.bin')) == NveTextSceneError.truncated);
  assert(NveTextScene.validate(load(base, 'trunc_pad.bin')) == NveTextSceneError.truncated);
  assert(NveTextScene.validate(load(base, 'non_zero_pad_rem1.bin')) == NveTextSceneError.nonZeroPadding);
  assert(NveTextScene.validate(load(base, 'non_zero_pad_rem2.bin')) == NveTextSceneError.nonZeroPadding);
  assert(NveTextScene.validate(load(base, 'non_zero_pad_rem3.bin')) == NveTextSceneError.nonZeroPadding);
  assert(NveTextScene.validate(load(base, 'bad_utf8_overlong.bin')) == NveTextSceneError.invalidUtf8);
  assert(NveTextScene.validate(load(base, 'bad_utf8_overlong3.bin')) == NveTextSceneError.invalidUtf8);
  assert(NveTextScene.validate(load(base, 'bad_utf8_overlong4.bin')) == NveTextSceneError.invalidUtf8);
  assert(NveTextScene.validate(load(base, 'bad_utf8_surrogate.bin')) == NveTextSceneError.invalidUtf8);
  assert(NveTextScene.validate(load(base, 'bad_utf8_gt_10ffff.bin')) == NveTextSceneError.invalidUtf8);
  assert(NveTextScene.validate(load(base, 'bad_utf8_trunc.bin')) == NveTextSceneError.invalidUtf8);
  assert(NveTextScene.validate(load(base, 'trailing.bin')) == NveTextSceneError.trailingBytes);
}
"#,
    )
    .expect("write dart driver");
    dart::analyze(&ddir);
    dart::run(&ddir, &driver, &[vec_dir]);
}

pub fn run_ts_driver(dir: &Path, vec_dir: &Path, ts_code: &str) {
    if !require_tool("node") {
        return;
    }
    let tdir = dir.join("ts_run");
    let hook = ts::prepare_offline_host_ts_pkg(&tdir);
    let gen_path = tdir.join("host_ts_pkg/src/generated/nve_text_scene.generated.ts");
    std::fs::write(&gen_path, ts_code).expect("write ts gen");
    std::fs::write(
        tdir.join("node_modules/@nativeview/host/src/generated/nve_text_scene.generated.ts"),
        ts_code,
    )
    .expect("write ts gen mirror");

    // Strict `tsc --noEmit` over the generated TypeScript file and `@nativeview/host` runtime modules.
    let tsconfig = tdir.join("tsconfig.json");
    std::fs::write(
        &tsconfig,
        ts::STRICT_TSCONFIG.replace(
            "\"./*.ts\"",
            "\"./host_ts_pkg/src/generated/nve_text_scene.generated.ts\"",
        ),
    )
    .expect("write tsconfig.json");
    ts::run_tsc_no_emit(&tsconfig);

    let driver = tdir.join("driver.ts");
    std::fs::write(
        &driver,
        r#"import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {
  decodeTextScene,
  NveTextSceneError,
  validateTextScene,
  type NveTextSceneSink,
} from './host_ts_pkg/src/generated/nve_text_scene.generated.ts';

const base = process.argv[2]!;
const load = (name: string): Uint8Array => new Uint8Array(fs.readFileSync(path.join(base, name)));

const valid = load('valid.bin');
const padded = new Uint8Array(valid.length + 8);
padded.set(valid, 8);
const sab = new SharedArrayBuffer(valid.length + 4);
const sabView = new Uint8Array(sab, 4, valid.length);
sabView.set(valid);
for (const buf of [valid, padded.subarray(8), sabView]) {
  let log = '';
  let lastBare = '';
  const sink: NveTextSceneSink = {
    onDrawText(x, size, color, text) {
      assert.equal(x, 12.5);
      assert.equal(size, 16.0);
      assert.equal(color, 0xff010203);
      assert.equal(text, 'caf\u00E9 \u65E5\u672C\u8A9E \u{1F680}');
      log += 'D;';
    },
    onDualText(font, body, weight) {
      assert.equal(font, '0123456789abcdef');
      assert.equal(body, '\uFEFFbom');
      assert.equal(weight, 700);
      log += 'U;';
    },
    onBareText(text) {
      lastBare = text;
      log += 'B;';
    },
    onLabeledPolyStart(count, label, width) {
      assert.equal(count, 2);
      assert.equal(label, 'A');
      assert.equal(width, 2.0);
      log += 'L(';
    },
    onLabeledPolyPoint(idx, x, y) {
      if (idx === 1) {
        assert.equal(x, 3.0);
        assert.equal(y, 4.0);
      }
    },
    onLabeledPolyEnd() { log += ');'; },
    onPushGroup(name) { log += `P(${name});`; },
    onPopGroup() { log += 'X;'; },
  };
  assert.equal(decodeTextScene(buf, sink), null);
  assert.equal(log, 'D;U;B;L();P(g1);P(g2);X;X;');
  assert.equal(lastBare, '');
}

let nulText = '';
assert.equal(
  decodeTextScene(load('embedded_nul.bin'), {
    onDrawText() {},
    onDualText() {},
    onBareText(t) { nulText = t; },
    onLabeledPolyStart() {},
    onLabeledPolyPoint() {},
    onLabeledPolyEnd() {},
    onPushGroup() {},
    onPopGroup() {},
  }),
  null,
);
assert.equal(nulText, 'a\0b');
assert.equal(nulText.length, 3);

assert.equal(validateTextScene(load('over_max.bin')), NveTextSceneError.SliceLenExceedsLimit);
assert.equal(validateTextScene(load('u32_max.bin')), NveTextSceneError.SliceLenExceedsLimit);
assert.equal(validateTextScene(load('trunc_str_len.bin')), NveTextSceneError.Truncated);
assert.equal(validateTextScene(load('trunc_pad.bin')), NveTextSceneError.Truncated);
assert.equal(validateTextScene(load('non_zero_pad_rem1.bin')), NveTextSceneError.NonZeroPadding);
assert.equal(validateTextScene(load('non_zero_pad_rem2.bin')), NveTextSceneError.NonZeroPadding);
assert.equal(validateTextScene(load('non_zero_pad_rem3.bin')), NveTextSceneError.NonZeroPadding);
assert.equal(validateTextScene(load('bad_utf8_overlong.bin')), NveTextSceneError.InvalidUtf8);
assert.equal(validateTextScene(load('bad_utf8_overlong3.bin')), NveTextSceneError.InvalidUtf8);
assert.equal(validateTextScene(load('bad_utf8_overlong4.bin')), NveTextSceneError.InvalidUtf8);
assert.equal(validateTextScene(load('bad_utf8_surrogate.bin')), NveTextSceneError.InvalidUtf8);
assert.equal(validateTextScene(load('bad_utf8_gt_10ffff.bin')), NveTextSceneError.InvalidUtf8);
assert.equal(validateTextScene(load('bad_utf8_trunc.bin')), NveTextSceneError.InvalidUtf8);
assert.equal(validateTextScene(load('trailing.bin')), NveTextSceneError.TrailingBytes);
"#,
    )
    .expect("write ts driver");

    let out = Command::new("node")
        .arg("--import")
        .arg(&hook)
        .arg(&driver)
        .arg(vec_dir)
        .output()
        .expect("run node ts driver");
    assert!(
        out.status.success(),
        "node TS driver failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
