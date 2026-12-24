//! Real Kotlin (`kotlinc -Werror` + real JVM + real JNI shared library against Rust staticlib)
//! runtime test exercising EXT-2, EXT-3, EXT-4, and EXT-5.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common;
use crate::common::rustc::Rustc;
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

use super::{NATIVE_RUST_PROVIDER_SRC, PHASE5_EXT_SPEC, temp_test_dir};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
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
        let t = line.trim();
        t.strip_prefix("java.home = ").map(PathBuf::from)
    })?;
    let inc = home.join("include");
    if !inc.join("jni.h").is_file() {
        return None;
    }
    let plat = if cfg!(target_os = "macos") {
        inc.join("darwin")
    } else if cfg!(target_os = "windows") {
        inc.join("win32")
    } else {
        inc.join("linux")
    };
    plat.is_dir().then_some((inc, plat))
}

const JNI_WIRE_BRIDGE_CPP: &str = r#"
#include <jni.h>
#include <cstdint>
#include <cstring>
#include <mutex>
#include <vector>
#include "Phase5ExtHybridAbi.generated.h"

extern "C" {
using NvDoneFn = void (*)(void*, uint64_t, int32_t, const uint8_t*, size_t);
using NvEventSinkFn = int32_t (*)(void*, NvSurfaceToken, uint32_t, uint32_t, uint32_t, const uint8_t*, size_t);
uint64_t nv_test_phase5_last_cancelled();
void nv_test_phase5_set_event_sink(NvEventSinkFn sink, void* ctx);
int32_t nv_test_phase5_wire_sync(uint32_t method_id, const uint8_t* req_ptr, size_t req_len, NvDoneFn on_done, void* ctx);
int32_t nv_test_phase5_wire_async(uint64_t request_id, uint32_t method_id, const uint8_t* req_ptr, size_t req_len, NvDoneFn on_done, void* ctx);
}

static JavaVM* g_jvm = nullptr;
static std::mutex g_ev_mu;
static jobject g_ev_callback = nullptr;
static jmethodID g_ev_mid = nullptr;

static int32_t rust_to_jvm_event_sink(void*, NvSurfaceToken, uint32_t service_id, uint32_t event_id,
                                      uint32_t flags, const uint8_t* ptr, size_t len) {
  std::lock_guard<std::mutex> lk(g_ev_mu);
  if (!g_jvm || !g_ev_callback || !g_ev_mid) return 0;
  JNIEnv* env = nullptr;
  bool detach = false;
  if (g_jvm->GetEnv(reinterpret_cast<void**>(&env), JNI_VERSION_1_6) != JNI_OK) {
    if (g_jvm->AttachCurrentThread(reinterpret_cast<void**>(&env), nullptr) != JNI_OK) return 0;
    detach = true;
  }
  jbyteArray arr = env->NewByteArray(static_cast<jsize>(len));
  if (arr && ptr && len > 0) {
    env->SetByteArrayRegion(arr, 0, static_cast<jsize>(len), reinterpret_cast<const jbyte*>(ptr));
  }
  env->CallVoidMethod(g_ev_callback, g_ev_mid, static_cast<jint>(service_id),
                      static_cast<jint>(event_id), static_cast<jint>(flags), arr);
  env->DeleteLocalRef(arr);
  if (detach) g_jvm->DetachCurrentThread();
  return 0;
}

extern "C" JNIEXPORT void JNICALL
Java_io_github_nativeview_hybrid_Phase5ExtKotlinMainKt_nativeInstallEventBridge(
    JNIEnv* env, jclass, jobject cb) {
  env->GetJavaVM(&g_jvm);
  std::lock_guard<std::mutex> lk(g_ev_mu);
  if (g_ev_callback) {
    env->DeleteGlobalRef(g_ev_callback);
    g_ev_callback = nullptr;
    g_ev_mid = nullptr;
  }
  if (cb) {
    g_ev_callback = env->NewGlobalRef(cb);
    jclass cls = env->GetObjectClass(cb);
    g_ev_mid = env->GetMethodID(cls, "onEvent", "(III[B)V");
    env->DeleteLocalRef(cls);
    nv_test_phase5_set_event_sink(&rust_to_jvm_event_sink, nullptr);
  } else {
    nv_test_phase5_set_event_sink(nullptr, nullptr);
  }
}

