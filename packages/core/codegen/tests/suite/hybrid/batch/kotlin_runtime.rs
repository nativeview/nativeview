//! Real Kotlin (`kotlinc -Werror` + live JVM `-Xcheck:jni` + real JNI `.dylib`/`.so`) &
//! C++20 CheckJNI (`fake_jni.h`, `-fsanitize=address,undefined`, `live_local_refs == 0 && live_global_refs == 0`)
//! bidirectional tests and adversarial matrix for Direct-First Phase 5 (`#[batchable]`):
//! - Kotlin -> Rust `BatchKvDirectClient.submitBatch` (1 JNI crossing for N ops, stack-first 512 B + heap spill)
//! - Rust/C++ -> Kotlin `DesktopMenuHostRegistration` + `NoteVaultHostRegistration` (`thunk_submit_batch`,
//!   Patch D.2 4-step lifecycle, custom negative `MenuError` & `String` errors, truncation/DoS/codec matrix).

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::rustc::Rustc;
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const BATCH_SERVICES_SPEC: &str = include_str!("../../../fixtures/batch_services.rs");
const FAKE_JNI_H: &str = include_str!("../../../fixtures/fake_jni.h");

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_batch_kotlin_runtime_{tag}_{}",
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
    let home = combined.lines().find_map(|line| {
        line.trim().strip_prefix("java.home = ").map(PathBuf::from)
    })?;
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

const RUST_BATCH_JNI_PROVIDER_RS: &str = r#"
use std::collections::HashMap;
use std::sync::Mutex;

use batch_services::{BatchKvHybrid, BatchRecord};
use nativeview_abi::NvModStatus;

#[derive(Default)]
struct KvImpl {
    map: Mutex<HashMap<String, Vec<u8>>>,
    counter: Mutex<u64>,
}

impl BatchKvHybrid for KvImpl {
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), NvModStatus> {
        if key == "FAIL_NOT_FOUND" {
            return Err(NvModStatus::NotFound);
        }
        self.map.lock().unwrap().insert(key.to_owned(), value.to_vec());
        Ok(())
    }

    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
        Ok(self.map.lock().unwrap().get(key).cloned())
    }

    fn inc_counter(&mut self, delta: u64) -> u64 {
        let mut g = self.counter.lock().unwrap();
        *g = g.wrapping_add(delta);
        *g
    }

    fn sum_vec(&mut self, xs: Vec<u32>, fixed: [u16; 4]) -> u64 {
        let a: u64 = xs.into_iter().map(u64::from).sum();
        let b: u64 = fixed.into_iter().map(u64::from).sum();
        a + b
    }

    fn echo_record(&mut self, rec: BatchRecord) -> Result<BatchRecord, NvModStatus> {
        if rec.label == "BAD_REC" {
            return Err(NvModStatus::InvalidArg);
        }
        Ok(rec)
    }

    fn non_batch_ping(&mut self) -> u32 {
        7777
    }
}
batch_services::export_batch_kv_direct!(KvImpl);
"#;

const TEST_JNI_HELPER_CPP: &str = r#"
#include <jni.h>
#include <cstdint>
#include <cstring>
#include <string>
#include <vector>
#include "BatchServicesHybridAbi.generated.h"
#include "BatchServicesHybridSpec.generated.hpp"

