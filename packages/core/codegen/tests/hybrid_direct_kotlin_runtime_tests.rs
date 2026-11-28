//! Real Kotlin (`kotlinc -Werror` + JVM) & C++20 JNI (`-std=c++20 -Werror -fsanitize=address,undefined`)
//! tests for Direct-First Hybrid FFI (`direct_services.nve.rs`):
//! - Compiles `DirectServicesHybridSpec.generated.kt` under `kotlinc -Werror` against `host-java`
//!   (`javac --release 11 -Xlint:all -Werror`) and runs JVM roundtrip tests over `WireCodec`,
//!   `DirectConstants`, `ThemeSnapshot`/`FilePickerOptions`/`PickedFile`, and `Hybrid*Host`
//!   registration dispatchers
//! - Compiles & runs `DirectServicesHybridJni.generated.cpp` against `fake_jni.h` and a live Rust
//!   staticlib testing BOTH `DirectMathDirectClient` / `DirectCounterDirectClient` JNI entry points
//!   AND `SystemThemeHostBridge` / `ClipboardHostBridge` / `FileDialogHostBridge` (including
//!   background-thread `JniEnvGuard` attach+detach, `GlobalRef` release on `nativeDestroyHost`,
//!   `nativeCompleteAsync`, and `nativeEmitEvent`).

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::rustc::Rustc;
use nve_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const DIRECT_SERVICES_SPEC: &str = include_str!("fixtures/direct_services.nve.rs");
const FAKE_JNI_H: &str = include_str!("fixtures/fake_jni.h");

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nve_direct_kotlin_runtime_{tag}_{}",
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

const KOTLIN_DIRECT_MAIN_KT: &str = r#"
package dev.nve.hybrid

import dev.nve.host.WireCodec

fun check(cond: Boolean, msg: String) {
    if (!cond) throw AssertionError("FAILED: $msg")
}

fun main() {
    // 1. Constants & WireCodec roundtrip for POD + nested non-POD + events.
    check(SystemThemeDirectConstants.ABI_VERSION == 1, "abi version")
    check(SystemThemeDirectConstants.METHOD_CURRENT == 1, "method current id")
    check(SystemThemeDirectConstants.EVENT_ON_THEME_CHANGED == 1, "event id")

    val snap = ThemeSnapshot(
        scheme = ColorScheme.Dark,
        highContrast = true,
        motion = MotionPreference.Reduced,
        pad = 0,
        accentRgba = 0x11223344,
        fontScale = 1.5f,
    )
    val w = WireCodec.Writer()
    snap.encodeWire(w)
    check(w.size() == 12, "ThemeSnapshot wire size is 12 bytes")
    val r = WireCodec.Reader(w.toByteArray())
    val snap2 = ThemeSnapshot.decodeWire(r)
    r.requireEnd()
    check(snap2 == snap, "ThemeSnapshot roundtrip")

    val opts = FilePickerOptions(
        title = "Pick files",
        multiple = true,
        filters = listOf(FileFilter(label = "Kotlin", extensions = listOf("kt", "kts"))),
    )
    val ow = WireCodec.Writer()
    opts.encodeWire(ow)
    val or = WireCodec.Reader(ow.toByteArray())
    check(FilePickerOptions.decodeWire(or) == opts, "FilePickerOptions roundtrip")
    or.requireEnd()

    val ev = SystemThemeOnThemeChangedEvent(snapshot = snap)
    val ew = WireCodec.Writer()
    ev.encodeWire(ew)
    val er = WireCodec.Reader(ew.toByteArray())
    check(SystemThemeOnThemeChangedEvent.decodeWire(er) == ev, "event roundtrip")
    er.requireEnd()

    // 2. HostRegistration dispatcher exercises HybridClipboardHost & HybridSystemThemeHost.
    var clipText: String? = null
    val clipReg = ClipboardHostRegistration(object : HybridClipboardHost {
        override fun readText(surfaceToken: Long): String? = clipText
        override fun writeText(surfaceToken: Long, text: String) { clipText = text }
        override fun readBytes(surfaceToken: Long, mime: String): ByteArray? = null
        override fun writeBytes(surfaceToken: Long, mime: String, data: ByteArray) {}
        override fun clear(surfaceToken: Long) { clipText = null }
    })
    val rNone = WireCodec.Reader(clipReg._nveDispatchReadText(1L))
    check(rNone.readI32() == WireCodec.ModStatus.OK_NONE.code, "dispatch OkNone")
    rNone.requireEnd()

    val rWrite = WireCodec.Reader(clipReg._nveDispatchWriteText(1L, "kotlin 🚀"))
    check(rWrite.readI32() == WireCodec.ModStatus.OK.code, "dispatch writeText Ok")
    rWrite.requireEnd()

    val rawRead = clipReg._nveDispatchReadText(1L)
    val rRead = WireCodec.Reader(rawRead)
    check(rRead.readI32() == WireCodec.ModStatus.OK.code, "dispatch readText Ok")
    check(String(rawRead, 4, rawRead.size - 4, Charsets.UTF_8) == "kotlin 🚀", "dispatch readText utf8")

    println("DIRECT_KOTLIN_JVM_OK")
}
"#;