extern "C" JNIEXPORT jbyteArray JNICALL
Java_io_github_nativeview_hybrid_Phase5ExtKotlinMainKt_nativeWireSync(
    JNIEnv* env, jclass, jint method_id, jbyteArray req_arr, jintArray out_status) {
  jsize req_len = env->GetArrayLength(req_arr);
  std::vector<uint8_t> req(static_cast<size_t>(req_len));
  if (req_len > 0) {
    env->GetByteArrayRegion(req_arr, 0, req_len, reinterpret_cast<jbyte*>(req.data()));
  }
  struct Ctx { int32_t st = 0; std::vector<uint8_t> out; } ctx;
  nv_test_phase5_wire_sync(
      static_cast<uint32_t>(method_id), req.data(), req.size(),
      [](void* raw, uint64_t, int32_t st, const uint8_t* p, size_t n) {
        auto* c = static_cast<Ctx*>(raw);
        c->st = st;
        if (p && n > 0) c->out.assign(p, p + n);
      },
      &ctx);
  jint st_val = ctx.st;
  env->SetIntArrayRegion(out_status, 0, 1, &st_val);
  jbyteArray res = env->NewByteArray(static_cast<jsize>(ctx.out.size()));
  if (res && !ctx.out.empty()) {
    env->SetByteArrayRegion(res, 0, static_cast<jsize>(ctx.out.size()),
                            reinterpret_cast<const jbyte*>(ctx.out.data()));
  }
  return res;
}

extern "C" JNIEXPORT void JNICALL
Java_io_github_nativeview_hybrid_Phase5ExtKotlinMainKt_nativeWireAsync(
    JNIEnv* env, jclass, jlong req_id, jint method_id, jbyteArray req_arr, jobject on_done) {
  env->GetJavaVM(&g_jvm);
  jsize req_len = env->GetArrayLength(req_arr);
  std::vector<uint8_t> req(static_cast<size_t>(req_len));
  if (req_len > 0) {
    env->GetByteArrayRegion(req_arr, 0, req_len, reinterpret_cast<jbyte*>(req.data()));
  }
  jobject cb_ref = on_done ? env->NewGlobalRef(on_done) : nullptr;
  nv_test_phase5_wire_async(
      static_cast<uint64_t>(req_id), static_cast<uint32_t>(method_id), req.data(), req.size(),
      [](void* raw, uint64_t, int32_t st, const uint8_t* p, size_t n) {
        if (!raw || !g_jvm) return;
        JNIEnv* jenv = nullptr;
        bool detach = false;
        if (g_jvm->GetEnv(reinterpret_cast<void**>(&jenv), JNI_VERSION_1_6) != JNI_OK) {
          if (g_jvm->AttachCurrentThread(reinterpret_cast<void**>(&jenv), nullptr) != JNI_OK) return;
          detach = true;
        }
        jobject ref = static_cast<jobject>(raw);
        jclass cls = jenv->GetObjectClass(ref);
        jmethodID mid = jenv->GetMethodID(cls, "onComplete", "(I[B)V");
        jbyteArray arr = jenv->NewByteArray(static_cast<jsize>(n));
        if (arr && p && n > 0) {
          jenv->SetByteArrayRegion(arr, 0, static_cast<jsize>(n), reinterpret_cast<const jbyte*>(p));
        }
        jenv->CallVoidMethod(ref, mid, static_cast<jint>(st), arr);
        jenv->DeleteLocalRef(arr);
        jenv->DeleteLocalRef(cls);
        jenv->DeleteGlobalRef(ref);
        if (detach) g_jvm->DetachCurrentThread();
      },
      cb_ref);
}

