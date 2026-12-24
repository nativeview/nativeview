//! Real Kotlin (`kotlinc -Werror` + JVM + real `System.load` JNI `.dylib`/`.so`) & C++20 CheckJNI
//! (`-std=c++20 -Werror -fsanitize=address,undefined`) tests for Direct-First Hybrid FFI
//! (`direct_services.rs`):
//! - Compiles `DirectServicesHybridSpec.generated.kt` under `kotlinc -Werror` against `host-java`
//!   (`javac --release 11 -Xlint:all -Werror`), testing `WireCodec`, `ClipboardOnTextChangedEvent`
//!   (`Option<String>` `[0]`/`[1]`/`[1, raw...]`), lone-surrogate rejection, `FixedArray` wire
//!   round-trip, and `Hybrid*Host` dispatchers.
//! - Compiles `DirectServicesHybridJni.generated.cpp` + live Rust staticlib into a **REAL JNI
//!   shared library** against the JDK's real `jni.h` and executes `System.load` inside the live JVM!
//! - Runs the C++20 `fake_jni.h` CheckJNI stress harness under ASan/UBSan verifying
//!   `live_local_refs == 0`, `live_global_refs == 0`, `!checkjni_error`, OOM injection
//!   (`fail_new_string` & `fail_new_byte_array`), Java exception cleanup, panic-in-async,
//!   and `nativeDestroyHost` unregister + late `nativeCompleteAsync` zero-UAF quiescing.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::rustc::Rustc;
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const DIRECT_SERVICES_SPEC: &str = include_str!("../../../fixtures/direct_services.rs");
const FAKE_JNI_H: &str = include_str!("../../../fixtures/fake_jni.h");

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_direct_kotlin_runtime_{tag}_{}",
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
        let trimmed = line.trim();
        trimmed.strip_prefix("java.home = ").map(PathBuf::from)
    })?;
    let inc = home.join("include");
    if !inc.join("jni.h").is_file() {
        return None;
    }
    let platform_dir = if cfg!(target_os = "macos") {
        inc.join("darwin")
    } else if cfg!(target_os = "linux") {
        inc.join("linux")
    } else if cfg!(target_os = "windows") {
        inc.join("win32")
    } else {
        return None;
    };
    if platform_dir.is_dir() {
        Some((inc, platform_dir))
    } else {
        None
    }
}

const KOTLIN_DIRECT_MAIN_KT: &str = r#"
package io.github.nativeview.hybrid

import io.github.nativeview.host.WireCodec

fun check(cond: Boolean, msg: String) {
    if (!cond) throw AssertionError("FAILED: $msg")
}

external fun nativeCallDialogPickFolder(opsPtr: Long): Int

