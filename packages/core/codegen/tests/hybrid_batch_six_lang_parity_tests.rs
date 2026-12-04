//! 6-Language Identical-Byte Golden Vector Parity & Live Cross-Boundary Benchmarks
//! (`N = 1, 16, 64, 256`) for Direct-First Phase 5 (`#[batchable]` command-buffer codegen):
//! - `six_language_golden_byte_parity_across_rust_cpp_swift_kotlin_ts_and_dart`:
//!   Encodes the exact same `DesktopMenuBatch`, `NoteVaultBatch`, and `BatchKvBatch` command buffers
//!   AND executes `NoteVault` to produce the trailer-indexed reply buffer in ALL 6 languages
//!   (Rust, C++20, Swift 6, Kotlin, TypeScript, Dart) and asserts byte-for-byte identical hex output!
//! - `six_language_live_boundary_benchmarks` (`#[ignore]`; run with `-- --ignored --nocapture`):
//!   Builds with release optimization (`-O` / `-O2` / `-C opt-level=3` + JIT warmup) and measures
//!   individual `N` boundary calls vs single `submitBatch` crossing across Swift 6, Kotlin/JVM JNI,
//!   TypeScript/WASM32 on Node, and Dart FFI (`N = 1, 16, 64, 256`).

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::rustc::Rustc;
use common::swift::{SWIFT_STRICT, build_host_swift};
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const BATCH_SERVICES_SPEC: &str = include_str!("fixtures/batch_services.rs");

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_batch_six_lang_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn walk_ext(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            out.extend(walk_ext(&p, ext));
        } else if p.extension().and_then(|e| e.to_str()) == Some(ext) {
            out.push(p);
        }
    }
    out.sort();
    out
}

fn parse_kv_lines(stdout: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in stdout.lines() {
        if let Some((k, v)) = line.trim().split_once('=')
            && matches!(k, "MENU_REQ" | "VAULT_REQ" | "KV_REQ" | "VAULT_REP")
        {
            let lower: String = v.chars().map(|c| c.to_ascii_lowercase()).collect();
            map.insert(k.to_owned(), lower);
        }
    }
    map
}

fn find_jdk_include_dirs() -> Option<(PathBuf, PathBuf)> {
    let out = Command::new("java")
        .args(["-XshowSettings:properties", "-version"])
        .output()
        .ok()?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let home = combined
        .lines()
        .find_map(|line| line.trim().strip_prefix("java.home = ").map(PathBuf::from))?;
    let inc = home.join("include");
    if !inc.join("jni.h").is_file() {
        return None;
    }
    let plat = if cfg!(target_os = "macos") {
        inc.join("darwin")
    } else if cfg!(target_os = "linux") {
        inc.join("linux")
    } else if cfg!(target_os = "windows") {
        inc.join("win32")
    } else {
        return None;
    };
    plat.is_dir().then_some((inc, plat))
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

const RUST_PARITY_RS: &str = r#"
use std::collections::HashMap;
use std::sync::Mutex;
use batch_services::{
    BatchKvBatch, BatchRecord, DesktopMenuBatch, MenuItemKind, MenuRect, NoteVaultBackend,
    NoteVaultBatch, default_execute_note_vault_batch,
};

fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for byte in b {
        use std::fmt::Write;
        let _ = write!(&mut s, "{byte:02x}");
    }
    s
}

#[derive(Default)]
struct Vault(Mutex<HashMap<String, String>>);
impl NoteVaultBackend for Vault {
    fn put_note(&self, k: &str, v: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(k.to_owned(), v.to_owned());
        Ok(())
    }
    fn get_note(&self, k: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().unwrap().get(k).cloned())
    }
    fn delete_note(&self, k: &str) -> Result<bool, String> {
        Ok(self.0.lock().unwrap().remove(k).is_some())
    }
    fn echo_record(&self, rec: BatchRecord) -> Result<BatchRecord, String> { Ok(rec) }
    fn flush_sync(&self) -> Result<(), String> { Ok(()) }
}

fn main() {
    let mut mb = DesktopMenuBatch::new();
    mb.create_submenu(0, 10, "File")
        .add_item(10, 11, MenuItemKind::Checkable, "Save ✓")
        .set_item_checked(11, true)
        .set_rect(10, MenuRect { bounds: [1.0, 2.5, 100.0, 200.0], flags: 7 });

    let rec = BatchRecord {
        label: "rec".to_owned(),
        tags: vec![10, 20, 30],
        note: Some("hi 🌍".to_owned()),
        magic: [1, 2, 3, 4],
    };
    let mut vb = NoteVaultBatch::new();
    vb.put_note("k1", "val1");
    let _ = vb.get_note("k1");
    let _ = vb.delete_note("missing");
    let _ = vb.echo_record(rec.clone());

    let mut kb = BatchKvBatch::new();
    kb.put("a", &[0xDE, 0xAD]);
    let _ = kb.get("a");
    let _ = kb.inc_counter(5);
    let _ = kb.sum_vec(vec![1, 2, 3], [10, 20, 30, 40]);
    let _ = kb.echo_record(rec);

    let vault = Vault::default();
    let mut vault_rep = Vec::new();
    default_execute_note_vault_batch(&vault, vb.batch_bytes().unwrap(), &mut |b| {
        vault_rep = b.to_vec();
    })
    .unwrap();

    println!("MENU_REQ={}", hex(mb.batch_bytes().unwrap()));
    println!("VAULT_REQ={}", hex(vb.batch_bytes().unwrap()));
    println!("KV_REQ={}", hex(kb.batch_bytes().unwrap()));
    println!("VAULT_REP={}", hex(&vault_rep));
}
"#;

const CPP_PARITY_CPP: &str = r#"
#include <cstdio>
#include <map>
#include <string>
#include <vector>
#include "BatchServicesHybridSpec.generated.hpp"

static void print_hex(const char* key, std::span<const uint8_t> b) {
  std::printf("%s=", key);
  for (uint8_t x : b) std::printf("%02x", static_cast<unsigned>(x));
  std::printf("\n");
}

struct Vault final : nv::hybrid::HybridNoteVaultHost {
  std::map<std::string, std::string> m;
  void putNote(NvSurfaceToken, std::string_view k, std::string_view v) override {
    m[std::string(k)] = std::string(v);
  }
  std::optional<std::string> getNote(NvSurfaceToken, std::string_view k) override {
    auto it = m.find(std::string(k));
    return it == m.end() ? std::nullopt : std::optional<std::string>(it->second);
  }
  bool deleteNote(NvSurfaceToken, std::string_view k) override {
    return m.erase(std::string(k)) > 0;
  }
  nv::hybrid::BatchRecord echoRecord(NvSurfaceToken, const nv::hybrid::BatchRecord& rec) override {
    return rec;
  }
  void flushSync(NvSurfaceToken) override {}
  void syncRemote(NvSurfaceToken, uint64_t, std::string_view, std::function<void(int32_t, uint32_t)> done) override {
    done(NV_MOD_OK, 0u);
  }
};