extern "C" JNIEXPORT jlong JNICALL
Java_io_github_nativeview_hybrid_Phase5ExtKotlinMainKt_nativeLastCancelled(JNIEnv*, jclass) {
  return static_cast<jlong>(nv_test_phase5_last_cancelled());
}
"#;

const KOTLIN_DRIVER_SRC: &str = r#"
package io.github.nativeview.hybrid

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicLong

interface NativeEventSink {
    fun onEvent(serviceId: Int, eventId: Int, flags: Int, payload: ByteArray)
}

external fun nativeInstallEventBridge(cb: NativeEventSink?)
external fun nativeWireSync(methodId: Int, req: ByteArray, outStatus: IntArray): ByteArray
external fun nativeWireAsync(reqId: Long, methodId: Int, req: ByteArray, onDone: NvTransport.Completion?)
external fun nativeLastCancelled(): Long

private class LiveRustWireTransport : NvTransport {
    private val nextReq = AtomicLong(1L)
    private val listeners = CopyOnWriteArrayList<NvTransport.EventListener>()

    init {
        nativeInstallEventBridge(object : NativeEventSink {
            override fun onEvent(serviceId: Int, eventId: Int, flags: Int, payload: ByteArray) {
                if (serviceId != Phase5ExtDirectConstants.SERVICE_ID) return
                for (l in listeners) l.onEvent(eventId, flags, payload)
            }
        })
    }

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != Phase5ExtDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val st = IntArray(1)
        val out = nativeWireSync(methodId, request, st)
        if (st[0] != WireCodec.ModStatus.OK.code) {
            throw DirectException(st[0], "rust wire error")
        }
        return out
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        val reqId = nextReq.getAndIncrement()
        nativeWireAsync(reqId, methodId, request, onComplete)
        return NvTransport.CancelHandle {
            val w = WireCodec.Writer().apply { putU64(reqId) }.toByteArray()
            nativeWireAsync(0L, 0, w, null)
        }
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription {
        listeners.add(listener)
        return NvTransport.EventSubscription { listeners.remove(listener) }
    }
}

private fun check(cond: Boolean, msg: String) {
    if (!cond) throw AssertionError("FAIL: $msg")
}