fun main(args: Array<String>) {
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

    // Strict UTF-8 lone-surrogate rejection.
    var surrogateCaught = false
    try {
        WireCodec.utf8BytesStrict("\uD800")
    } catch (_: io.github.nativeview.host.BinCodecException) {
        surrogateCaught = true
    }
    check(surrogateCaught, "utf8BytesStrict must reject lone UTF-16 surrogates")

    // FixedArray wire roundtrip.
    val arr = FixedVec4(values = listOf(10, -20, 30, 40))
    val aw = WireCodec.Writer()
    arr.encodeWire(aw)
    check(aw.size() == 16, "FixedVec4 wire size is 16 bytes")
    val ar = WireCodec.Reader(aw.toByteArray())
    check(FixedVec4.decodeWire(ar) == arr, "FixedVec4 roundtrip")
    ar.requireEnd()

    // 2. HostRegistration dispatcher exercises ClipboardProvider & SystemThemeProvider.
    var clipText: String? = null
    val clipImpl = object : ClipboardProvider {
        override fun readText(surfaceToken: Long): String? = clipText
        override fun writeText(surfaceToken: Long, text: String) { clipText = text }
        override fun readBytes(surfaceToken: Long, mime: String): ByteArray? = null
        override fun writeBytes(surfaceToken: Long, mime: String, data: ByteArray) {}
        override fun clear(surfaceToken: Long) { clipText = null }
    }
    val clipReg = ClipboardHostRegistration(clipImpl)
    val rNone = WireCodec.Reader(clipReg._nvDispatchReadText(1L))
    check(rNone.readI32() == WireCodec.ModStatus.OK_NONE.code, "dispatch OkNone")
    rNone.requireEnd()

    val rWrite = WireCodec.Reader(clipReg._nvDispatchWriteText(1L, "kotlin 🚀"))
    check(rWrite.readI32() == WireCodec.ModStatus.OK.code, "dispatch writeText Ok")
    rWrite.requireEnd()

    val rawRead = clipReg._nvDispatchReadText(1L)
    val rRead = WireCodec.Reader(rawRead)
    check(rRead.readI32() == WireCodec.ModStatus.OK.code, "dispatch readText Ok")
    check(String(rawRead, 4, rawRead.size - 4, Charsets.UTF_8) == "kotlin 🚀", "dispatch readText utf8")

    // 3. When passed a real compiled JNI shared library, load it live into the JVM!
    if (args.isNotEmpty() && args[0].isNotEmpty()) {
        System.load(args[0])
        DirectMathDirectClient.create().use { math ->
            check(math.add(19L, 23L) == 42L, "live JVM JNI add")
            check(math.formatLabel("jvm", -7) == "jvm:-7", "live JVM JNI formatLabel")
            val xored = math.xorBytes(byteArrayOf(0x10, 0xFF.toByte()), 0xAA)
            check(xored.size == 2 && xored[0] == 0xBA.toByte() && xored[1] == 0x55.toByte(), "live JVM JNI xorBytes")
            // A string argument is its UTF-8 bytes: empty, emoji, embedded NUL, and past the retained buffer.
            for (s in listOf("", "account:alice", "é世🚀", "a\u0000b", "é世🚀".repeat(20_000))) {
                check(math.xorBytes(s, 0).contentEquals(s.toByteArray()), "live JVM JNI xorBytes(String)")
            }
            check(math.checkedDiv(84L, 2L) == 42L, "live JVM JNI checkedDiv")
            check(math.parseNonEmpty(null) == null, "live JVM JNI parseNonEmpty null")
            check(math.parseNonEmpty("") == "", "live JVM JNI parseNonEmpty empty")
            check(math.parseNonEmpty("ok") == "ok", "live JVM JNI parseNonEmpty ok")
            check(math.echoTheme(snap) == snap, "live JVM JNI echoTheme")
            check(math.computeAsync(55L) == "seed=55", "live JVM JNI computeAsync")
        }
        DirectCounterDirectClient.create().use { ctr ->
            check(ctr.increment(5) == 5 && ctr.increment(-2) == 3, "live JVM JNI counter")
            check(ctr.getOptionalTag() == null, "live JVM JNI tag null")
            ctr.setTag("live-jvm")
            check(ctr.getOptionalTag() == "live-jvm", "live JVM JNI tag set")
            check(ctr.setTheme(snap) == null, "live JVM JNI setTheme first")
            check(ctr.setTheme(null) == snap, "live JVM JNI setTheme prev")
        }
        ClipboardHostBridge.create(clipImpl).use { reg ->
            check(reg.opsPointer != 0L, "live JVM JNI Clipboard host opsPointer")
        }
        SystemThemeHostBridge.create(object : SystemThemeProvider {
            override fun current(surfaceToken: Long): ThemeSnapshot = snap
            override fun setPreferredScheme(surfaceToken: Long, scheme: ColorScheme) {}
        }).use { reg ->
            check(reg.opsPointer != 0L, "live JVM JNI SystemTheme host opsPointer")
        }
        FileDialogHostBridge.create(object : FileDialogProvider {
            override fun openFiles(surfaceToken: Long, requestId: Long, options: FilePickerOptions, onDone: (Int, List<PickedFile>?) -> Unit) {}
            override fun pickFolder(surfaceToken: Long, requestId: Long, title: String?, onDone: (Int, String?) -> Unit) {
                // P2-3: Returning a lone UTF-16 surrogate triggers BinCodecException inside `_nvCb`;
                // `_nvCb` must catch it and invoke `_completeAsync(..., CODEC, null)` so Rust never hangs.
                onDone(WireCodec.ModStatus.OK.code, "\uD800")
            }
        }).use { reg ->
            check(reg.opsPointer != 0L, "live JVM JNI FileDialog host opsPointer")
            val gotSt = nativeCallDialogPickFolder(reg.opsPointer)
            check(gotSt == WireCodec.ModStatus.CODEC.code, "expected CODEC (-11) on lone surrogate in async onDone, got $gotSt")
        }
        println("DIRECT_KOTLIN_REAL_JNI_OK")
    }

    println("DIRECT_KOTLIN_JVM_OK")
}
"#;