int main() {
  nv::hybrid::DesktopMenuBatch mb;
  mb.createSubmenu(0u, 10u, "File")
    .addItem(10u, 11u, nv::hybrid::MenuItemKind::Checkable, "Save ✓")
    .setItemChecked(11u, true)
    .setRect(10u, nv::hybrid::MenuRect{{1.0f, 2.5f, 100.0f, 200.0f}, 7u});

  nv::hybrid::BatchRecord rec{"rec", {10u, 20u, 30u}, std::string("hi 🌍"), {1u, 2u, 3u, 4u}};
  nv::hybrid::NoteVaultBatch vb;
  vb.putNote("k1", "val1");
  (void)vb.getNote("k1");
  (void)vb.deleteNote("missing");
  (void)vb.echoRecord(rec);

  nv::hybrid::BatchKvBatch kb;
  const uint8_t dead[2] = {0xDEu, 0xADu};
  kb.put("a", dead);
  (void)kb.get("a");
  (void)kb.incCounter(5u);
  (void)kb.sumVec(std::vector<uint32_t>{1u, 2u, 3u}, std::array<uint16_t, 4>{10u, 20u, 30u, 40u});
  (void)kb.echoRecord(rec);

  Vault vault;
  nv::hybrid::NoteVaultHostRegistration reg(vault);
  nv::host::BytesSinkCollector ok_sink;
  nv::host::BytesSinkCollector err_sink;
  uint32_t fop = 0;
  const auto vb_bytes = vb.batchBytes();
  const int32_t rc = reg.ops()->submit_batch(
      reg.ops()->host_ctx, NvSurfaceToken{0u, 0u}, vb_bytes.data(), vb_bytes.size(), &fop,
      &nv::host::BytesSinkCollector::callback, &ok_sink,
      &nv::host::BytesSinkCollector::callback, &err_sink);
  if (rc != NV_MOD_OK) return 1;

  print_hex("MENU_REQ", mb.batchBytes());
  print_hex("VAULT_REQ", vb.batchBytes());
  print_hex("KV_REQ", kb.batchBytes());
  print_hex("VAULT_REP", ok_sink.bytes());
  return 0;
}
"#;

const SWIFT_PARITY_SWIFT: &str = r#"
import Foundation
import NativeViewHost

func hex(_ b: [UInt8]) -> String {
    b.map { String(format: "%02x", $0) }.joined()
}

final class Vault: HybridNoteVaultHost, @unchecked Sendable {
    var m: [String: String] = [:]
    func putNote(surface: NvSurfaceToken, key: String, body: String) throws { m[key] = body }
    func getNote(surface: NvSurfaceToken, key: String) throws -> String? { m[key] }
    func deleteNote(surface: NvSurfaceToken, key: String) throws -> Bool { m.removeValue(forKey: key) != nil }
    func echoRecord(surface: NvSurfaceToken, rec: BatchRecord) throws -> BatchRecord { rec }
    func flushSync(surface: NvSurfaceToken) throws {}
    func syncRemote(surface: NvSurfaceToken, requestId: UInt64, token: String, completion: @escaping @Sendable (Result<UInt32, DirectError>) -> Void) {
        completion(.success(0))
    }
}

var mb = DesktopMenuBatch()
mb.createSubmenu(parentId: 0, submenuId: 10, title: "File")
mb.addItem(menuId: 10, itemId: 11, kind: .checkable, label: "Save ✓")
mb.setItemChecked(itemId: 11, checked: true)
mb.setRect(menuId: 10, rect: MenuRect(bounds: [1.0, 2.5, 100.0, 200.0], flags: 7))

let rec = BatchRecord(label: "rec", tags: [10, 20, 30], note: "hi 🌍", magic: [1, 2, 3, 4])
var vb = NoteVaultBatch()
vb.putNote(key: "k1", body: "val1")
_ = vb.getNote(key: "k1")
_ = vb.deleteNote(key: "missing")
_ = vb.echoRecord(rec: rec)

var kb = BatchKvBatch()
kb.put(key: "a", value: [0xDE, 0xAD])
_ = kb.get(key: "a")
_ = kb.incCounter(delta: 5)
_ = kb.sumVec(xs: [1, 2, 3], fixed: [10, 20, 30, 40])
_ = kb.echoRecord(rec: rec)

let vault = Vault()
let rep = try vault.executeBatch(surface: NvSurfaceToken(surface_id: 0, reload_gen: 0), cmds: try vb.batchBytes())

print("MENU_REQ=\(hex(try mb.batchBytes()))")
print("VAULT_REQ=\(hex(try vb.batchBytes()))")
print("KV_REQ=\(hex(try kb.batchBytes()))")
print("VAULT_REP=\(hex(rep))")
"#;

const KOTLIN_PARITY_KT: &str = r#"
package io.github.nativeview.hybrid

fun hex(b: ByteArray): String = b.joinToString("") { "%02x".format(it.toInt() and 0xFF) }

class Vault : HybridNoteVaultHost {
    private val m = HashMap<String, String>()
    override fun putNote(surfaceToken: Long, key: String, body: String) { m[key] = body }
    override fun getNote(surfaceToken: Long, key: String): String? = m[key]
    override fun deleteNote(surfaceToken: Long, key: String): Boolean = m.remove(key) != null
    override fun echoRecord(surfaceToken: Long, rec: BatchRecord): BatchRecord = rec
    override fun flushSync(surfaceToken: Long) {}
    override fun syncRemote(surfaceToken: Long, requestId: Long, token: String, onDone: (Int, Int?) -> Unit) {
        onDone(0, 0)
    }
}

fun main() {
    val mb = DesktopMenuBatch()
        .createSubmenu(0, 10, "File")
        .addItem(10, 11, MenuItemKind.Checkable, "Save ✓")
        .setItemChecked(11, true)
        .setRect(10, MenuRect(listOf(1.0f, 2.5f, 100.0f, 200.0f), 7))

    val rec = BatchRecord("rec", listOf(10, 20, 30), "hi 🌍", listOf(1, 2, 3, 4))
    val vb = NoteVaultBatch()
    vb.putNote("k1", "val1")
    vb.getNote("k1")
    vb.deleteNote("missing")
    vb.echoRecord(rec)

    val kb = BatchKvBatch()
    kb.put("a", byteArrayOf(0xDE.toByte(), 0xAD.toByte()))
    kb.get("a")
    kb.incCounter(5L)
    kb.sumVec(listOf(1, 2, 3), listOf(10, 20, 30, 40))
    kb.echoRecord(rec)

    val rep = Vault().executeBatch(0L, vb.batchBytes())
    println("MENU_REQ=${hex(mb.batchBytes())}")
    println("VAULT_REQ=${hex(vb.batchBytes())}")
    println("KV_REQ=${hex(kb.batchBytes())}")
    println("VAULT_REP=${hex(rep)}")
}
"#;