fun main(args: Array<String>) = runBlocking {
    System.load(args[0])
    val tx = LiveRustWireTransport()
    Phase5ExtClient(tx).use { client ->
        // 1. EXT-5: Nested + recursive sealed interface (all 5 variants).
        val root: AstNode = AstNode.Paragraph(
            id = 7,
            children = listOf(
                AstNode.Empty,
                AstNode.Text("kotlin-hello"),
                AstNode.Span(10, 20),
                AstNode.Link(
                    href = "https://nativeview.org",
                    body = AstNode.Link(href = "inner", body = AstNode.Text("leaf")),
                ),
            ),
        )

        // 2. EXT-3: Collect push events concurrently via Kotlin Flow.
        val updDeferred = async(Dispatchers.Default) { withTimeout(5_000) { client.docUpdated.first() } }
        val statusDeferred = async(Dispatchers.Default) { withTimeout(5_000) { client.lastStatus.first() } }
        kotlinx.coroutines.delay(50)

        // 3. EXT-4 + EXT-5 + EXT-3 + EXT-2 full lifecycle.
        val doc = client.openDoc("kt-doc", root)
        check(client.liveHandleCount() == 1, "1 live handle")
        check(client.readDoc(doc) == root, "recursive AstNode round-trip")

        val nextAst: AstNode = AstNode.Span(3, 9)
        check(client.updateDoc(doc, nextAst) == 2, "revision 2")

        val updEv = updDeferred.await()
        check(updEv.revision == 2 && updEv.node == nextAst, "EXT-3 onDocUpdated Flow received")
        val statusEv = statusDeferred.await()
        check(statusEv.status == "doc:1:rev:2", "EXT-3 retained onLastStatus Flow received")

        // EXT-2: suspend async call via generated dispatch_phase5_ext_wire_async.
        val summary = withTimeout(5_000) { client.summarizeAsync(doc, 5) }
        check(summary == "kt-doc:r2:span(3,9)", "EXT-2 async summarize matched: $summary")

        // EXT-4: explicit close -> double-close + use-after-close throw NullHandle.
        doc.close()
        check(client.liveHandleCount() == 0, "0 handles after close")

        var doubleClosed = false
        try { doc.close() } catch (e: DirectException) {
            doubleClosed = (e.statusCode() == WireCodec.ModStatus.NULL_HANDLE.code)
        }
        check(doubleClosed, "double close rejected with NullHandle")

        var useAfterClosed = false
        try { client.readDoc(doc) } catch (e: DirectException) {
            useAfterClosed = (e.statusCode() == WireCodec.ModStatus.NULL_HANDLE.code)
        }
        check(useAfterClosed, "use-after-close rejected with NullHandle")

        // EXT-4: AutoCloseable `use {}` scope exit closes handle automatically.
        client.openDoc("auto-close", AstNode.Empty).use { scoped ->
            check(client.liveHandleCount() == 1, "1 live handle inside use{}")
            check(client.readDoc(scoped) == AstNode.Empty, "scoped read ok")
        }
        check(client.liveHandleCount() == 0, "AutoCloseable use{} auto-closed handle")

        // EXT-4: explicit client.closeDoc(h) + double close.
        val doc2 = client.openDoc("explicit", AstNode.Empty)
        client.closeDoc(doc2)
        var doubleClientClose = false
        try { client.closeDoc(doc2) } catch (e: DirectException) {
            doubleClientClose = (e.statusCode() == WireCodec.ModStatus.NULL_HANDLE.code)
        }
        check(doubleClientClose, "double client.closeDoc rejected")

        // 4. Malformed-wire rejection (unknown tag, truncated, trailing bytes, depth > 64).
        fun expectMalformed(name: String, block: () -> Unit) {
            var threw = false
            try { block() } catch (_: Throwable) { threw = true }
            check(threw, "malformed wire not rejected: $name")
        }
        expectMalformed("unknown tag") { AstNode.decodeWire(WireCodec.Reader(byteArrayOf(-1))) }
        expectMalformed("truncated Text") { AstNode.decodeWire(WireCodec.Reader(byteArrayOf(1))) }
        expectMalformed("trailing bytes") {
            val r = WireCodec.Reader(byteArrayOf(0, 0x55))
            AstNode.decodeWire(r)
            r.requireEnd()
        }
        expectMalformed("depth > 64") {
            val w = WireCodec.Writer()
            repeat(80) { w.putU8(4); w.putStr("x") }
            w.putU8(0)
            AstNode.decodeWire(WireCodec.Reader(w.toByteArray()))
        }
    }
    nativeInstallEventBridge(null)
    println("PHASE5_EXT_KOTLIN_OK")
}
"#;