extern "C" JNIEXPORT jint JNICALL Java_io_github_nativeview_hybrid_BatchKotlinMainKt_nativeRunMenuHostSuite(
    JNIEnv*, jclass, jlong ops_ptr) {
  const auto* ops = reinterpret_cast<const NvModDesktopMenuHostOps*>(static_cast<uintptr_t>(ops_ptr));
  if (!ops || !ops->submit_batch) return -1;
  const NvSurfaceToken surface{1u, 1u};

  // 1. Valid POD-ID chain via C++20 DesktopMenuBatch -> Kotlin thunk_submit_batch!
  nv::hybrid::DesktopMenuBatch b;
  b.createSubmenu(0u, 10u, "File")
   .addItem(10u, 11u, nv::hybrid::MenuItemKind::Checkable, "Save ✓")
   .setItemChecked(11u, true)
   .setRect(10u, nv::hybrid::MenuRect{{1.0f, 2.5f, 100.0f, 200.0f}, 7u});
  auto bytes = b.batchBytes();
  uint32_t fop = 99u;
  int32_t rc = ops->submit_batch(ops->host_ctx, surface, bytes.data(), bytes.size(), &fop);
  if (rc != NV_MOD_OK || fop != NV_DIRECT_BATCH_NO_OP_INDEX) return -2;

  // 2. Empty batch short-circuits cleanly without JNI crossing.
  fop = 99u;
  rc = ops->submit_batch(ops->host_ctx, surface, nullptr, 0u, &fop);
  if (rc != NV_MOD_OK || fop != NV_DIRECT_BATCH_NO_OP_INDEX) return -3;

  // 3. Mid-batch custom negative MenuError::DuplicateId at op index 1.
  b.resetBatch();
  b.createSubmenu(0u, 20u, "Edit")
   .createSubmenu(0u, 10u, "Dup");
  bytes = b.batchBytes();
  fop = 99u;
  rc = ops->submit_batch(ops->host_ctx, surface, bytes.data(), bytes.size(), &fop);
  if (rc != static_cast<int32_t>(nv::hybrid::MenuError::DuplicateId) || fop != 1u) return -4;

  // 4. Adversarial probes: truncation, wrong schema_hash, trailing bytes, unknown opcode, unaligned out_failed_op.
  b.resetBatch();
  b.setRect(10u, nv::hybrid::MenuRect{{0.0f, 0.0f, 50.0f, 50.0f}, 1u});
  bytes = b.batchBytes();
  for (size_t len = 1; len < 16u; ++len) {
    fop = 77u;
    if (ops->submit_batch(ops->host_ctx, surface, bytes.data(), len, &fop) != NV_MOD_CODEC || fop != NV_DIRECT_BATCH_NO_OP_INDEX) return -5;
  }
  std::vector<uint8_t> bad_hash(bytes.begin(), bytes.end());
  bad_hash[8] ^= 0xFFu;
  if (ops->submit_batch(ops->host_ctx, surface, bad_hash.data(), bad_hash.size(), &fop) != NV_MOD_SCHEMA_MISMATCH) return -6;
  std::vector<uint8_t> trailing(bytes.begin(), bytes.end());
  trailing.push_back(0xAAu);
  if (ops->submit_batch(ops->host_ctx, surface, trailing.data(), trailing.size(), &fop) != NV_MOD_CODEC) return -7;

  std::vector<uint8_t> bad_op(bytes.begin(), bytes.begin() + 16);
  bad_op[4] = 1u; bad_op[5] = 0u; bad_op[6] = 0u; bad_op[7] = 0u;
  bad_op.push_back(0xE7u); bad_op.push_back(0x03u); // opcode 999
  fop = 99u;
  if (ops->submit_batch(ops->host_ctx, surface, bad_op.data(), bad_op.size(), &fop) != NV_MOD_CODEC || fop != 0u) return -8;

  alignas(4) uint8_t unaligned[8] = {};
  auto* bad_ptr = reinterpret_cast<uint32_t*>(unaligned + 1);
  if (ops->submit_batch(ops->host_ctx, surface, nullptr, 0u, bad_ptr) != NV_MOD_INVALID_ARG) return -9;

  return 0;
}

extern "C" JNIEXPORT jint JNICALL Java_io_github_nativeview_hybrid_BatchKotlinMainKt_nativeRunVaultHostSuite(
    JNIEnv*, jclass, jlong ops_ptr) {
  const auto* ops = reinterpret_cast<const NvModNoteVaultHostOps*>(static_cast<uintptr_t>(ops_ptr));
  if (!ops || !ops->submit_batch) return -20;
  const NvSurfaceToken surface{1u, 1u};

  nv::hybrid::NoteVaultBatch b;
  b.putNote("k1", "hello 🌍");
  auto t_get = b.getNote("k1");
  auto t_del = b.deleteNote("k1");
  nv::hybrid::BatchRecord rec{"kt-rec", {7u, 8u}, std::string("note"), {1u, 2u, 3u, 4u}};
  auto t_rec = b.echoRecord(rec);
  auto bytes = b.batchBytes();

  nv::host::BytesSinkCollector ok_sink;
  nv::host::BytesSinkCollector err_sink;
  uint32_t fop = 99u;
  int32_t rc = ops->submit_batch(
      ops->host_ctx, surface, bytes.data(), bytes.size(), &fop,
      &nv::host::BytesSinkCollector::callback, &ok_sink,
      &nv::host::BytesSinkCollector::callback, &err_sink);
  if (rc != NV_MOD_OK || !ok_sink.called() || err_sink.called()) return -21;

  try {
    const auto tbl = nv::host::BatchReplyTable::parse(ok_sink.bytes(), b.batchGen(), b.expectedReplies());
    if (tbl.read(t_get) != std::optional<std::string>("hello 🌍")) return -23;
    if (!tbl.read(t_del)) return -24;
    if (tbl.read(t_rec).label != "kt-rec") return -25;
  } catch (...) {
    return -22;
  }

  // Mid-batch String error at op 1.
  b.resetBatch();
  b.putNote("ok", "1");
  b.putNote("ERR", "boom");
  (void)b.getNote("ok");
  bytes = b.batchBytes();
  nv::host::BytesSinkCollector ok2;
  nv::host::BytesSinkCollector err2;
  fop = 99u;
  rc = ops->submit_batch(
      ops->host_ctx, surface, bytes.data(), bytes.size(), &fop,
      &nv::host::BytesSinkCollector::callback, &ok2,
      &nv::host::BytesSinkCollector::callback, &err2);
  if (rc != NV_MOD_ERR_MESSAGE || fop != 1u || ok2.called() || !err2.called() || err2.take_string() != "rejected:boom") {
    return -26;
  }

  // endBatch(true) failure suppresses on_ok completely and strips any opIndex (P2-1)!
  b.resetBatch();
  b.putNote("COMMIT_FAIL", "x");
  (void)b.getNote("COMMIT_FAIL");
  bytes = b.batchBytes();
  nv::host::BytesSinkCollector ok3;
  nv::host::BytesSinkCollector err3;
  fop = 99u;
  rc = ops->submit_batch(
      ops->host_ctx, surface, bytes.data(), bytes.size(), &fop,
      &nv::host::BytesSinkCollector::callback, &ok3,
      &nv::host::BytesSinkCollector::callback, &err3);
  if (rc >= 0 || ok3.called() || fop != NV_DIRECT_BATCH_NO_OP_INDEX) return -27;

  // P1-6: Empty String error Err("") preserved across Kotlin host -> C++20/Rust (on_err called with len=0)!
  b.resetBatch();
  b.putNote("EMPTY_ERR", "");
  bytes = b.batchBytes();
  nv::host::BytesSinkCollector ok4;
  nv::host::BytesSinkCollector err4;
  fop = 99u;
  rc = ops->submit_batch(
      ops->host_ctx, surface, bytes.data(), bytes.size(), &fop,
      &nv::host::BytesSinkCollector::callback, &ok4,
      &nv::host::BytesSinkCollector::callback, &err4);
  if (rc != NV_MOD_ERR_MESSAGE || fop != 0u || ok4.called() || !err4.called() || !err4.take_string().empty()) {
    return -28;
  }

  // P1-3a: Oversized host reply (> NV_DIRECT_BATCH_MAX_BYTES + 1) rejected with NV_MOD_CODEC before native resize!
  b.resetBatch();
  b.putNote("OVERSIZE_REPLY", "1");
  bytes = b.batchBytes();
  nv::host::BytesSinkCollector ok5;
  nv::host::BytesSinkCollector err5;
  fop = 99u;
  rc = ops->submit_batch(
      ops->host_ctx, surface, bytes.data(), bytes.size(), &fop,
      &nv::host::BytesSinkCollector::callback, &ok5,
      &nv::host::BytesSinkCollector::callback, &err5);
  if (rc != NV_MOD_CODEC || ok5.called() || fop != NV_DIRECT_BATCH_NO_OP_INDEX) {
    return -29;
  }

  return 0;
}
"#;