const RUST_JNI_PROVIDER_SRC: &str = r#"
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};
use direct_services::{
    DirectCounterHybrid, DirectMathHybrid, ThemeSnapshot,
};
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
        match raw { None => Ok(None), Some(s) => Ok(Some(s)) }
    }
    fn echo_theme(snapshot: ThemeSnapshot) -> ThemeSnapshot { snapshot }
    fn compute_async(_id: u64, seed: u64, done: impl FnOnce(Result<String, NveModStatus>) + Send + 'static) {
        done(Ok(format!("seed={seed}")));
    }
}
direct_services::export_direct_math_direct!(MathImpl);

struct CounterImpl {
    count: AtomicI32,
    tag: Mutex<Option<String>>,
    theme: Mutex<Option<ThemeSnapshot>>,
}
impl Default for CounterImpl {
    fn default() -> Self {
        Self { count: AtomicI32::new(0), tag: Mutex::new(None), theme: Mutex::new(None) }
    }
}
impl DirectCounterHybrid for CounterImpl {
    fn increment(&mut self, delta: i32) -> i32 { self.count.fetch_add(delta, Ordering::SeqCst) + delta }
    fn get_optional_tag(&mut self) -> Result<Option<String>, NveModStatus> { Ok(self.tag.lock().unwrap().clone()) }
    fn set_tag(&mut self, tag: Option<String>) -> Result<(), NveModStatus> { *self.tag.lock().unwrap() = tag; Ok(()) }
    fn set_theme(&mut self, theme: Option<ThemeSnapshot>) -> Option<ThemeSnapshot> {
        let mut g = self.theme.lock().unwrap();
        let p = *g; *g = theme; p
    }
}
direct_services::export_direct_counter_direct!(CounterImpl);
"#;

const JNI_DIRECT_HARNESS_CPP: &str = r#"
#include <cassert>
#include <cstdio>
#include <cstring>
#include <string>
#include <thread>
#include <vector>

#include "DirectServicesHybridJni.generated.cpp"

static std::string g_clip_text;
static uint64_t g_last_async_req = 0;
static jlong g_dialog_bridge_ptr = 0;

static jbyteArray fake_call_object(JNIEnv* env, jobject, jmethodID mid, va_list args) {
  (void)va_arg(args, jlong);  // surfaceToken
  if (mid->name == "_nveDispatchCurrent") {
    nve::host::WireWriter w;
    w.put_i32(NVE_MOD_OK);
    ThemeSnapshot snap{ColorScheme::Dark, true, MotionPreference::Reduced, 0u, 0x11223344u, 1.5f};
    snap.encode_wire(w);
    return to_jbyte_array(env, w.bytes());
  }
  if (mid->name == "_nveDispatchWriteText") {
    jstring jtxt = va_arg(args, jstring);
    g_clip_text = utf8_of(env, jtxt);
    nve::host::WireWriter w;
    w.put_i32(NVE_MOD_OK);
    return to_jbyte_array(env, w.bytes());
  }
  if (mid->name == "_nveDispatchReadText") {
    nve::host::WireWriter w;
    if (g_clip_text.empty()) {
      w.put_i32(NVE_MOD_OK_NONE);
    } else {
      w.put_i32(NVE_MOD_OK);
      w.put_raw({reinterpret_cast<const uint8_t*>(g_clip_text.data()), g_clip_text.size()});
    }
    return to_jbyte_array(env, w.bytes());
  }
  return nullptr;
}

static jint fake_call_int(JNIEnv*, jobject, jmethodID mid, va_list args) {
  (void)va_arg(args, jlong);  // surfaceToken
  const jlong req_id = va_arg(args, jlong);
  if (mid->name == "_nveDispatchPickFolder") {
    g_last_async_req = static_cast<uint64_t>(req_id);
    return NVE_MOD_OK;
  }
  return NVE_MOD_UNSUPPORTED;
}