#[test]
fn kotlin_ext2_ext3_ext4_ext5_real_runtime() {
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
    let dir = temp_test_dir("kotlin");
    let spec = parse_hybrid_rust_spec(PHASE5_EXT_SPEC).expect("parse phase5_ext");
    for target in [HybridTarget::Cpp, HybridTarget::Kotlin] {
        generate_hybrid_target(&spec, target)
            .expect("generate target")
            .write_to_dir(&dir)
            .expect("write target");
    }

    let rustc = Rustc::locate();
    let rlib = rustc.build_hybrid_spec_lib(&dir, "phase5_ext", PHASE5_EXT_SPEC);
    let provider_rs = dir.join("provider.rs");
    std::fs::write(&provider_rs, NATIVE_RUST_PROVIDER_SRC).expect("write provider");
    let staticlib = dir.join("libphase5_ext_provider.a");
    rustc.build(
        &dir,
        &["--crate-type=staticlib"],
        &[("phase5_ext", rlib.as_path())],
        &provider_rs,
        &staticlib,
    );

    let host_cxx_inc = workspace_root().join("packages/core/host-cxx/include");
    let wire_bridge_cpp = dir.join("wire_bridge_jni.cpp");
    std::fs::write(&wire_bridge_cpp, JNI_WIRE_BRIDGE_CPP).expect("write wire_bridge_jni.cpp");
    let dylib = dir.join(format!(
        "{}nv_phase5_ext_jni.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    ));
    let mut cxx = crate::common::native::cxx();
    cxx.args(["-std=c++20", "-Wall", "-Wextra", "-Werror"]);
    cxx.args(crate::common::native::PIC);
    if cfg!(target_os = "macos") {
        cxx.arg("-dynamiclib");
    } else {
        cxx.arg("-shared");
    }
    cxx.arg(format!("-I{}", jdk_inc.display()))
        .arg(format!("-I{}", jdk_plat_inc.display()))
        .arg(format!("-I{}", dir.display()))
        .arg(format!("-I{}", host_cxx_inc.display()))
        .arg(dir.join("Phase5ExtHybridJni.generated.cpp"))
        .arg(&wire_bridge_cpp)
        .arg(&staticlib)
        .arg("-o")
        .arg(&dylib);
    crate::common::native::link_rust_std(&mut cxx);
    let b = cxx.output().expect("compile JNI dylib");
    assert!(
        b.status.success(),
        "JNI dylib compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );

    let host_classes = dir.join("host-java");
    let host_sources = walk_ext(&workspace_root().join("packages/core/host-java/src/main/java"), "java");
    let jc = Command::new("javac")
        .args(["--release", "11", "-Xlint:all", "-Werror", "-d"])
        .arg(&host_classes)
        .args(&host_sources)
        .output()
        .expect("javac host-java");
    assert!(jc.status.success(), "javac failed:\n{}", String::from_utf8_lossy(&jc.stderr));

    let sep = if cfg!(windows) { ";" } else { ":" };
    let coro_jar = common::find_kotlinx_coroutines_jar()
        .expect("kotlinx-coroutines-core-jvm jar required");
    let kt_cp = format!("{}{sep}{}", host_classes.display(), coro_jar.display());

    let main_kt = dir.join("Phase5ExtKotlinMain.kt");
    std::fs::write(&main_kt, KOTLIN_DRIVER_SRC).expect("write Phase5ExtKotlinMain.kt");
    let jar = dir.join("phase5-kotlin.jar");
    let kc = Command::new("kotlinc")
        .args(["-Werror", "-jvm-target", "11", "-cp", &kt_cp])
        .arg(dir.join("Phase5ExtHybridSpec.generated.kt"))
        .arg(&main_kt)
        .args(["-include-runtime", "-d"])
        .arg(&jar)
        .output()
        .expect("kotlinc");
    assert!(
        kc.status.success(),
        "kotlinc -Werror failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&kc.stdout),
        String::from_utf8_lossy(&kc.stderr)
    );

    let cp = format!("{}{sep}{kt_cp}", jar.display());
    let jr = Command::new("java")
        .args(["-Xcheck:jni", "-cp", &cp, "io.github.nativeview.hybrid.Phase5ExtKotlinMainKt"])
        .arg(&dylib)
        .output()
        .expect("run java");
    let stdout = String::from_utf8_lossy(&jr.stdout);
    assert!(
        jr.status.success() && stdout.contains("PHASE5_EXT_KOTLIN_OK"),
        "Kotlin JVM phase5_ext failed:\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&jr.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