const KOTLIN_BATCH_MAIN_KT: &str = r#"
package io.github.nativeview.hybrid

import io.github.nativeview.host.BatchRuntime
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec

fun check(cond: Boolean, msg: String) {
    if (!cond) throw AssertionError("FAILED: $msg")
}

external fun nativeRunMenuHostSuite(opsPtr: Long): Int
external fun nativeRunVaultHostSuite(opsPtr: Long): Int

class KtMenuHost : DesktopMenuProvider {
    private val ids = HashSet<Int>()
    val log = ArrayList<String>()

    override fun beginBatch(surfaceToken: Long) { log.add("begin") }
    override fun endBatch(surfaceToken: Long, committed: Boolean) { log.add(if (committed) "commit" else "rollback") }

    override fun createSubmenu(surfaceToken: Long, parentId: Int, submenuId: Int, title: String) {
        if (!ids.add(submenuId)) throw DirectException(MenuError.DuplicateId.rawValue, "dup")
        log.add("sub:$parentId->$submenuId:$title")
    }

    override fun addItem(surfaceToken: Long, menuId: Int, itemId: Int, kind: MenuItemKind, label: String) {
        if (!ids.add(itemId)) throw DirectException(MenuError.DuplicateId.rawValue, "dup")
        log.add("item:$menuId:$itemId:${kind.rawValue}:$label")
    }

    override fun setItemChecked(surfaceToken: Long, itemId: Int, checked: Boolean) {
        if (!ids.contains(itemId)) throw DirectException(MenuError.NotFound.rawValue, "missing")
        log.add("chk:$itemId:$checked")
    }

    override fun setRect(surfaceToken: Long, menuId: Int, rect: MenuRect) {
        log.add("rect:$menuId:${rect.flags}")
    }
}

class KtVaultHost : NoteVaultProvider {
    private val map = HashMap<String, String>()
    private var failCommit = false
    val lifecycle = ArrayList<String>()

    override fun beginBatch(surfaceToken: Long) {
        failCommit = false
        lifecycle.add("begin")
    }

    override fun endBatch(surfaceToken: Long, committed: Boolean) {
        lifecycle.add(if (committed) "commit" else "rollback")
        if (committed && failCommit) {
            // P2-1: throwing BatchException with opIndex != null must strip to NO_OP_INDEX!
            throw BatchRuntime.BatchException(WireCodec.ModStatus.ERR_MESSAGE.code, 3, "commit failed", false)
        }
    }

    override fun executeBatch(surfaceToken: Long, cmds: ByteArray): ByteArray {
        val marker = "OVERSIZE_REPLY".toByteArray()
        for (i in 0..(cmds.size - marker.size)) {
            var m = true
            for (j in marker.indices) if (cmds[i + j] != marker[j]) { m = false; break }
            if (m) return ByteArray(16 * 1024 * 1024 + 2)
        }
        return super.executeBatch(surfaceToken, cmds)
    }

    override fun putNote(surfaceToken: Long, key: String, body: String) {
        if (key == "ERR") throw DirectException(WireCodec.ModStatus.ERR_MESSAGE.code, "rejected:$body")
        if (key == "EMPTY_ERR") throw DirectException(WireCodec.ModStatus.ERR_MESSAGE.code, "")
        if (key == "COMMIT_FAIL") failCommit = true
        map[key] = body
    }

    override fun getNote(surfaceToken: Long, key: String): String? = map[key]
    override fun deleteNote(surfaceToken: Long, key: String): Boolean = map.remove(key) != null
    override fun echoRecord(surfaceToken: Long, rec: BatchRecord): BatchRecord = rec
    override fun flushSync(surfaceToken: Long) {}
    override fun syncRemote(surfaceToken: Long, requestId: Long, token: String, onDone: (Int, Int?) -> Unit) {
        onDone(0, token.length)
    }
}