const FIXED_ARRAY_SPEC: &str = r#"
#[nativeview_hybrid_spec(namespace = "fixed_kotlin")]
pub mod ffi {
    #[nv_hybrid_struct]
    #[repr(C)]
    pub struct FixedVec4 {
        pub values: [i32; 4],
    }

    #[nv_hybrid_module(name = "FixedEcho", binding = "direct", impl = "rust", stateless = true)]
    pub trait FixedEchoSpec {
        fn sum(v: FixedVec4) -> i32;
    }
}
"#;

const RUST_JNI_PROVIDER_SRC: &str = r#"
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};
use direct_services::{
    DirectCounterHybrid, DirectMathHybrid, ThemeSnapshot, decode_clipboard_on_text_changed,
};
use nativeview_abi::NvModStatus;

struct MathImpl;
impl DirectMathHybrid for MathImpl {
    fn add(a: i64, b: i64) -> i64 { a + b }
    fn format_label(prefix: &str, value: i32) -> String { format!("{prefix}:{value}") }
    fn xor_bytes(data: &[u8], key: u8) -> Vec<u8> { data.iter().map(|b| b ^ key).collect() }
    fn checked_div(a: i64, b: i64) -> Result<i64, NvModStatus> {
        if b == 0 { Err(NvModStatus::InvalidArg) } else { Ok(a / b) }
    }
    fn parse_non_empty(raw: Option<String>) -> Result<Option<String>, String> {
        match raw { None => Ok(None), Some(s) => Ok(Some(s)) }
    }
    fn echo_theme(snapshot: ThemeSnapshot) -> ThemeSnapshot { snapshot }
    fn compute_async(_id: u64, seed: u64, done: impl FnOnce(Result<String, NvModStatus>) + Send + 'static) {
        if seed == 999_001 {
            let _keep = done;
            panic!("jni panic before done");
        }
        if seed == 999_002 {
            done(Ok("jni-before-panic".to_owned()));
            panic!("jni panic after done");
        }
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
    fn get_optional_tag(&mut self) -> Result<Option<String>, NvModStatus> { Ok(self.tag.lock().unwrap().clone()) }
    fn set_tag(&mut self, tag: Option<String>) -> Result<(), NvModStatus> { *self.tag.lock().unwrap() = tag; Ok(()) }
    fn set_theme(&mut self, theme: Option<ThemeSnapshot>) -> Option<ThemeSnapshot> {
        let mut g = self.theme.lock().unwrap();
        let p = *g; *g = theme; p
    }
}
direct_services::export_direct_counter_direct!(CounterImpl);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_test_decode_opt_text_event(ptr: *const u8, len: usize) -> i32 {
    let bytes = if len == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(ptr, len) } };
    match decode_clipboard_on_text_changed(bytes) {
        Ok(ev) => match ev.text.as_deref() {
            None => 10,
            Some("") => 11,
            Some("jni-opt") => 12,
            _ => -1,
        },
        Err(_) => -2,
    }
}
"#;

const JNI_DIRECT_HARNESS_CPP: &str = r#"
#include <cassert>
#include <cstdio>
#include <cstring>
#include <string>
#include <thread>
#include <vector>

#include "DirectServicesHybridJni.generated.cpp"

extern "C" int32_t nv_test_decode_opt_text_event(const uint8_t* ptr, size_t len);

static std::string g_clip_text;
static uint64_t g_last_async_req = 0;
static jlong g_dialog_bridge_ptr = 0;
static bool g_throw_in_read_text = false;
static int g_unreg_calls = 0;
static int g_reg_calls = 0;
static int g_wire_reg_calls = 0;