const TS_PARITY_TS: &str = r#"
import * as _nv from '@nativeview/host';
import {
  BatchKvBatch,
  DesktopMenuBatch,
  MenuItemKind,
  NoteVaultBatch,
  createNoteVaultHostWireDispatcher,
  type BatchRecord,
  type HybridNoteVaultHost,
} from './batch_services_hybrid.generated.ts';

function hex(b: Uint8Array): string {
  return Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
}

const mb = new DesktopMenuBatch()
  .createSubmenu(0, 10, 'File')
  .addItem(10, 11, MenuItemKind.Checkable, 'Save ✓')
  .setItemChecked(11, true)
  .setRect(10, { bounds: [1.0, 2.5, 100.0, 200.0], flags: 7 });

const rec: BatchRecord = { label: 'rec', tags: [10, 20, 30], note: 'hi 🌍', magic: [1, 2, 3, 4] };
const vb = new NoteVaultBatch();
vb.putNote('k1', 'val1');
vb.getNote('k1');
vb.deleteNote('missing');
vb.echoRecord(rec);

const kb = new BatchKvBatch();
kb.put('a', Uint8Array.of(0xde, 0xad));
kb.get('a');
kb.incCounter(5n);
kb.sumVec([1, 2, 3], [10, 20, 30, 40]);
kb.echoRecord(rec);

const map = new Map<string, string>();
const vault: HybridNoteVaultHost = {
  putNote(k, v) { map.set(k, v); },
  getNote(k) { return map.get(k) ?? null; },
  deleteNote(k) { return map.delete(k); },
  echoRecord(r) { return r; },
  flushSync() {},
  syncRemote() { return 0; },
};
const disp = createNoteVaultHostWireDispatcher(vault);
const framed = disp.dispatchSync(_nv.NV_DIRECT_METHOD_SUBMIT_BATCH, vb.batchBytes());
const rep = _nv.decodeWireBatchReply(framed, true);

console.log(`MENU_REQ=${hex(mb.batchBytes())}`);
console.log(`VAULT_REQ=${hex(vb.batchBytes())}`);
console.log(`KV_REQ=${hex(kb.batchBytes())}`);
console.log(`VAULT_REP=${hex(rep)}`);
"#;

const DART_PARITY_DART: &str = r#"
import 'dart:typed_data';
import 'package:nv_batch_six_parity/batch_services_hybrid.generated.dart';
import 'package:nativeview_host/nv_host_ffi.dart' show NvSurfaceToken, nvSurfaceToken;

String hex(Uint8List b) => b.map((x) => x.toRadixString(16).padLeft(2, '0')).join();

final class _Vault extends HybridNoteVaultHost {
  final Map<String, String> _m = <String, String>{};
  @override
  void putNote(NvSurfaceToken surface, String key, String body) => _m[key] = body;
  @override
  String? getNote(NvSurfaceToken surface, String key) => _m[key];
  @override
  bool deleteNote(NvSurfaceToken surface, String key) => _m.remove(key) != null;
  @override
  BatchRecord echoRecord(NvSurfaceToken surface, BatchRecord rec) => rec;
  @override
  Future<int> syncRemote(NvSurfaceToken surface, String token, {int requestId = 0}) async => 0;
}

void main() {
  final mb = DesktopMenuBatch()
    ..createSubmenu(0, 10, 'File')
    ..addItem(10, 11, MenuItemKind.checkable, 'Save ✓')
    ..setItemChecked(11, true)
    ..setRect(10, const MenuRect(bounds: <double>[1.0, 2.5, 100.0, 200.0], flags: 7));

  const rec = BatchRecord(label: 'rec', tags: <int>[10, 20, 30], note: 'hi 🌍', magic: <int>[1, 2, 3, 4]);
  final vb = NoteVaultBatch();
  vb.putNote('k1', 'val1');
  vb.getNote('k1');
  vb.deleteNote('missing');
  vb.echoRecord(rec);

  final kb = BatchKvBatch();
  kb.put('a', Uint8List.fromList(<int>[0xDE, 0xAD]));
  kb.getValue('a');
  kb.incCounter(5);
  kb.sumVec(<int>[1, 2, 3], <int>[10, 20, 30, 40]);
  kb.echoRecord(rec);

  final rep = _Vault().executeBatch(nvSurfaceToken(), vb.batchBytes());
  print('MENU_REQ=${hex(mb.batchBytes())}');
  print('VAULT_REQ=${hex(vb.batchBytes())}');
  print('KV_REQ=${hex(kb.batchBytes())}');
  print('VAULT_REP=${hex(rep)}');
}
"#;