fun main(args: Array<String>) {
    // 1. Lying Vec count DoS check via generated BatchRecord.decodeWire
    val dosW = WireCodec.Writer()
    dosW.putStr("dos")
    dosW.putU32(50_000)
    var dosCaught = false
    try {
        BatchRecord.decodeWire(WireCodec.Reader(dosW.toByteArray()))
    } catch (_: DirectException) {
        dosCaught = true
    }
    check(dosCaught, "lying Vec count rejected")

    // 2. Real JVM <-> JNI <-> Rust E2E when shared lib path is passed
    if (args.isNotEmpty()) {
        System.load(args[0])

        val kv = BatchKvDirectClient.create()
        check(kv.nonBatchPing() == 7777, "nonBatchPing")

        val b = BatchKvBatch()
        check(kv.submitBatch(b).isEmpty(), "empty batch")

        b.put("k1", byteArrayOf(0xDE.toByte(), 0xAD.toByte()))
        val tGet = b.get("k1")
        val tMiss = b.get("nope")
        val tCnt = b.incCounter(5L)
        val tSum = b.sumVec(listOf(10, 20, 30), listOf(1, 2, 3, 4))
        val rec = BatchRecord("kotlin", listOf(4, 5), "ok", listOf(1, 2, 3, 4))
        val tRec = b.echoRecord(rec)

        val rep = kv.submitBatch(b)
        val gotBytes = rep.read(tGet)
        check(gotBytes != null && gotBytes.size == 2 && gotBytes[0] == 0xDE.toByte(), "kv get")
        check(rep.read(tMiss) == null, "kv get nil")
        check(rep.get(tCnt) == 5L, "kv incCounter")
        check(rep.read(tSum) == 70L, "kv sumVec")
        check(rep.read(tRec) == rec, "kv echoRecord")

        // Spill > 512 B command buffer (heap path in C++ JNI GetByteArrayRegion)
        b.resetBatch()
        val bigPayload = ByteArray(1024) { (it and 0xFF).toByte() }
        b.put("big", bigPayload)
        val tBig = b.get("big")
        val repBig = kv.submitBatch(b)
        val gotBig = repBig.read(tBig)
        check(gotBig != null && gotBig.contentEquals(bigPayload), "heap-spill >512B batch")

        // Stale token -> wrongBatch
        var wbCaught = false
        try { rep.read(tBig) } catch (e: BatchRuntime.BatchException) { wbCaught = e.isWrongBatch() }
        check(wbCaught, "wrongBatch")

        // Mid-batch failure at exact op index 1
        b.resetBatch()
        b.put("good", byteArrayOf(1))
        b.put("FAIL_NOT_FOUND", byteArrayOf(2))
        b.incCounter(100L)
        var failCaught = false
        try {
            kv.submitBatch(b)
        } catch (e: BatchRuntime.BatchException) {
            failCaught = (e.statusCode() == WireCodec.ModStatus.NOT_FOUND.code && e.opIndex() == 1)
        }
        check(failCaught, "mid-batch NotFound at opIndex 1")
        kv.close()

        // Rust/C++ -> Kotlin DesktopMenu + NoteVault host registrations!
        val menuHost = KtMenuHost()
        val menuReg = DesktopMenuHostBridge.create(menuHost)
        val menuRc = nativeRunMenuHostSuite(menuReg.opsPointer)
        check(menuRc == 0, "nativeRunMenuHostSuite failed: $menuRc")
        check(menuHost.log.contains("commit") && menuHost.log.contains("rollback"), "menu lifecycle")
        menuReg.close()

        val vaultHost = KtVaultHost()
        val vaultReg = NoteVaultHostBridge.create(vaultHost)
        val vaultRc = nativeRunVaultHostSuite(vaultReg.opsPointer)
        check(vaultRc == 0, "nativeRunVaultHostSuite failed: $vaultRc")
        check(vaultHost.lifecycle.contains("rollback"), "vault lifecycle")
        vaultReg.close()

        println("BATCH_KOTLIN_REAL_JNI_OK")
    }
    println("BATCH_KOTLIN_JVM_OK")
}
"#;

const FAKE_JNI_BATCH_HARNESS_CPP: &str = r#"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>
#include "jni.h"
#include "BatchServicesHybridJni.generated.cpp"

static void check(bool c, const char* msg) {
  if (!c) {
    std::fprintf(stderr, "FAKE_JNI FAIL: %s\n", msg);
    std::exit(1);
  }
}