static int32_t mock_reg_ops(uint32_t, uint64_t, const void*, size_t) {
  ++g_reg_calls;
  return NV_MOD_OK;
}
static uint32_t mock_unreg_ops(uint32_t, uint64_t, const void*) {
  ++g_unreg_calls;
  return 1u;
}
static int32_t mock_reg_wire_bridge(uint32_t, uint64_t, NvDirectWireBridgeFn fn) {
  assert(fn != nullptr);
  ++g_wire_reg_calls;
  return NV_MOD_OK;
}
static int32_t mock_event_sink(void*, NvSurfaceToken, uint32_t, uint32_t, uint32_t, const uint8_t* ptr, size_t len) {
  return nv_test_decode_opt_text_event(ptr, len);
}

static jbyteArray fake_call_object(JNIEnv* env, jobject, jmethodID mid, va_list args) {
  (void)va_arg(args, jlong);  // surfaceToken
  if (mid->name == "_nvDispatchCurrent") {
    nv::host::WireWriter w;
    w.put_i32(NV_MOD_OK);
    ThemeSnapshot snap{ColorScheme::Dark, true, MotionPreference::Reduced, 0u, 0x11223344u, 1.5f};
    snap.encode_wire(w);
    return to_jbyte_array(env, w.bytes());
  }
  if (mid->name == "_nvDispatchWriteText") {
    jstring jtxt = va_arg(args, jstring);
    g_clip_text = utf8_of(env, jtxt);
    nv::host::WireWriter w;
    w.put_i32(NV_MOD_OK);
    return to_jbyte_array(env, w.bytes());
  }
  if (mid->name == "_nvDispatchReadText") {
    if (g_throw_in_read_text) {
      jclass cls = env->FindClass("java/lang/IllegalStateException");
      env->ThrowNew(cls, "host callback boom");
      env->DeleteLocalRef(cls);
      return nullptr;
    }
    nv::host::WireWriter w;
    if (g_clip_text.empty()) {
      w.put_i32(NV_MOD_OK_NONE);
    } else {
      w.put_i32(NV_MOD_OK);
      w.put_raw({reinterpret_cast<const uint8_t*>(g_clip_text.data()), g_clip_text.size()});
    }
    return to_jbyte_array(env, w.bytes());
  }
  return nullptr;
}

static jint fake_call_int(JNIEnv*, jobject, jmethodID mid, va_list args) {
  (void)va_arg(args, jlong);  // surfaceToken
  const jlong req_id = va_arg(args, jlong);
  if (mid->name == "_nvDispatchPickFolder") {
    g_last_async_req = static_cast<uint64_t>(req_id);
    return NV_MOD_OK;
  }
  return NV_MOD_UNSUPPORTED;
}