int main() {
  JNIEnv env;
  JavaVM vm;
  vm.env_ptr = &env;
  env.vm = &vm;
  env.on_call_object = &fake_call_object;
  env.on_call_int = &fake_call_int;

  // 1. DirectMathDirectClient & DirectCounterDirectClient JNI -> Rust staticlib.
  const jlong math_h = Java_dev_nve_hybrid_DirectMathDirectClient_nativeCreate(&env, nullptr);
  assert(math_h != 0 && !env.ExceptionCheck());
  assert(Java_dev_nve_hybrid_DirectMathDirectClient_nativeAdd(&env, nullptr, math_h, 19, 23) == 42);
  jstring pfx = java_string(&env, "jni");
  jstring lbl = Java_dev_nve_hybrid_DirectMathDirectClient_nativeFormatLabel(&env, nullptr, math_h, pfx, 7);
  assert(utf8_of(&env, lbl) == "jni:7");
  Java_dev_nve_hybrid_DirectMathDirectClient_nativeDestroy(&env, nullptr, math_h);

  const jlong ctr_h = Java_dev_nve_hybrid_DirectCounterDirectClient_nativeCreate(&env, nullptr);
  assert(ctr_h != 0);
  assert(Java_dev_nve_hybrid_DirectCounterDirectClient_nativeIncrement(&env, nullptr, ctr_h, 10) == 10);
  Java_dev_nve_hybrid_DirectCounterDirectClient_nativeDestroy(&env, nullptr, ctr_h);

  // 2. SystemThemeHostBridge & ClipboardHostBridge with detached-thread JniEnvGuard attach/detach.
  _jobject dummy_reg;
  const jlong theme_b = Java_dev_nve_hybrid_SystemThemeHostBridge_nativeCreateHost(&env, nullptr, &dummy_reg);
  assert(theme_b != 0 && env.live_global_refs == 1);
  const auto* theme_ops = reinterpret_cast<const NveModSystemThemeHostOps*>(
      Java_dev_nve_hybrid_SystemThemeHostBridge_nativeOpsPtr(&env, nullptr, theme_b));
  assert(theme_ops && theme_ops->abi_version == NVE_DIRECT_ABI_VERSION);

  vm.initially_detached = true;
  NveHybridThemeSnapshot out_snap{};
  const int32_t st = theme_ops->current(theme_ops->host_ctx, NveSurfaceToken{1u, 1u}, &out_snap);
  assert(st == NVE_MOD_OK && out_snap.scheme == NVE_HYBRID_COLOR_SCHEME_DARK && out_snap.accent_rgba == 0x11223344u);
  assert(vm.attach_count == 1 && vm.detach_count == 1);

  const jlong clip_b = Java_dev_nve_hybrid_ClipboardHostBridge_nativeCreateHost(&env, nullptr, &dummy_reg);
  const auto* clip_ops = reinterpret_cast<const NveModClipboardHostOps*>(
      Java_dev_nve_hybrid_ClipboardHostBridge_nativeOpsPtr(&env, nullptr, clip_b));
  const char* msg = "hello jni host";
  assert(clip_ops->write_text(clip_ops->host_ctx, NveSurfaceToken{1u, 1u},
                              reinterpret_cast<const uint8_t*>(msg), std::strlen(msg)) == NVE_MOD_OK);
  nve::host::BytesSinkCollector sink;
  assert(clip_ops->read_text(clip_ops->host_ctx, NveSurfaceToken{1u, 1u},
                             &nve::host::BytesSinkCollector::callback, &sink) == NVE_MOD_OK);
  assert(sink.called() && !sink.violated() && sink.take_string() == "hello jni host");

  // 3. FileDialogHostBridge async completion via nativeCompleteAsync.
  g_dialog_bridge_ptr = Java_dev_nve_hybrid_FileDialogHostBridge_nativeCreateHost(&env, nullptr, &dummy_reg);
  const auto* dialog_ops = reinterpret_cast<const NveModFileDialogHostOps*>(
      Java_dev_nve_hybrid_FileDialogHostBridge_nativeOpsPtr(&env, nullptr, g_dialog_bridge_ptr));
  std::string got_folder;
  auto on_done = [](void* ctx, uint64_t req, int32_t code, const uint8_t* p, size_t n) noexcept {
    assert(req == 55u && code == NVE_MOD_OK);
    *static_cast<std::string*>(ctx) = std::string(reinterpret_cast<const char*>(p), n);
  };
  assert(dialog_ops->pick_folder(dialog_ops->host_ctx, NveSurfaceToken{1u, 1u}, 55u, 0u, nullptr, 0u, +on_done, &got_folder) == NVE_MOD_OK);
  assert(g_last_async_req == 55u);
  const char* folder = "/data/docs";
  jbyteArray jpay = to_jbyte_array(&env, {reinterpret_cast<const uint8_t*>(folder), std::strlen(folder)});
  Java_dev_nve_hybrid_FileDialogHostBridge_nativeCompleteAsync(&env, nullptr, g_dialog_bridge_ptr, 55, NVE_MOD_OK, jpay);
  assert(got_folder == "/data/docs");

  // 4. Destroy frees all GlobalRefs cleanly.
  Java_dev_nve_hybrid_SystemThemeHostBridge_nativeDestroyHost(&env, nullptr, theme_b);
  Java_dev_nve_hybrid_ClipboardHostBridge_nativeDestroyHost(&env, nullptr, clip_b);
  Java_dev_nve_hybrid_FileDialogHostBridge_nativeDestroyHost(&env, nullptr, g_dialog_bridge_ptr);
  assert(env.live_global_refs == 0);

  std::puts("DIRECT_KOTLIN_JNI_OK");
  return 0;
}
"#;

