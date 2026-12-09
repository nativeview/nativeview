use super::*;

/// Release-optimized live cross-boundary benchmarks (`N = 1, 16, 64, 256` individual `put` calls vs
/// single `submitBatch` crossing) across Swift 6, Kotlin/JVM JNI, TypeScript/WASM32, and Dart FFI.
/// Run via: `cargo test --locked -p nativeview-codegen --test hybrid_batch_six_lang_parity -- --ignored --nocapture`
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

const sinks = new _nv.DirectWasmHost();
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