int main() {
  JNIEnv env;
  JavaVM vm;
  vm.env_ptr = &env;
  env.vm = &vm;
  env.on_call_object = &fake_call_object;
  env.on_call_int = &fake_call_int;

  // 1. DirectMathDirectClient & DirectCounterDirectClient JNI -> Rust staticlib.
  const jlong math_h = Java_io_github_nativeview_hybrid_DirectMathDirectClient_nativeCreate(&env, nullptr);
  assert(math_h != 0 && !env.ExceptionCheck());
  assert(Java_io_github_nativeview_hybrid_DirectMathDirectClient_nativeAdd(&env, nullptr, math_h, 19, 23) == 42);
  jstring pfx = java_string(&env, "jni");
  jstring lbl = Java_io_github_nativeview_hybrid_DirectMathDirectClient_nativeFormatLabel(&env, nullptr, math_h, pfx, 7);
  assert(utf8_of(&env, lbl) == "jni:7");
  env.DeleteLocalRef(pfx);
  env.DeleteLocalRef(lbl);

  // Panic-in-async before and after `done`: zero CheckJNI errors, zero local ref leaks.
  jstring p_before = Java_io_github_nativeview_hybrid_DirectMathDirectClient_nativeComputeAsync(&env, nullptr, math_h, 999001);
  assert(p_before == nullptr && env.ExceptionCheck());
  env.ExceptionClear();
  jstring p_after = Java_io_github_nativeview_hybrid_DirectMathDirectClient_nativeComputeAsync(&env, nullptr, math_h, 999002);
  assert(p_after != nullptr && !env.ExceptionCheck() && utf8_of(&env, p_after) == "jni-before-panic");
  env.DeleteLocalRef(p_after);
  Java_io_github_nativeview_hybrid_DirectMathDirectClient_nativeDestroy(&env, nullptr, math_h);
  assert(!env.checkjni_error && env.live_local_refs == 0);

  const jlong ctr_h = Java_io_github_nativeview_hybrid_DirectCounterDirectClient_nativeCreate(&env, nullptr);
  assert(ctr_h != 0);
  assert(Java_io_github_nativeview_hybrid_DirectCounterDirectClient_nativeIncrement(&env, nullptr, ctr_h, 10) == 10);
  Java_io_github_nativeview_hybrid_DirectCounterDirectClient_nativeDestroy(&env, nullptr, ctr_h);
  assert(!env.checkjni_error && env.live_local_refs == 0);

  // 2. SystemThemeHostBridge & ClipboardHostBridge with detached-thread JniEnvGuard attach/detach.
  _jobject dummy_reg;
  const jlong theme_b = Java_io_github_nativeview_hybrid_SystemThemeHostBridge_nativeCreateHost(&env, nullptr, &dummy_reg);
  assert(theme_b != 0 && env.live_global_refs == 1 && env.live_local_refs == 0);
  const auto* theme_ops = reinterpret_cast<const NvModSystemThemeHostOps*>(
      Java_io_github_nativeview_hybrid_SystemThemeHostBridge_nativeOpsPtr(&env, nullptr, theme_b));
  assert(theme_ops && theme_ops->abi_version == NV_DIRECT_ABI_VERSION);

  vm.initially_detached = true;
  NvHybridThemeSnapshot out_snap{};
  const int32_t st = theme_ops->current(theme_ops->host_ctx, NvSurfaceToken{1u, 1u}, &out_snap);
  assert(st == NV_MOD_OK && out_snap.scheme == NV_HYBRID_COLOR_SCHEME_DARK && out_snap.accent_rgba == 0x11223344u);
  assert(vm.attach_count == 1 && vm.detach_count == 1 && env.live_local_refs == 0 && !env.checkjni_error);

  const jlong clip_b = Java_io_github_nativeview_hybrid_ClipboardHostBridge_nativeCreateHost(&env, nullptr, &dummy_reg);
  assert(Java_io_github_nativeview_hybrid_ClipboardHostBridge_nativeRegisterHost(
             &env, nullptr,
             reinterpret_cast<jlong>(&mock_reg_ops),
             reinterpret_cast<jlong>(&mock_unreg_ops),
             reinterpret_cast<jlong>(&mock_reg_wire_bridge),
             clip_b) == NV_MOD_OK);
  assert(g_reg_calls == 1 && g_wire_reg_calls == 1);
  const auto* clip_ops = reinterpret_cast<const NvModClipboardHostOps*>(
      Java_io_github_nativeview_hybrid_ClipboardHostBridge_nativeOpsPtr(&env, nullptr, clip_b));
  const char* msg = "hello jni host";
  assert(clip_ops->write_text(clip_ops->host_ctx, NvSurfaceToken{1u, 1u},
                              reinterpret_cast<const uint8_t*>(msg), std::strlen(msg)) == NV_MOD_OK);
  nv::host::BytesSinkCollector sink;
  assert(clip_ops->read_text(clip_ops->host_ctx, NvSurfaceToken{1u, 1u},
                             &nv::host::BytesSinkCollector::callback, &sink) == NV_MOD_OK);
  assert(sink.called() && !sink.violated() && sink.take_string() == "hello jni host");
  assert(env.live_local_refs == 0 && !env.checkjni_error);

  // 2b. CheckJNI OOM injection (`fail_new_string` & `fail_new_byte_array`) + Java exception cleanup!
  env.fail_new_string = true;
  env.new_string_raises_oom = true;
  assert(clip_ops->write_text(clip_ops->host_ctx, NvSurfaceToken{1u, 1u},
                              reinterpret_cast<const uint8_t*>(msg), std::strlen(msg)) < 0);
  assert(!env.checkjni_error && !env.ExceptionCheck() && env.live_local_refs == 0);
  env.fail_new_string = false;
  env.new_string_raises_oom = false;

  env.fail_new_byte_array = true;
  env.new_byte_array_raises_oom = true;
  nv::host::BytesSinkCollector oom_sink;
  assert(clip_ops->read_text(clip_ops->host_ctx, NvSurfaceToken{1u, 1u},
                             &nv::host::BytesSinkCollector::callback, &oom_sink) < 0);
  assert(!env.checkjni_error && !env.ExceptionCheck() && env.live_local_refs == 0);
  env.fail_new_byte_array = false;
  env.new_byte_array_raises_oom = false;

  g_throw_in_read_text = true;
  nv::host::BytesSinkCollector exc_sink;
  assert(clip_ops->read_text(clip_ops->host_ctx, NvSurfaceToken{1u, 1u},
                             &nv::host::BytesSinkCollector::callback, &exc_sink) < 0);
  assert(!env.checkjni_error && !env.ExceptionCheck() && env.live_local_refs == 0);
  g_throw_in_read_text = false;

  // 2c. Option<String> event parity through JNI `nativeEmitEvent` -> Rust `decode_clipboard_on_text_changed`.
  const uint8_t ev_none[] = {0u};
  const uint8_t ev_empty[] = {1u};
  const uint8_t ev_str[] = {1u, 'j', 'n', 'i', '-', 'o', 'p', 't'};
  jbyteArray j_none = to_jbyte_array(&env, ev_none);
  jbyteArray j_empty = to_jbyte_array(&env, ev_empty);
  jbyteArray j_str = to_jbyte_array(&env, ev_str);
  assert(Java_io_github_nativeview_hybrid_ClipboardHostBridge_nativeEmitEvent(
             &env, nullptr, reinterpret_cast<jlong>(&mock_event_sink), 0, 1, 2, 0, j_none) == 10);
  assert(Java_io_github_nativeview_hybrid_ClipboardHostBridge_nativeEmitEvent(
             &env, nullptr, reinterpret_cast<jlong>(&mock_event_sink), 0, 1, 2, 0, j_empty) == 11);
  assert(Java_io_github_nativeview_hybrid_ClipboardHostBridge_nativeEmitEvent(
             &env, nullptr, reinterpret_cast<jlong>(&mock_event_sink), 0, 1, 2, 0, j_str) == 12);
  env.DeleteLocalRef(j_none);
  env.DeleteLocalRef(j_empty);
  env.DeleteLocalRef(j_str);
  assert(!env.checkjni_error && env.live_local_refs == 0);

  // 3. FileDialogHostBridge async completion via nativeCompleteAsync + safe late call after destroy!
  g_dialog_bridge_ptr = Java_io_github_nativeview_hybrid_FileDialogHostBridge_nativeCreateHost(&env, nullptr, &dummy_reg);
  const auto* dialog_ops = reinterpret_cast<const NvModFileDialogHostOps*>(
      Java_io_github_nativeview_hybrid_FileDialogHostBridge_nativeOpsPtr(&env, nullptr, g_dialog_bridge_ptr));
  std::string got_folder;
  auto on_done = [](void* ctx, uint64_t req, int32_t code, const uint8_t* p, size_t n) noexcept {
    assert(req == 55u && code == NV_MOD_OK);
    *static_cast<std::string*>(ctx) = std::string(reinterpret_cast<const char*>(p), n);
  };
  assert(dialog_ops->pick_folder(dialog_ops->host_ctx, NvSurfaceToken{1u, 1u}, 55u, 0u, nullptr, 0u, +on_done, &got_folder) == NV_MOD_OK);
  assert(g_last_async_req == 55u);
  const char* folder = "/data/docs";
  jbyteArray jpay = to_jbyte_array(&env, {reinterpret_cast<const uint8_t*>(folder), std::strlen(folder)});
  Java_io_github_nativeview_hybrid_FileDialogHostBridge_nativeCompleteAsync(&env, nullptr, g_dialog_bridge_ptr, 55, NV_MOD_OK, jpay);
  assert(got_folder == "/data/docs");
  env.DeleteLocalRef(jpay);

  // 4. Destroy frees all GlobalRefs, invokes unregister callback, and renders late nativeCompleteAsync a safe no-op!
  Java_io_github_nativeview_hybrid_SystemThemeHostBridge_nativeDestroyHost(&env, nullptr, theme_b);
  Java_io_github_nativeview_hybrid_ClipboardHostBridge_nativeDestroyHost(&env, nullptr, clip_b);
  assert(g_unreg_calls == 1);
  Java_io_github_nativeview_hybrid_FileDialogHostBridge_nativeDestroyHost(&env, nullptr, g_dialog_bridge_ptr);
  Java_io_github_nativeview_hybrid_FileDialogHostBridge_nativeCompleteAsync(&env, nullptr, g_dialog_bridge_ptr, 55, NV_MOD_OK, nullptr);
  assert(env.live_global_refs == 0 && env.live_local_refs == 0 && !env.checkjni_error);

  std::puts("DIRECT_KOTLIN_JNI_OK");
  return 0;
}
"#;