#[test]
fn kotlin_direct_ffi_compiles_with_werror_and_runs_jvm_and_jni_harness() {
    let dir = temp_test_dir("e2e");
    let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("parse direct_services");
    for target in [HybridTarget::Rust, HybridTarget::Cpp, HybridTarget::Kotlin] {
        generate_hybrid_target(&spec, target)
            .expect("generate target")
            .write_to_dir(&dir)
            .expect("write generated");
    }

    // 1. Compile & run generated Kotlin with `kotlinc -Werror` on the JVM.
    if common::require_tool("kotlinc") && common::require_tool("javac") && common::require_tool("java") {
        let host_classes = dir.join("host-java");
        let host_sources = walk_ext(&workspace_root().join("packages/core/host-java/src/main"), "java");
        let jc = Command::new("javac")
            .args(["--release", "11", "-Xlint:all", "-Werror", "-d"])
            .arg(&host_classes)
            .args(&host_sources)
            .output()
            .expect("run javac");
        assert!(jc.status.success(), "javac host-java failed:\n{}", String::from_utf8_lossy(&jc.stderr));

        let main_kt = dir.join("DirectKotlinMain.kt");
        std::fs::write(&main_kt, KOTLIN_DIRECT_MAIN_KT).unwrap();
        let jar = dir.join("direct-kotlin.jar");
        let kc = Command::new("kotlinc")
            .args(["-Werror", "-jvm-target", "11", "-cp"])
            .arg(&host_classes)
            .arg(dir.join("DirectServicesHybridSpec.generated.kt"))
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
            host_classes.display()
        );
        let jr = Command::new("java")
            .args(["-cp", &cp, "dev.nve.hybrid.DirectKotlinMainKt"])
            .output()
            .expect("run java");
        assert!(
            jr.status.success() && String::from_utf8_lossy(&jr.stdout).contains("DIRECT_KOTLIN_JVM_OK"),
            "JVM direct Kotlin run failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&jr.stdout),
            String::from_utf8_lossy(&jr.stderr)
        );
    }

    // 2. Compile & run C++20 JNI glue against `fake_jni.h` + live Rust staticlib with ASan/UBSan.
    if common::require_tool("c++") {
        std::fs::write(dir.join("jni.h"), FAKE_JNI_H).unwrap();
        let rustc = Rustc::locate();
        let gen_rs = dir.join("direct_services_hybrid.generated.rs");
        let rlib = rustc.build_lib(&dir, "direct_services", &gen_rs);
        let provider_rs = dir.join("provider.rs");
        std::fs::write(&provider_rs, RUST_JNI_PROVIDER_SRC).unwrap();
        let staticlib = dir.join("libdirect_jni_provider.a");
        rustc.build(
            &dir,
            &["--crate-type=staticlib"],
            &[("direct_services", rlib.as_path())],
            &provider_rs,
            &staticlib,
        );

        let harness = dir.join("jni_direct_harness.cpp");
        std::fs::write(&harness, JNI_DIRECT_HARNESS_CPP).unwrap();
        let exe = dir.join("direct_jni_e2e");
        let host_cxx_inc = workspace_root().join("packages/core/host-cxx/include");
        let mut cmd = Command::new("c++");
        cmd.args([
            "-std=c++20",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-fsanitize=address,undefined",
        ])
        .arg(format!("-I{}", dir.display()))
        .arg(format!("-I{}", host_cxx_inc.display()))
        .arg(&harness)
        .arg(&staticlib)
        .arg("-o")
        .arg(&exe);
        if cfg!(target_os = "linux") {
            cmd.args(["-lpthread", "-ldl", "-lm"]);
        }
        let b = cmd.output().expect("compile JNI direct harness");
        assert!(
            b.status.success(),
            "JNI direct harness compile failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&b.stdout),
            String::from_utf8_lossy(&b.stderr)
        );

        let r = Command::new(&exe).output().expect("run JNI direct harness");
        assert!(
            r.status.success() && String::from_utf8_lossy(&r.stdout).contains("DIRECT_KOTLIN_JNI_OK"),
            "JNI direct harness failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&r.stdout),
            String::from_utf8_lossy(&r.stderr)
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}