#[test]
fn six_language_golden_byte_parity_across_rust_cpp_swift_kotlin_ts_and_dart() {
    let dir = temp_test_dir("golden");
    let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
    for target in [
        HybridTarget::Rust,
        HybridTarget::Cpp,
        HybridTarget::Swift,
        HybridTarget::Kotlin,
        HybridTarget::TypeScript,
    ] {
        generate_hybrid_target(&spec, target)
            .expect("generate batch_services")
            .write_to_dir(&dir)
            .expect("write batch_services");
    }

    // 1. Rust golden reference
    let rustc = Rustc::locate();
    let rlib = rustc.build_lib(&dir, "batch_services", &dir.join("batch_services_hybrid.generated.rs"));
    let rust_main = dir.join("parity_main.rs");
    std::fs::write(&rust_main, RUST_PARITY_RS).unwrap();
    let rust_exe = dir.join("rust_parity");
    rustc.build(&dir, &[], &[("batch_services", rlib.as_path())], &rust_main, &rust_exe);
    let rust_run = Command::new(&rust_exe).output().expect("run rust parity");
    assert!(rust_run.status.success(), "rust parity failed:\n{}", String::from_utf8_lossy(&rust_run.stderr));
    let golden = parse_kv_lines(&String::from_utf8_lossy(&rust_run.stdout));
    assert_eq!(golden.len(), 4, "expected 4 golden keys from Rust, got {golden:?}");

    let mut checked_langs = vec!["Rust"];

    // 2. C++20
    if common::tool_available("clang++") || common::tool_available("c++") {
        let host_cxx_inc = workspace_root().join("packages/core/host-cxx/include");
        let cpp_src = dir.join("cpp_parity.cpp");
        std::fs::write(&cpp_src, CPP_PARITY_CPP).unwrap();
        let cpp_exe = dir.join("cpp_parity");
        let out = Command::new("c++")
            .args(["-std=c++20", "-Wall", "-Wextra", "-Werror"])
            .arg(format!("-I{}", dir.display()))
            .arg(format!("-I{}", host_cxx_inc.display()))
            .arg(&cpp_src)
            .arg("-o")
            .arg(&cpp_exe)
            .output()
            .expect("compile cpp parity");
        assert!(out.status.success(), "cpp parity compile failed:\n{}", String::from_utf8_lossy(&out.stderr));
        let run = Command::new(&cpp_exe).output().expect("run cpp parity");
        assert!(run.status.success(), "cpp parity run failed");
        let got = parse_kv_lines(&String::from_utf8_lossy(&run.stdout));
        assert_eq!(got, golden, "C++20 byte parity mismatch vs Rust!");
        checked_langs.push("C++20");
    }

    // 3. Swift 6
    if common::tool_available("swiftc") {
        let swift_dir = dir.join("swift_build");
        std::fs::create_dir_all(&swift_dir).unwrap();
        let host = build_host_swift(&swift_dir, &[]);
        let abi_h = dir.join("BatchServicesHybridAbi.generated.h");
        let swift_gen = dir.join("BatchServicesHybridSpec.generated.swift");
        // Swift parity driver needs stub C symbols only for linker if BatchKvDirectClient references them;
        // build against our minimal Rust staticlib!
        let provider_rs = dir.join("stub_provider.rs");
        std::fs::write(
            &provider_rs,
            "use batch_services::{BatchKvHybrid, BatchRecord}; use nativeview_abi::NvModStatus;\n\
             #[derive(Default)] struct S; impl BatchKvHybrid for S {\n\
             fn put(&mut self, _: &str, _: &[u8]) -> Result<(), NvModStatus> { Ok(()) }\n\
             fn get(&mut self, _: &str) -> Result<Option<Vec<u8>>, NvModStatus> { Ok(None) }\n\
             fn inc_counter(&mut self, _: u64) -> u64 { 0 }\n\
             fn sum_vec(&mut self, _: Vec<u32>, _: [u16; 4]) -> u64 { 0 }\n\
             fn echo_record(&mut self, r: BatchRecord) -> Result<BatchRecord, NvModStatus> { Ok(r) }\n\
             fn non_batch_ping(&mut self) -> u32 { 0 }\n\
             } batch_services::export_batch_kv_direct!(S);\n",
        )
        .unwrap();
        let staticlib = dir.join("libstub_provider.a");
        rustc.build(&dir, &["--crate-type=staticlib"], &[("batch_services", rlib.as_path())], &provider_rs, &staticlib);
        let swift_main = swift_dir.join("main.swift");
        std::fs::write(&swift_main, SWIFT_PARITY_SWIFT).unwrap();
        let swift_exe = dir.join("swift_parity");
        let mut cmd = Command::new("swiftc");
        cmd.args(SWIFT_STRICT).arg("-import-objc-header").arg(&abi_h);
        host.search_args(&mut cmd);
        cmd.arg(&swift_main).arg(&swift_gen).arg(&staticlib);
        host.lib_args(&mut cmd);
        cmd.arg("-o").arg(&swift_exe);
        let out = cmd.output().expect("compile swift parity");
        assert!(out.status.success(), "swift parity compile failed:\n{}", String::from_utf8_lossy(&out.stderr));
        let run = Command::new(&swift_exe).output().expect("run swift parity");
        assert!(run.status.success(), "swift parity run failed");
        let got = parse_kv_lines(&String::from_utf8_lossy(&run.stdout));
        assert_eq!(got, golden, "Swift 6 byte parity mismatch vs Rust!");
        checked_langs.push("Swift 6");
    }

    // 4. Kotlin / JVM
    if common::tool_available("kotlinc") && common::tool_available("javac") && common::tool_available("java") {
        let host_classes = dir.join("host-java");
        let host_sources = walk_ext(&workspace_root().join("packages/core/host-java/src/main"), "java");
        let jc = Command::new("javac")
            .args(["--release", "11", "-Xlint:all", "-Werror", "-d"])
            .arg(&host_classes)
            .args(&host_sources)
            .output()
            .expect("javac");
        assert!(jc.status.success(), "javac failed:\n{}", String::from_utf8_lossy(&jc.stderr));
        let kt_main = dir.join("ParityMain.kt");
        std::fs::write(&kt_main, KOTLIN_PARITY_KT).unwrap();
        let jar = dir.join("parity-kt.jar");
        let kc = Command::new("kotlinc")
            .args(["-Werror", "-jvm-target", "11", "-cp"])
            .arg(&host_classes)
            .arg(dir.join("BatchServicesHybridSpec.generated.kt"))
            .arg(&kt_main)
            .args(["-include-runtime", "-d"])
            .arg(&jar)
            .output()
            .expect("kotlinc");
        assert!(kc.status.success(), "kotlinc failed:\n{}", String::from_utf8_lossy(&kc.stderr));
        let cp = format!("{}{}{}", jar.display(), if cfg!(windows) { ";" } else { ":" }, host_classes.display());
        let jr = Command::new("java")
            .args(["-cp", &cp, "io.github.nativeview.hybrid.ParityMainKt"])
            .output()
            .expect("java");
        assert!(jr.status.success(), "java parity failed:\n{}", String::from_utf8_lossy(&jr.stderr));
        let got = parse_kv_lines(&String::from_utf8_lossy(&jr.stdout));
        assert_eq!(got, golden, "Kotlin byte parity mismatch vs Rust!");
        checked_langs.push("Kotlin");
    }

    // 5. TypeScript / Node
    if common::tool_available("node") {
        let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
        std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
        let ts_main = dir.join("parity.ts");
        std::fs::write(&ts_main, TS_PARITY_TS).unwrap();
        let stdout = common::ts::run_node(&hook, &ts_main);
        let got = parse_kv_lines(&stdout);
        assert_eq!(got, golden, "TypeScript byte parity mismatch vs Rust!");
        checked_langs.push("TypeScript");
    }

    // 6. Dart VM
    if common::tool_available("dart") {
        let dart_dir = dir.join("dart_pkg");
        let lib_dir = dart_dir.join("lib");
        let bin_dir = dart_dir.join("bin");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::create_dir_all(&bin_dir).unwrap();
        common::dart::setup_offline_dart_pkg(&dart_dir, "nv_batch_six_parity");
        generate_hybrid_target(&spec, HybridTarget::Dart)
            .expect("generate Dart")
            .write_to_dir(&lib_dir)
            .expect("write Dart");
        let dart_main = bin_dir.join("parity.dart");
        std::fs::write(&dart_main, DART_PARITY_DART).unwrap();
        let stdout = common::dart::run(&dart_dir, &dart_main, &[]);
        let got = parse_kv_lines(&stdout);
        assert_eq!(got, golden, "Dart byte parity mismatch vs Rust!");
        checked_langs.push("Dart");
    }

    assert_eq!(
        checked_langs.len(),
        6,
        "expected all 6 languages verified on this host, only verified: {checked_langs:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

const BENCH_RUST_PROVIDER_RS: &str = r#"
use batch_services::{BatchKvHybrid, BatchRecord};
use nativeview_abi::NvModStatus;

#[cfg(target_arch = "wasm32")]
nativeview_abi::export_wasm_direct_alloc!();

#[derive(Default)]
struct FastKv {
    counter: u64,
}
impl BatchKvHybrid for FastKv {
    fn put(&mut self, _key: &str, value: &[u8]) -> Result<(), NvModStatus> {
        self.counter = self.counter.wrapping_add(value.len() as u64);
        Ok(())
    }
    fn get(&mut self, _key: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
        self.counter = self.counter.wrapping_add(1);
        Ok(Some(vec![1, 2, 3, 4, 5, 6, 7, 8]))
    }
    fn inc_counter(&mut self, delta: u64) -> u64 {
        self.counter = self.counter.wrapping_add(delta);
        self.counter
    }
    fn sum_vec(&mut self, xs: Vec<u32>, fixed: [u16; 4]) -> u64 {
        xs.into_iter().map(u64::from).sum::<u64>() + fixed.into_iter().map(u64::from).sum::<u64>()
    }
    fn echo_record(&mut self, rec: BatchRecord) -> Result<BatchRecord, NvModStatus> {
        Ok(rec)
    }
    fn non_batch_ping(&mut self) -> u32 {
        self.counter as u32
    }
}
batch_services::export_batch_kv_direct!(FastKv);
"#;

/// Release-optimized live cross-boundary benchmarks (`N = 1, 16, 64, 256` individual `put` calls vs
/// single `submitBatch` crossing) across Swift 6, Kotlin/JVM JNI, TypeScript/WASM32, and Dart FFI.
/// Run via: `cargo test --locked -p nativeview-codegen --test hybrid_batch_six_lang_parity_tests -- --ignored --nocapture`
#[test]
#[ignore]
fn six_language_live_boundary_benchmarks() {
    let dir = temp_test_dir("bench");
    let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
    for target in [
        HybridTarget::Rust,
        HybridTarget::Cpp,
        HybridTarget::Swift,
        HybridTarget::Kotlin,
        HybridTarget::TypeScript,
    ] {
        generate_hybrid_target(&spec, target)
            .expect("generate")
            .write_to_dir(&dir)
            .expect("write");
    }

    let rustc = Rustc::locate();
    let rlib = dir.join("libbatch_services_opt.rlib");
    rustc.build(
        &dir,
        &["-C", "opt-level=3", "--crate-type=lib", "--crate-name=batch_services"],
        &[],
        &dir.join("batch_services_hybrid.generated.rs"),
        &rlib,
    );
    let provider_rs = dir.join("bench_provider.rs");
    std::fs::write(&provider_rs, BENCH_RUST_PROVIDER_RS).unwrap();
    let staticlib = dir.join("libbench_kv.a");
    rustc.build(
        &dir,
        &["-C", "opt-level=3", "--crate-type=staticlib"],
        &[("batch_services", rlib.as_path())],
        &provider_rs,
        &staticlib,
    );
    let cdylib = dir.join(format!(
        "{}bench_kv.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    ));
    rustc.build(
        &dir,
        &["-C", "opt-level=3", "--crate-type=cdylib"],
        &[("batch_services", rlib.as_path())],
        &provider_rs,
        &cdylib,
    );

    println!("\n=== Phase 5 Slice 2 Live Cross-Boundary Benchmarks (BatchKv.put & BatchKv.get reply decode x N, release -O/-O3) ===");

    // 1. Swift 6 (-O) -> Rust (-C opt-level=3)
    if common::tool_available("swiftc") {
        let swift_dir = dir.join("swift_b");
        std::fs::create_dir_all(&swift_dir).unwrap();
        let host = build_host_swift(&swift_dir, &["-O"]);
        let main_s = swift_dir.join("main.swift");
        std::fs::write(
            &main_s,
            r#"
import Foundation
import NativeViewHost
let kv = try BatchKvDirectClient()
let payload: [UInt8] = [1, 2, 3, 4, 5, 6, 7, 8]
var batch = BatchKvBatch(capacity: 8192)
var expectedCounter: UInt64 = 0
var replyBytes: UInt64 = 0
for n in [1, 16, 64, 256] {
    let iters = n <= 16 ? 20000 : (n <= 64 ? 8000 : 2000)
    for _ in 0..<200 {
        batch.resetBatch()
        for _ in 0..<n { batch.put(key: "item", value: payload) }
        _ = try kv.submitBatch(batch)
        expectedCounter &+= UInt64(n) * 8
    }
    let t0 = DispatchTime.now().uptimeNanoseconds
    for _ in 0..<iters {
        for _ in 0..<n { try kv.put(key: "item", value: payload) }
    }
    expectedCounter &+= UInt64(iters) * UInt64(n) * 8
    let indivNs = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(iters)

    let t1 = DispatchTime.now().uptimeNanoseconds
    for _ in 0..<iters {
        batch.resetBatch()
        for _ in 0..<n { batch.put(key: "item", value: payload) }
        _ = try kv.submitBatch(batch)
    }
    expectedCounter &+= UInt64(iters) * UInt64(n) * 8
    let batchNs = Double(DispatchTime.now().uptimeNanoseconds - t1) / Double(iters)
    print(String(format: "Swift6->Rust    put N=%3d | indiv=%8.0f ns (%6.1f ns/op) | batch=%8.0f ns (%6.1f ns/op) | speedup=%.2fx",
        n, indivNs, indivNs / Double(n), batchNs, batchNs / Double(n), indivNs / batchNs))

    // Reply-decoding benchmark (BatchKv.get -> BatchReplyTable.parse + read every token)
    let getIters = n <= 16 ? 10000 : (n <= 64 ? 4000 : 1000)
    let tg0 = DispatchTime.now().uptimeNanoseconds
    for _ in 0..<getIters {
        for _ in 0..<n {
            if let v = try kv.get(key: "item") { replyBytes &+= UInt64(v.count) }
        }
    }
    expectedCounter &+= UInt64(getIters) * UInt64(n)
    let getIndivNs = Double(DispatchTime.now().uptimeNanoseconds - tg0) / Double(getIters)

    var toks: [BatchReplyToken<[UInt8]?>] = []
    toks.reserveCapacity(n)
    let tg1 = DispatchTime.now().uptimeNanoseconds
    for _ in 0..<getIters {
        batch.resetBatch()
        toks.removeAll(keepingCapacity: true)
        for _ in 0..<n { toks.append(batch.get(key: "item")) }
        let rep = try kv.submitBatch(batch)
        for tok in toks {
            if let v = try rep.read(tok) { replyBytes &+= UInt64(v.count) }
        }
    }
    expectedCounter &+= UInt64(getIters) * UInt64(n)
    let getBatchNs = Double(DispatchTime.now().uptimeNanoseconds - tg1) / Double(getIters)
    print(String(format: "Swift6->Rust    get N=%3d | indiv=%8.0f ns (%6.1f ns/op) | batch=%8.0f ns (%6.1f ns/op) | speedup=%.2fx",
        n, getIndivNs, getIndivNs / Double(n), getBatchNs, getBatchNs / Double(n), getIndivNs / getBatchNs))
}
let ping = try kv.nonBatchPing()
guard ping == UInt32(truncatingIfNeeded: expectedCounter), replyBytes > 0 else {
    fputs("Swift bench checksum mismatch: ping=\(ping) expected=\(UInt32(truncatingIfNeeded: expectedCounter)) replyBytes=\(replyBytes)\n", stderr)
    exit(1)
}
"#,
        )
        .unwrap();
        let exe = dir.join("bench_swift");
        let mut cmd = Command::new("swiftc");
        cmd.args(SWIFT_STRICT)
            .arg("-O")
            .arg("-import-objc-header")
            .arg(dir.join("BatchServicesHybridAbi.generated.h"));
        host.search_args(&mut cmd);
        cmd.arg(&main_s)
            .arg(dir.join("BatchServicesHybridSpec.generated.swift"))
            .arg(&staticlib);
        host.lib_args(&mut cmd);
        cmd.arg("-o").arg(&exe);
        let build_out = cmd.output().expect("run swiftc bench");
        assert!(
            build_out.status.success(),
            "swift bench build failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&build_out.stdout),
            String::from_utf8_lossy(&build_out.stderr)
        );
        let out = Command::new(&exe).output().unwrap();
        assert!(out.status.success());
        print!("{}", String::from_utf8_lossy(&out.stdout));
    }

    // 2. Kotlin / JVM JNI (-O2 C++ + warmed JVM) -> Rust (-C opt-level=3)
    if let Some((jdk_inc, jdk_plat)) = find_jdk_include_dirs() {
        let host_cxx_inc = workspace_root().join("packages/core/host-cxx/include");
        let jni_dylib = dir.join(format!(
            "{}bench_jni.{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_EXTENSION
        ));
        let mut cc = Command::new("c++");
        cc.args(["-std=c++20", "-O2", "-fPIC"]);
        if cfg!(target_os = "macos") { cc.arg("-dynamiclib"); } else { cc.arg("-shared"); }
        cc.arg(format!("-I{}", jdk_inc.display()))
            .arg(format!("-I{}", jdk_plat.display()))
            .arg(format!("-I{}", dir.display()))
            .arg(format!("-I{}", host_cxx_inc.display()))
            .arg(dir.join("BatchServicesHybridJni.generated.cpp"))
            .arg(&staticlib)
            .arg("-o")
            .arg(&jni_dylib);
        assert!(cc.output().unwrap().status.success(), "jni bench build failed");

        let host_classes = dir.join("host-java");
        let host_sources = walk_ext(&workspace_root().join("packages/core/host-java/src/main"), "java");
        assert!(Command::new("javac").args(["--release", "11", "-d"]).arg(&host_classes).args(&host_sources).output().unwrap().status.success());
        let kt_src = dir.join("BenchKt.kt");
        std::fs::write(
            &kt_src,
            r#"
package io.github.nativeview.hybrid
import io.github.nativeview.host.BatchRuntime

fun main(args: Array<String>) {
    System.load(args[0])
    val kv = BatchKvDirectClient.create()
    val payload = byteArrayOf(1, 2, 3, 4, 5, 6, 7, 8)
    val batch = BatchKvBatch(8192)
    var expectedCounter = 0L
    var replyBytes = 0L
    for (n in intArrayOf(1, 16, 64, 256)) {
        val iters = if (n <= 16) 20000 else if (n <= 64) 8000 else 2000
        for (w in 0 until 2000) {
            batch.resetBatch()
            for (i in 0 until n) batch.put("item", payload)
            kv.submitBatch(batch)
            kv.put("item", payload)
            expectedCounter += (n.toLong() + 1L) * 8L
        }
        val t0 = System.nanoTime()
        for (it in 0 until iters) {
            for (i in 0 until n) kv.put("item", payload)
        }
        expectedCounter += iters.toLong() * n.toLong() * 8L
        val indivNs = (System.nanoTime() - t0).toDouble() / iters.toDouble()
        val t1 = System.nanoTime()
        for (it in 0 until iters) {
            batch.resetBatch()
            for (i in 0 until n) batch.put("item", payload)
            kv.submitBatch(batch)
        }
        expectedCounter += iters.toLong() * n.toLong() * 8L
        val batchNs = (System.nanoTime() - t1).toDouble() / iters.toDouble()
        println(String.format("KotlinJNI->Rust put N=%3d | indiv=%8.0f ns (%6.1f ns/op) | batch=%8.0f ns (%6.1f ns/op) | speedup=%.2fx",
            n, indivNs, indivNs / n, batchNs, batchNs / n, indivNs / batchNs))

        val getIters = if (n <= 16) 10000 else if (n <= 64) 4000 else 1000
        val toks = ArrayList<BatchRuntime.BatchReplyToken<ByteArray?>>(n)
        for (w in 0 until 500) {
            batch.resetBatch()
            toks.clear()
            for (i in 0 until n) toks.add(batch.get("item"))
            val rep = kv.submitBatch(batch)
            for (tok in toks) { val v = rep.read(tok); if (v != null) replyBytes += v.size }
            val sv = kv.get("item"); if (sv != null) replyBytes += sv.size
            expectedCounter += n.toLong() + 1L
        }
        val tg0 = System.nanoTime()
        for (it in 0 until getIters) {
            for (i in 0 until n) { val v = kv.get("item"); if (v != null) replyBytes += v.size }
        }
        expectedCounter += getIters.toLong() * n.toLong()
        val getIndivNs = (System.nanoTime() - tg0).toDouble() / getIters.toDouble()
        val tg1 = System.nanoTime()
        for (it in 0 until getIters) {
            batch.resetBatch()
            toks.clear()
            for (i in 0 until n) toks.add(batch.get("item"))
            val rep = kv.submitBatch(batch)
            for (tok in toks) { val v = rep.read(tok); if (v != null) replyBytes += v.size }
        }
        expectedCounter += getIters.toLong() * n.toLong()
        val getBatchNs = (System.nanoTime() - tg1).toDouble() / getIters.toDouble()
        println(String.format("KotlinJNI->Rust get N=%3d | indiv=%8.0f ns (%6.1f ns/op) | batch=%8.0f ns (%6.1f ns/op) | speedup=%.2fx",
            n, getIndivNs, getIndivNs / n, getBatchNs, getBatchNs / n, getIndivNs / getBatchNs))
    }
    val ping = kv.nonBatchPing()
    if (ping != expectedCounter.toInt() || replyBytes <= 0L) {
        throw AssertionError("Kotlin bench checksum mismatch: ping=$ping expected=${expectedCounter.toInt()} replyBytes=$replyBytes")
    }
    kv.close()
}
"#,
        )
        .unwrap();
        let jar = dir.join("bench-kt.jar");
        assert!(Command::new("kotlinc").args(["-jvm-target", "11", "-cp"]).arg(&host_classes).arg(dir.join("BatchServicesHybridSpec.generated.kt")).arg(&kt_src).args(["-include-runtime", "-d"]).arg(&jar).output().unwrap().status.success());
        let cp = format!("{}{}{}", jar.display(), if cfg!(windows) { ";" } else { ":" }, host_classes.display());
        let out = Command::new("java").args(["-cp", &cp, "io.github.nativeview.hybrid.BenchKtKt"]).arg(&jni_dylib).output().unwrap();
        assert!(out.status.success(), "kt bench failed:\n{}", String::from_utf8_lossy(&out.stderr));
        print!("{}", String::from_utf8_lossy(&out.stdout));
    }

    // 3. TypeScript / WASM32 (-C opt-level=3 wasm on warmed Node V8)
    if let Some(wasm_rustc) = Rustc::locate_wasm32() {
        let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
        let gen_rlib = dir.join("libbatch_services_w.rlib");
        wasm_rustc.build(
            &dir,
            &["-C", "opt-level=3", "--target=wasm32-unknown-unknown", "--crate-type=lib", "--crate-name=batch_services"],
            &[],
            &dir.join("batch_services_hybrid.generated.rs"),
            &gen_rlib,
        );
        let wasm_bin = dir.join("bench.wasm");
        wasm_rustc.build(
            &dir,
            &["-C", "opt-level=3", "--target=wasm32-unknown-unknown", "--crate-type=cdylib"],
            &[("batch_services", gen_rlib.as_path())],
            &provider_rs,
            &wasm_bin,
        );
        let b64 = encode_base64(&std::fs::read(&wasm_bin).unwrap());
        std::fs::write(dir.join("bench_wasm.ts"), format!("export const W = Uint8Array.from(atob('{b64}'), (c) => c.charCodeAt(0));\n")).unwrap();
        std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
        let ts_bench = dir.join("bench.ts");
        std::fs::write(
            &ts_bench,
            r#"
import * as _nv from '@nativeview/host';
import { W } from './bench_wasm.ts';
import { BatchKvBatch, BatchKvDirectWasmClient, type BatchKvDirectWasmExports } from './batch_services_hybrid.generated.ts';

const sinks = new _nv.DirectWasmSinkTable();
const { instance } = await WebAssembly.instantiate(W.slice(), sinks.imports());
const kv = new BatchKvDirectWasmClient(instance.exports as unknown as BatchKvDirectWasmExports, sinks);
const payload = Uint8Array.of(1, 2, 3, 4, 5, 6, 7, 8);
const batch = new BatchKvBatch(8192);
let expectedCounter = 0n;
let replyBytes = 0;
for (const n of [1, 16, 64, 256]) {
  const iters = n <= 16 ? 10000 : n <= 64 ? 4000 : 1500;
  for (let w = 0; w < 500; w++) {
    batch.resetBatch();
    for (let i = 0; i < n; i++) batch.put('item', payload);
    kv.submitBatch(batch);
    kv.put('item', payload);
    expectedCounter += BigInt(n + 1) * 8n;
  }
  const t0 = performance.now();
  for (let it = 0; it < iters; it++) {
    for (let i = 0; i < n; i++) kv.put('item', payload);
  }
  expectedCounter += BigInt(iters) * BigInt(n) * 8n;
  const indivNs = ((performance.now() - t0) * 1e6) / iters;
  const t1 = performance.now();
  for (let it = 0; it < iters; it++) {
    batch.resetBatch();
    for (let i = 0; i < n; i++) batch.put('item', payload);
    kv.submitBatch(batch);
  }
  expectedCounter += BigInt(iters) * BigInt(n) * 8n;
  const batchNs = ((performance.now() - t1) * 1e6) / iters;
  console.log(
    `TS/WASM32->Rust put N=${String(n).padStart(3)} | indiv=${indivNs.toFixed(0).padStart(8)} ns (${(indivNs / n).toFixed(1).padStart(6)} ns/op) | batch=${batchNs.toFixed(0).padStart(8)} ns (${(batchNs / n).toFixed(1).padStart(6)} ns/op) | speedup=${(indivNs / batchNs).toFixed(2)}x`
  );

  const getIters = n <= 16 ? 5000 : n <= 64 ? 2000 : 800;
  const toks: Array<_nv.BatchReplyToken<Uint8Array | null>> = [];
  for (let w = 0; w < 200; w++) {
    batch.resetBatch();
    toks.length = 0;
    for (let i = 0; i < n; i++) toks.push(batch.get('item'));
    const rep = kv.submitBatch(batch);
    for (let i = 0; i < toks.length; i++) { const v = rep.read(toks[i]!); if (v) replyBytes += v.byteLength; }
    const sv = kv.get('item'); if (sv) replyBytes += sv.byteLength;
    expectedCounter += BigInt(n + 1);
  }
  const tg0 = performance.now();
  for (let it = 0; it < getIters; it++) {
    for (let i = 0; i < n; i++) { const v = kv.get('item'); if (v) replyBytes += v.byteLength; }
  }
  expectedCounter += BigInt(getIters) * BigInt(n);
  const getIndivNs = ((performance.now() - tg0) * 1e6) / getIters;
  const tg1 = performance.now();
  for (let it = 0; it < getIters; it++) {
    batch.resetBatch();
    toks.length = 0;
    for (let i = 0; i < n; i++) toks.push(batch.get('item'));
    const rep = kv.submitBatch(batch);
    for (let i = 0; i < toks.length; i++) { const v = rep.read(toks[i]!); if (v) replyBytes += v.byteLength; }
  }
  expectedCounter += BigInt(getIters) * BigInt(n);
  const getBatchNs = ((performance.now() - tg1) * 1e6) / getIters;
  console.log(
    `TS/WASM32->Rust get N=${String(n).padStart(3)} | indiv=${getIndivNs.toFixed(0).padStart(8)} ns (${(getIndivNs / n).toFixed(1).padStart(6)} ns/op) | batch=${getBatchNs.toFixed(0).padStart(8)} ns (${(getBatchNs / n).toFixed(1).padStart(6)} ns/op) | speedup=${(getIndivNs / getBatchNs).toFixed(2)}x`
  );
}
const ping = kv.nonBatchPing();
if (ping !== Number(expectedCounter & 0xffff_ffffn) || replyBytes <= 0) {
  throw new Error(`TS bench checksum mismatch: ping=${ping} expected=${Number(expectedCounter & 0xffff_ffffn)} replyBytes=${replyBytes}`);
}
kv.dispose();
"#,
        )
        .unwrap();
        let stdout = common::ts::run_node(&hook, &ts_bench);
        print!("{stdout}");
    }

    // 4. Dart FFI -> Rust (-C opt-level=3 cdylib on warmed Dart VM)
    if common::tool_available("dart") {
        let dart_dir = dir.join("dart_b");
        let lib_dir = dart_dir.join("lib");
        let bin_dir = dart_dir.join("bin");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::create_dir_all(&bin_dir).unwrap();
        common::dart::setup_offline_dart_pkg(&dart_dir, "nv_batch_dart_bench");
        generate_hybrid_target(&spec, HybridTarget::Dart).unwrap().write_to_dir(&lib_dir).unwrap();
        let dart_bench = bin_dir.join("bench.dart");
        std::fs::write(
            &dart_bench,
            r#"
import 'dart:ffi' as ffi;
import 'dart:typed_data';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nv_batch_dart_bench/batch_services_hybrid.generated.dart';

void main(List<String> args) {
  final lib = ffi.DynamicLibrary.open(args[0]);
  final kv = BatchKvDirectClient.resolve(lib);
  final payload = Uint8List.fromList(<int>[1, 2, 3, 4, 5, 6, 7, 8]);
  final batch = BatchKvBatch(capacity: 8192);
  var expectedCounter = 0;
  var replyBytes = 0;
  for (final n in <int>[1, 16, 64, 256]) {
    final iters = n <= 16 ? 10000 : (n <= 64 ? 4000 : 1500);
    for (var w = 0; w < 500; w++) {
      batch.resetBatch();
      for (var i = 0; i < n; i++) batch.put('item', payload);
      kv.submitBatch(batch);
      kv.put('item', payload);
      expectedCounter += (n + 1) * 8;
    }
    final sw0 = Stopwatch()..start();
    for (var it = 0; it < iters; it++) {
      for (var i = 0; i < n; i++) kv.put('item', payload);
    }
    sw0.stop();
    expectedCounter += iters * n * 8;
    final indivNs = (sw0.elapsedMicroseconds * 1000.0) / iters;
    final sw1 = Stopwatch()..start();
    for (var it = 0; it < iters; it++) {
      batch.resetBatch();
      for (var i = 0; i < n; i++) batch.put('item', payload);
      kv.submitBatch(batch);
    }
    sw1.stop();
    expectedCounter += iters * n * 8;
    final batchNs = (sw1.elapsedMicroseconds * 1000.0) / iters;
    final sp = indivNs / batchNs;
    print('DartFFI->Rust   put N=${n.toString().padLeft(3)} | indiv=${indivNs.toStringAsFixed(0).padLeft(8)} ns (${(indivNs / n).toStringAsFixed(1).padLeft(6)} ns/op) | batch=${batchNs.toStringAsFixed(0).padLeft(8)} ns (${(batchNs / n).toStringAsFixed(1).padLeft(6)} ns/op) | speedup=${sp.toStringAsFixed(2)}x');

    final getIters = n <= 16 ? 5000 : (n <= 64 ? 2000 : 800);
    final toks = <BatchReplyToken<Uint8List?>>[];
    for (var w = 0; w < 200; w++) {
      batch.resetBatch();
      toks.clear();
      for (var i = 0; i < n; i++) toks.add(batch.getValue('item'));
      final rep = kv.submitBatch(batch);
      for (final tok in toks) { final v = rep.read(tok); if (v != null) replyBytes += v.length; }
      final sv = kv.getValue('item'); if (sv != null) replyBytes += sv.length;
      expectedCounter += n + 1;
    }
    final swg0 = Stopwatch()..start();
    for (var it = 0; it < getIters; it++) {
      for (var i = 0; i < n; i++) { final v = kv.getValue('item'); if (v != null) replyBytes += v.length; }
    }
    swg0.stop();
    expectedCounter += getIters * n;
    final getIndivNs = (swg0.elapsedMicroseconds * 1000.0) / getIters;
    final swg1 = Stopwatch()..start();
    for (var it = 0; it < getIters; it++) {
      batch.resetBatch();
      toks.clear();
      for (var i = 0; i < n; i++) toks.add(batch.getValue('item'));
      final rep = kv.submitBatch(batch);
      for (final tok in toks) { final v = rep.read(tok); if (v != null) replyBytes += v.length; }
    }
    swg1.stop();
    expectedCounter += getIters * n;
    final getBatchNs = (swg1.elapsedMicroseconds * 1000.0) / getIters;
    final getSp = getIndivNs / getBatchNs;
    print('DartFFI->Rust   get N=${n.toString().padLeft(3)} | indiv=${getIndivNs.toStringAsFixed(0).padLeft(8)} ns (${(getIndivNs / n).toStringAsFixed(1).padLeft(6)} ns/op) | batch=${getBatchNs.toStringAsFixed(0).padLeft(8)} ns (${(getBatchNs / n).toStringAsFixed(1).padLeft(6)} ns/op) | speedup=${getSp.toStringAsFixed(2)}x');
  }
  final ping = kv.nonBatchPing();
  if (ping != (expectedCounter & 0xFFFFFFFF) || replyBytes <= 0) {
    throw StateError('Dart bench checksum mismatch: ping=$ping expected=${expectedCounter & 0xFFFFFFFF} replyBytes=$replyBytes');
  }
  kv.dispose();
}
"#,
        )
        .unwrap();
        let stdout = common::dart::run(&dart_dir, &dart_bench, &[&cdylib]);
        print!("{stdout}");
    }

    let _ = std::fs::remove_dir_all(&dir);
}