int main() {
  JNIEnv env;
  JavaVM vm;
  vm.env_ptr = &env;
  env.vm = &vm;

  // 1. BatchKvDirectClient nativeCreate + nativeSubmitBatch (stack path + heap >512B + OOM)
  const jlong h = Java_io_github_nativeview_hybrid_BatchKvDirectClient_nativeCreate(&env, nullptr);
  check(h != 0, "nativeCreate");

  nv::hybrid::BatchKvBatch b;
  b.put("k", std::vector<uint8_t>{1u, 2u, 3u});
  auto t_cnt = b.incCounter(11u);
  auto bytes = b.batchBytes();
  jbyteArray jcmds = env.NewByteArray(static_cast<jsize>(bytes.size()));
  env.SetByteArrayRegion(jcmds, 0, static_cast<jsize>(bytes.size()), reinterpret_cast<const jbyte*>(bytes.data()));
  jbyteArray jresp = Java_io_github_nativeview_hybrid_BatchKvDirectClient_nativeSubmitBatch(&env, nullptr, h, jcmds, static_cast<jint>(bytes.size()));
  check(jresp != nullptr, "nativeSubmitBatch ok");
  check(env.GetArrayLength(jresp) > 1, "framed ok reply");
  std::vector<uint8_t> framed(static_cast<size_t>(env.GetArrayLength(jresp)));
  env.GetByteArrayRegion(jresp, 0, static_cast<jsize>(framed.size()), reinterpret_cast<jbyte*>(framed.data()));
  check(framed[0] == 0u, "tag 0");
  const auto tbl = nv::host::BatchReplyTable::parse({framed.data() + 1, framed.size() - 1}, b.batchGen(), b.expectedReplies());
  check(tbl.read(t_cnt) == 11u, "counter == 11");
  env.DeleteLocalRef(jcmds);
  env.DeleteLocalRef(jresp);

  // Heap spill (>512 B)
  b.resetBatch();
  std::vector<uint8_t> big(700u, 0x5Au);
  b.put("big", big);
  bytes = b.batchBytes();
  jbyteArray jbig = env.NewByteArray(static_cast<jsize>(bytes.size()));
  env.SetByteArrayRegion(jbig, 0, static_cast<jsize>(bytes.size()), reinterpret_cast<const jbyte*>(bytes.data()));
  jbyteArray jbig_resp = Java_io_github_nativeview_hybrid_BatchKvDirectClient_nativeSubmitBatch(&env, nullptr, h, jbig, static_cast<jint>(bytes.size()));
  check(jbig_resp != nullptr, "heap spill submitBatch");
  env.DeleteLocalRef(jbig);
  env.DeleteLocalRef(jbig_resp);

  // OOM on NewByteArray inside nativeSubmitBatch returns nullptr cleanly with zero CheckJNI errors.
  env.fail_new_byte_array = true;
  jbyteArray joom = Java_io_github_nativeview_hybrid_BatchKvDirectClient_nativeSubmitBatch(&env, nullptr, 0, nullptr, 0);
  check(joom == nullptr, "OOM returns null");
  env.fail_new_byte_array = false;
  if (env.ExceptionCheck()) env.ExceptionClear();

  Java_io_github_nativeview_hybrid_BatchKvDirectClient_nativeDestroy(&env, nullptr, h);

  // 2. Host bridge thunk_submit_batch short-circuit checks (empty & bad schema hash -> ZERO JNI attach!)
  _jobject dummy_reg;
  const jlong bridge_h = Java_io_github_nativeview_hybrid_DesktopMenuHostBridge_nativeCreateHost(&env, nullptr, &dummy_reg);
  check(bridge_h != 0, "nativeCreateHost");
  const jlong ops_h = Java_io_github_nativeview_hybrid_DesktopMenuHostBridge_nativeOpsPtr(&env, nullptr, bridge_h);
  const auto* ops = reinterpret_cast<const NvModDesktopMenuHostOps*>(static_cast<uintptr_t>(ops_h));
  vm.initially_detached = true;
  uint32_t fop = 99u;
  check(ops->submit_batch(ops->host_ctx, NvSurfaceToken{1u, 1u}, nullptr, 0u, &fop) == NV_MOD_OK, "empty host batch");
  uint8_t bad[16] = {1u, 0u, 0u, 0u, 0u, 0u, 0u, 0u};
  check(ops->submit_batch(ops->host_ctx, NvSurfaceToken{1u, 1u}, bad, 16u, &fop) == NV_MOD_SCHEMA_MISMATCH, "schema mismatch host batch");
  check(vm.attach_count == 0, "short-circuit avoided JNI attach");
  Java_io_github_nativeview_hybrid_DesktopMenuHostBridge_nativeDestroyHost(&env, nullptr, bridge_h);

  check(env.live_local_refs == 0, "live_local_refs == 0");
  check(env.live_global_refs == 0, "live_global_refs == 0");
  check(!env.checkjni_error, "!checkjni_error");
  std::printf("BATCH_KOTLIN_CHECKJNI_OK\n");
  return 0;
}
"#;