#[test]
fn kotlin_direct_ffi_compiles_with_werror_and_runs_jvm_and_jni_harness() {
    let dir = temp_test_dir("e2e");
    let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("parse direct_services");
    for target in [HybridTarget::Cpp, HybridTarget::Kotlin] {
        generate_hybrid_target(&spec, target)
            .expect("generate target")
            .write_to_dir(&dir)
            .expect("write generated");
    }
    let fixed_spec = parse_hybrid_rust_spec(FIXED_ARRAY_SPEC).expect("parse fixed_kotlin");
    generate_hybrid_target(&fixed_spec, HybridTarget::Kotlin)
        .expect("generate FixedArray Kotlin")
        .write_to_dir(&dir)
        .expect("write FixedArray Kotlin");

    let host_cxx_inc = workspace_root().join("packages/core/host-cxx/include");
    let mut staticlib_path: Option<PathBuf> = None;
    let mut real_jni_dylib: Option<PathBuf> = None;

    if common::require_tool("c++") {
        let rustc = Rustc::locate();
        let rlib = rustc.build_hybrid_spec_lib(&dir, "direct_services", DIRECT_SERVICES_SPEC);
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
        staticlib_path = Some(staticlib.clone());

        // Compile a REAL JNI shared library against the JDK's `jni.h` when available!
        if let Some((jdk_inc, jdk_plat_inc)) = find_jdk_include_dirs() {
            let dylib_name = format!(
                "{}nv_direct_jni_live.{}",
                std::env::consts::DLL_PREFIX,
                std::env::consts::DLL_EXTENSION
            );
            let dylib = dir.join(dylib_name);
            let test_jni_cpp = dir.join("test_jni_helper.cpp");
            std::fs::write(
                &test_jni_cpp,
                "#include <jni.h>\n\
                 #include \"DirectServicesHybridAbi.generated.h\"\n\
                 extern \"C\" JNIEXPORT jint JNICALL Java_io_github_nativeview_hybrid_DirectKotlinMainKt_nativeCallDialogPickFolder(\n\
                     JNIEnv*, jclass, jlong ops_ptr) {\n\
                   const auto* ops = reinterpret_cast<const NvModFileDialogHostOps*>(static_cast<uintptr_t>(ops_ptr));\n\
                   int32_t got_status = 9999;\n\
                   auto done = [](void* ctx, uint64_t, int32_t st, const uint8_t*, size_t) noexcept {\n\
                     *static_cast<int32_t*>(ctx) = st;\n\
                   };\n\
                   const int32_t start_rc = ops->pick_folder(\n\
                       ops->host_ctx, NvSurfaceToken{1u, 1u}, 77u, 0u, nullptr, 0u, +done, &got_status);\n\
                   return start_rc == 0 ? got_status : start_rc;\n\
                 }\n",
            )
            .unwrap();
            let mut cmd = Command::new("c++");
            cmd.args(["-std=c++20", "-Wall", "-Wextra", "-Werror", "-fPIC"]);
            if cfg!(target_os = "macos") {
                cmd.arg("-dynamiclib");
            } else {
                cmd.arg("-shared");
            }
            cmd.arg(format!("-I{}", jdk_inc.display()))
                .arg(format!("-I{}", jdk_plat_inc.display()))
                .arg(format!("-I{}", dir.display()))
                .arg(format!("-I{}", host_cxx_inc.display()))
                .arg(dir.join("DirectServicesHybridJni.generated.cpp"))
                .arg(&test_jni_cpp)
                .arg(&staticlib)
                .arg("-o")
                .arg(&dylib);
            if cfg!(target_os = "linux") {
                cmd.args(["-lpthread", "-ldl", "-lm"]);
            }
            let out = cmd.output().expect("compile real JNI shared library");
            assert!(
                out.status.success(),
                "real JDK JNI shared library compile failed:\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            real_jni_dylib = Some(dylib);
        }
    }

    // 1. Compile & run generated Kotlin with `kotlinc -Werror` on the JVM (including live System.load!).
    if common::require_tool("kotlinc") && common::require_tool("javac") && common::require_tool("java") {
        let host_classes = dir.join("host-java");
        let host_sources = walk_ext(&workspace_root().join("packages/core/host-java/src/main/java"), "java");
        let jc = Command::new("javac")
            .args(["--release", "11", "-Xlint:all", "-Werror", "-d"])
            .arg(&host_classes)
            .args(&host_sources)
            .output()
            .expect("run javac");
        assert!(jc.status.success(), "javac host-java failed:\n{}", String::from_utf8_lossy(&jc.stderr));

        let sep = if cfg!(windows) { ";" } else { ":" };
        let coro_jar = common::find_kotlinx_coroutines_jar()
            .expect("kotlinx-coroutines-core-jvm jar required for kotlinc direct_runtime test");
        let kt_cp = format!("{}{sep}{}", host_classes.display(), coro_jar.display());

        let main_kt = dir.join("DirectKotlinMain.kt");
        std::fs::write(&main_kt, KOTLIN_DIRECT_MAIN_KT).unwrap();
        let jar = dir.join("direct-kotlin.jar");
        let kc = Command::new("kotlinc")
            .args(["-Werror", "-jvm-target", "11", "-cp", &kt_cp])
            .arg(dir.join("DirectServicesHybridSpec.generated.kt"))
            .arg(dir.join("FixedKotlinHybridSpec.generated.kt"))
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

        let cp = format!("{}{sep}{kt_cp}", jar.display());
        let mut java_cmd = Command::new("java");
        java_cmd.args(["-Xcheck:jni", "-cp", &cp, "io.github.nativeview.hybrid.DirectKotlinMainKt"]);
        if let Some(ref dylib) = real_jni_dylib {
            java_cmd.arg(dylib);
        }
        let jr = java_cmd.output().expect("run java");
        let stdout = String::from_utf8_lossy(&jr.stdout);
        assert!(
            jr.status.success() && stdout.contains("DIRECT_KOTLIN_JVM_OK"),
            "JVM direct Kotlin run failed:\nstdout:\n{stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&jr.stderr)
        );
        if real_jni_dylib.is_some() {
            assert!(
                stdout.contains("DIRECT_KOTLIN_REAL_JNI_OK"),
                "expected real JVM System.load JNI run to succeed:\n{stdout}"
            );
        }
    }

    // 2. Compile & run C++20 JNI glue against strict CheckJNI `fake_jni.h` + live Rust staticlib with ASan/UBSan.
    if let Some(staticlib) = staticlib_path {
        let fake_dir = dir.join("fake_jni_inc");
        std::fs::create_dir_all(&fake_dir).unwrap();
        std::fs::write(fake_dir.join("jni.h"), FAKE_JNI_H).unwrap();

        let harness = dir.join("jni_direct_harness.cpp");
        std::fs::write(&harness, JNI_DIRECT_HARNESS_CPP).unwrap();
        let exe = dir.join("direct_jni_e2e");
        let mut cmd = Command::new("c++");
        cmd.args([
            "-std=c++20",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-fsanitize=address,undefined",
        ])
        .arg(format!("-I{}", fake_dir.display()))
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