#[test]
fn kotlin_jni_batch_bidirectional_checkjni_and_adversarial() {
    let dir = temp_test_dir("e2e");
    let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
    for target in [HybridTarget::Cpp, HybridTarget::Kotlin] {
        generate_hybrid_target(&spec, target)
            .expect("generate batch_services")
            .write_to_dir(&dir)
            .expect("write batch_services");
    }

    let host_cxx_inc = workspace_root().join("packages/core/host-cxx/include");
    let mut staticlib_path: Option<PathBuf> = None;
    let mut real_jni_dylib: Option<PathBuf> = None;

    if common::require_tool("c++") {
        let rustc = Rustc::locate();
        let rlib = rustc.build_hybrid_spec_lib(&dir, "batch_services", BATCH_SERVICES_SPEC);
        let provider_rs = dir.join("provider.rs");
        std::fs::write(&provider_rs, RUST_BATCH_JNI_PROVIDER_RS).unwrap();
        let staticlib = dir.join("libbatch_jni_provider.a");
        rustc.build(
            &dir,
            &["--crate-type=staticlib"],
            &[("batch_services", rlib.as_path())],
            &provider_rs,
            &staticlib,
        );
        staticlib_path = Some(staticlib.clone());

        if let Some((jdk_inc, jdk_plat_inc)) = find_jdk_include_dirs() {
            let dylib = dir.join(format!(
                "{}nv_batch_jni_live.{}",
                std::env::consts::DLL_PREFIX,
                std::env::consts::DLL_EXTENSION
            ));
            let helper_cpp = dir.join("test_jni_helper.cpp");
            std::fs::write(&helper_cpp, TEST_JNI_HELPER_CPP).unwrap();
            let mut cmd = crate::common::native::cxx();
            cmd.args(["-std=c++20", "-Wall", "-Wextra", "-Werror"]);
            cmd.args(crate::common::native::PIC);
            if cfg!(target_os = "macos") {
                cmd.arg("-dynamiclib");
            } else {
                cmd.arg("-shared");
            }
            cmd.arg(format!("-I{}", jdk_inc.display()))
                .arg(format!("-I{}", jdk_plat_inc.display()))
                .arg(format!("-I{}", dir.display()))
                .arg(format!("-I{}", host_cxx_inc.display()))
                .arg(dir.join("BatchServicesHybridJni.generated.cpp"))
                .arg(&helper_cpp)
                .arg(&staticlib)
                .arg("-o")
                .arg(&dylib);
            crate::common::native::link_rust_std(&mut cmd);
            let out = cmd.output().expect("compile real JNI dylib");
            assert!(
                out.status.success(),
                "real JNI dylib compile failed:\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            real_jni_dylib = Some(dylib);
        }
    }

    if common::require_tool("kotlinc")
        && common::require_tool("javac")
        && common::require_tool("java")
    {
        let host_classes = dir.join("host-java");
        let host_sources = walk_ext(&workspace_root().join("packages/core/host-java/src/main/java"), "java");
        let jc = Command::new("javac")
            .args(["--release", "11", "-Xlint:all", "-Werror", "-d"])
            .arg(&host_classes)
            .args(&host_sources)
            .output()
            .expect("run javac");
        assert!(jc.status.success(), "javac host-java failed:\n{}", String::from_utf8_lossy(&jc.stderr));

        let main_kt = dir.join("BatchKotlinMain.kt");
        std::fs::write(&main_kt, KOTLIN_BATCH_MAIN_KT).unwrap();
        let jar = dir.join("batch-kotlin.jar");
        let kt_cp = common::kotlin_classpath(&host_classes);
        let kc = Command::new("kotlinc")
            .args(["-Werror", "-jvm-target", "11", "-cp", &kt_cp])
            .arg(dir.join("BatchServicesHybridSpec.generated.kt"))
            .arg(&main_kt)
            .args(["-include-runtime", "-d"])
            .arg(&jar)
            .output()
            .expect("run kotlinc");
        assert!(
            kc.status.success(),
            "kotlinc -Werror failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&kc.stdout),
            String::from_utf8_lossy(&kc.stderr)
        );

        let cp = format!(
            "{}{}{}",
            jar.display(),
            if cfg!(windows) { ";" } else { ":" },
            kt_cp
        );
        let mut java_cmd = Command::new("java");
        java_cmd.args(["-Xcheck:jni", "-cp", &cp, "io.github.nativeview.hybrid.BatchKotlinMainKt"]);
        if let Some(ref dylib) = real_jni_dylib {
            java_cmd.arg(dylib);
        }
        let jr = java_cmd.output().expect("run java");
        let stdout = String::from_utf8_lossy(&jr.stdout);
        assert!(
            jr.status.success() && stdout.contains("BATCH_KOTLIN_JVM_OK"),
            "JVM batch Kotlin run failed:\nstdout:\n{stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&jr.stderr)
        );
        if real_jni_dylib.is_some() {
            assert!(
                stdout.contains("BATCH_KOTLIN_REAL_JNI_OK"),
                "expected real JNI run:\n{stdout}"
            );
        }
    }

    if let Some(staticlib) = staticlib_path {
        let fake_dir = dir.join("fake_jni_inc");
        std::fs::create_dir_all(&fake_dir).unwrap();
        std::fs::write(fake_dir.join("jni.h"), FAKE_JNI_H).unwrap();
        let harness = dir.join("fake_jni_batch_harness.cpp");
        std::fs::write(&harness, FAKE_JNI_BATCH_HARNESS_CPP).unwrap();
        let exe = dir.join("batch_checkjni_e2e");
        let mut cmd = crate::common::native::cxx();
        cmd.args([
            "-std=c++20",
            "-Wall",
            "-Wextra",
            "-Werror",
        ])
        .args(crate::common::native::SANITIZE)
        .arg(format!("-I{}", fake_dir.display()))
        .arg(format!("-I{}", dir.display()))
        .arg(format!("-I{}", host_cxx_inc.display()))
        .arg(&harness)
        .arg(&staticlib)
        .arg("-o")
        .arg(&exe);
        crate::common::native::link_rust_std(&mut cmd);
        let b = cmd.output().expect("compile CheckJNI harness");
        assert!(
            b.status.success(),
            "CheckJNI harness compile failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&b.stdout),
            String::from_utf8_lossy(&b.stderr)
        );
        let r = Command::new(&exe).output().expect("run CheckJNI harness");
        assert!(
            r.status.success() && String::from_utf8_lossy(&r.stdout).contains("BATCH_KOTLIN_CHECKJNI_OK"),
            "CheckJNI harness failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&r.stdout),
            String::from_utf8_lossy(&r.stderr)
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn kotlin_jni_signed_opindex_bad_utf8_and_empty_err_regression() {
    if !common::require_tool("c++")
        || !common::require_tool("kotlinc")
        || !common::require_tool("javac")
        || !common::require_tool("java")
    {
        return;
    }
    let Some((jdk_inc, jdk_plat_inc)) = find_jdk_include_dirs() else {
        return;
    };
    const HOSTILE_SPEC: &str = r#"
#[nativeview_hybrid_spec(namespace = "hostile_kv")]
pub mod ffi {
    #[nv_hybrid_module(name = "HostileKv", binding = "direct", impl = "rust")]
    #[batchable]
    pub trait HostileKv {
        fn op(&mut self, mode: u32) -> Result<(), String>;
        fn put_opt(&mut self, id: u32, blob: Option<Vec<u8>>) -> Result<(), String>;
    }
}
"#;
    let dir = temp_test_dir("p1_2_3_6");
    let spec = parse_hybrid_rust_spec(HOSTILE_SPEC).expect("parse hostile spec");
    for target in [HybridTarget::Cpp, HybridTarget::Kotlin] {
        generate_hybrid_target(&spec, target)
            .expect("gen")
            .write_to_dir(&dir)
            .expect("write");
    }
    let stub_cpp = dir.join("hostile_stub.cpp");
    std::fs::write(
        &stub_cpp,
        r#"
#include <cstdint>
#include <cstddef>
#include <vector>
#include "HostileKvHybridAbi.generated.h"
#include "HostileKvHybridSpec.generated.hpp"
// A batch whose methods return nothing submits through the unified C++ client too.
void nv_test_submit_reply_less(const nv::hybrid::HostileKvBatch& b) {
  nv::hybrid::HostileKvClient::direct().submit_batch(b);
}
static int g_dummy = 1;
extern "C" {
uint32_t nv_mod_hostile_kv_abi_version(void) { return NV_DIRECT_ABI_VERSION; }
uint64_t nv_mod_hostile_kv_schema_hash(void) { return NV_MOD_HOSTILE_KV_SCHEMA_HASH; }
NvAppHandle nv_mod_hostile_kv_create(void) { return &g_dummy; }
void nv_mod_hostile_kv_destroy(NvAppHandle) {}
int32_t nv_mod_hostile_kv_op(NvAppHandle, uint32_t, NvBytesSink, void*) { return 0; }
int32_t nv_mod_hostile_kv_put_opt(NvAppHandle, uint32_t, uint8_t, const uint8_t*, size_t, NvBytesSink, void*) { return 0; }
int32_t nv_mod_hostile_kv_submit_batch(
    NvAppHandle, const uint8_t* cmds, size_t len, uint32_t* out_failed_op,
    NvBytesSink on_err, void* err_ctx
) {
  // Read mode (u32 at byte offset 18: 16B header + 2B opcode).
  uint32_t mode = 0;
  if (len >= 22) {
    mode = static_cast<uint32_t>(cmds[18])
         | (static_cast<uint32_t>(cmds[19]) << 8)
         | (static_cast<uint32_t>(cmds[20]) << 16)
         | (static_cast<uint32_t>(cmds[21]) << 24);
  }
  if (mode == 1u) {
    // P1-2: signed-negative failedOp (0x8000_0000) must be rejected as CODEC!
    if (out_failed_op) *out_failed_op = 0x80000000u;
    if (on_err) on_err(err_ctx, reinterpret_cast<const uint8_t*>("neg"), 3u);
    return NV_MOD_ERR_MESSAGE;
  }
  if (mode == 2u) {
    // P1-3b: invalid UTF-8 in on_err must map to NV_MOD_CODEC (not INTERNAL_ERROR)!
    if (out_failed_op) *out_failed_op = 0u;
    const uint8_t bad[2] = {0xFFu, 0xFEu};
    if (on_err) on_err(err_ctx, bad, 2u);
    return NV_MOD_ERR_MESSAGE;
  }
  if (mode == 3u) {
    // P1-6: empty String error Err("") via on_err(nullptr, 0) must preserve ""!
    if (out_failed_op) *out_failed_op = 0u;
    if (on_err) on_err(err_ctx, nullptr, 0u);
    return NV_MOD_ERR_MESSAGE;
  }
  if (mode == 4u) {
    // P1-3c: >16 MiB error message hits !ew.ok() in make_err -> NV_MOD_CODEC!
    if (out_failed_op) *out_failed_op = 0u;
    std::vector<uint8_t> huge(16u * 1024u * 1024u + 16u, static_cast<uint8_t>('a'));
    if (on_err) on_err(err_ctx, huge.data(), huge.size());
    return NV_MOD_ERR_MESSAGE;
  }
  return NV_MOD_OK;
}
}
"#,
    )
    .unwrap();
    let host_cxx_inc = workspace_root().join("packages/core/host-cxx/include");
    let dylib = dir.join(format!(
        "{}hostile_jni.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    ));
    let mut cc = crate::common::native::cxx();
    cc.args(["-std=c++20", "-Wall", "-Wextra", "-Werror"]);
    cc.args(crate::common::native::PIC);
    if cfg!(target_os = "macos") { cc.arg("-dynamiclib"); } else { cc.arg("-shared"); }
    cc.arg(format!("-I{}", jdk_inc.display()))
        .arg(format!("-I{}", jdk_plat_inc.display()))
        .arg(format!("-I{}", dir.display()))
        .arg(format!("-I{}", host_cxx_inc.display()))
        .arg(dir.join("HostileKvHybridJni.generated.cpp"))
        .arg(&stub_cpp)
        .arg("-o")
        .arg(&dylib);
    let cc_out = cc.output().expect("compile hostile jni");
    assert!(cc_out.status.success(), "cc failed:\n{}", String::from_utf8_lossy(&cc_out.stderr));

    let host_classes = dir.join("host-java");
    let host_sources = walk_ext(&workspace_root().join("packages/core/host-java/src/main/java"), "java");
    let jc = Command::new("javac")
        .args(["--release", "11", "-Xlint:all", "-Werror", "-d"])
        .arg(&host_classes)
        .args(&host_sources)
        .output()
        .expect("javac");
    assert!(jc.status.success(), "javac failed:\n{}", String::from_utf8_lossy(&jc.stderr));

    let main_kt = dir.join("HostileMain.kt");
    std::fs::write(
        &main_kt,
        r#"
package io.github.nativeview.hybrid
import io.github.nativeview.host.BatchRuntime
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec

fun check(c: Boolean, m: String) { if (!c) throw AssertionError("FAIL: $m") }

fun main(args: Array<String>) {
    System.load(args[0])
    val client = HostileKvDirectClient.create()
    // An optional bytes parameter takes null, bytes, or a string, encoded alike.
    fun encoded(fill: HostileKvBatch.() -> Unit): List<Byte> =
        HostileKvBatch().apply(fill).batchBytes().drop(16)
    check(encoded { putOpt(1, "é世🚀") } == encoded { putOpt(1, "é世🚀".toByteArray()) }, "optional string bytes")
    check(encoded { putOpt(1, "") } != encoded { putOpt(1, null) }, "empty is not absent")
    client.putOpt(1, "text")
    client.putOpt(1, null)

    val b = HostileKvBatch()

    // Mode 1 (P1-2): failedOp = 0x8000_0000 -> CODEC with opIndex == null
    b.op(1)
    var ok1 = false
    try { client.submitBatch(b) } catch (e: BatchRuntime.BatchException) {
        ok1 = e.statusCode() == WireCodec.ModStatus.CODEC.code && e.opIndex() == null
    }
    check(ok1, "P1-2 negative signed failedOp rejected as CODEC")

    // Mode 2 (P1-3b): invalid UTF-8 on_err -> CODEC (NOT INTERNAL_ERROR)
    b.resetBatch(); b.op(2)
    var ok2 = false
    try { client.submitBatch(b) } catch (e: BatchRuntime.BatchException) {
        ok2 = e.statusCode() == WireCodec.ModStatus.CODEC.code && e.opIndex() == null
    }
    check(ok2, "P1-3b invalid UTF-8 on_err maps to CODEC")

    // Mode 3 (P1-6): empty String error Err("") preserved verbatim
    b.resetBatch(); b.op(3)
    var ok3 = false
    try { client.submitBatch(b) } catch (e: BatchRuntime.BatchException) {
        ok3 = e.statusCode() == WireCodec.ModStatus.ERR_MESSAGE.code && e.opIndex() == 0 && e.message == ""
    }
    check(ok3, "P1-6 empty string error preserved")

    // Mode 4 (P1-3c): >16 MiB error string triggers !ew.ok() -> CODEC
    b.resetBatch(); b.op(4)
    var ok4 = false
    try { client.submitBatch(b) } catch (e: BatchRuntime.BatchException) {
        ok4 = e.statusCode() == WireCodec.ModStatus.CODEC.code && e.opIndex() == null
    }
    check(ok4, "P1-3c >16 MiB error message maps to CODEC")

    client.close()
    println("KOTLIN_P1_2_3_6_OK")
}
"#,
    )
    .unwrap();
    let jar = dir.join("hostile.jar");
    let kt_cp = common::kotlin_classpath(&host_classes);
    let kc = Command::new("kotlinc")
        .args(["-Werror", "-jvm-target", "11", "-cp", &kt_cp])
        .arg(dir.join("HostileKvHybridSpec.generated.kt"))
        .arg(&main_kt)
        .args(["-include-runtime", "-d"])
        .arg(&jar)
        .output()
        .expect("kotlinc");
    assert!(kc.status.success(), "kotlinc failed:\n{}", String::from_utf8_lossy(&kc.stderr));

    let cp = format!(
        "{}{}{}",
        jar.display(),
        if cfg!(windows) { ";" } else { ":" },
        kt_cp
    );
    let run = Command::new("java")
        .args(["-Xcheck:jni", "-cp", &cp, "io.github.nativeview.hybrid.HostileMainKt"])
        .arg(&dylib)
        .output()
        .expect("java hostile");
    assert!(
        run.status.success() && String::from_utf8_lossy(&run.stdout).contains("KOTLIN_P1_2_3_6_OK"),
        "hostile kotlin run failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
