//! Real Dart (`dart analyze --fatal-infos` + live Dart VM <-> Rust `cdylib`) E2E verification
//! against the FULL canonical `direct_services.nve.rs` fixture:
//! - `DirectMathDirectClient`: sync primitives, POD structs, `Option<String>` + `Result<_, String>`,
//!   hoisted isolate-local `DirectBytesSink`, AND real background-thread (`std::thread::spawn`)
//!   `async fn compute_async` + `computeAsyncCancel` via `DirectAsyncBridge` (zero UAF!)
//! - `DirectCounterDirectClient`: stateful counter + `Option<ThemeSnapshot>` (`uint8_t isSome`)
//! - Dart `impl = "host"` (`SystemThemeHostRegistration`, `ClipboardHostRegistration`,
//!   `FileDialogHostRegistration`) invoked live from Rust `Direct*Client`!
//! - Cross-language `Option<String>` event parity (`ClipboardOnTextChangedEvent`: `[0]`, `[1]`,
//!   `[1, raw...]`) + high-bit `u64` `WireReader.readU64()` + lone UTF-16 surrogate rejection!

mod common;

use std::path::PathBuf;

use common::rustc::Rustc;
use nve_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const DIRECT_SERVICES_SPEC: &str = include_str!("fixtures/direct_services.nve.rs");

const RUST_CDYLIB_SRC: &str = r#"
use core::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};

use direct_services::{
    ClipboardBackend, ColorScheme, DirectClipboardClient, DirectCounterHybrid, DirectMathHybrid,
    DirectSystemThemeClient, NveModClipboardHostOps, NveModSystemThemeHostOps, SystemThemeBackend,
    ThemeSnapshot, decode_clipboard_on_text_changed, decode_system_theme_on_theme_changed,
};
use nve_abi::{
    HostServiceId, NveModStatus, SurfaceId, SurfaceToken, NVE_DIRECT_EVENT_FLAG_RETAINED,
};

static LAST_CANCELLED: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn nve_test_last_cancelled() -> u64 {
    LAST_CANCELLED.load(Ordering::SeqCst)
}

struct MathImpl;
impl DirectMathHybrid for MathImpl {
    fn add(a: i64, b: i64) -> i64 {
        a + b
    }
    fn format_label(prefix: &str, value: i32) -> String {
        format!("{prefix}:{value}")
    }
    fn xor_bytes(data: &[u8], key: u8) -> Vec<u8> {
        data.iter().map(|b| b ^ key).collect()
    }
    fn checked_div(a: i64, b: i64) -> Result<i64, NveModStatus> {
        if b == 0 {
            Err(NveModStatus::InvalidArg)
        } else {
            Ok(a / b)
        }
    }
    fn parse_non_empty(raw: Option<String>) -> Result<Option<String>, String> {
        match raw {
            None => Ok(None),
            Some(s) if s == "bad" => Err("bad input".to_owned()),
            Some(s) => Ok(Some(s)),
        }
    }
    fn echo_theme(snapshot: ThemeSnapshot) -> ThemeSnapshot {
        snapshot
    }
    fn compute_async(
        request_id: u64,
        seed: u64,
        done: impl FnOnce(Result<String, NveModStatus>) + Send + 'static,
    ) {
        if seed == 0 {
            done(Err(NveModStatus::InvalidArg));
            return;
        }
        // Complete on a REAL background OS thread to prove Dart's DirectAsyncBridge copies
        // borrowed Rust bytes synchronously before Rust drops the String (zero UAF!).
        std::thread::spawn(move || {
            let owned = format!("bg:seed={seed}#{request_id}");
            done(Ok(owned));
        });
    }
    fn compute_async_cancel(request_id: u64) {
        LAST_CANCELLED.store(request_id, Ordering::SeqCst);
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
        Self {
            count: AtomicI32::new(0),
            tag: Mutex::new(None),
            theme: Mutex::new(None),
        }
    }
}
impl DirectCounterHybrid for CounterImpl {
    fn increment(&mut self, delta: i32) -> i32 {
        self.count.fetch_add(delta, Ordering::SeqCst) + delta
    }
    fn get_optional_tag(&mut self) -> Result<Option<String>, NveModStatus> {
        Ok(self.tag.lock().unwrap().clone())
    }
    fn set_tag(&mut self, tag: Option<String>) -> Result<(), NveModStatus> {
        *self.tag.lock().unwrap() = tag;
        Ok(())
    }
    fn set_theme(&mut self, theme: Option<ThemeSnapshot>) -> Option<ThemeSnapshot> {
        let mut g = self.theme.lock().unwrap();
        let prev = *g;
        *g = theme;
        prev
    }
}
direct_services::export_direct_counter_direct!(CounterImpl);

/// Exercises Dart `impl = "host"` (`SystemTheme` + `Clipboard`) synchronously on the Dart isolate!
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_test_call_dart_hosts(
    theme_ops: *const NveModSystemThemeHostOps,
    clip_ops: *const NveModClipboardHostOps,
) -> i32 {
    let surface = SurfaceToken::new(SurfaceId::new(1, 1), 1);
    let Some(theme) = (unsafe { DirectSystemThemeClient::from_static_ops(theme_ops, surface) }) else {
        return -101;
    };
    let Some(clip) = (unsafe { DirectClipboardClient::from_static_ops(clip_ops, surface) }) else {
        return -102;
    };
    let Ok(snap) = theme.current() else { return -103 };
    if snap.scheme != ColorScheme::Dark || snap.accent_rgba != 0x1122_3344 {
        return -104;
    }
    if theme.set_preferred_scheme(ColorScheme::Light).is_err() {
        return -105;
    }
    let Ok(snap2) = theme.current() else { return -106 };
    if snap2.scheme != ColorScheme::Light {
        return -107;
    }
    if clip.read_text().ok() != Some(None) {
        return -108;
    }
    if clip.write_text("from-rust-🚀").is_err() {
        return -109;
    }
    if clip.read_text().ok() != Some(Some("from-rust-🚀".to_owned())) {
        return -110;
    }
    if clip.write_text("").is_err() {
        return -111;
    }
    if clip.read_text().ok() != Some(Some(String::new())) {
        return -112;
    }
    if clip.clear().is_err() {
        return -113;
    }
    if clip.read_text().ok() != Some(None) {
        return -114;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_test_verify_event_sink(
    _ctx: *mut c_void,
    _target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let bytes = if len == 0 {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(ptr, len) }
    };
    if service_id == direct_services::NVE_MOD_SYSTEM_THEME_SERVICE_ID
        && event_id == direct_services::NVE_MOD_SYSTEM_THEME_EVENT_ON_THEME_CHANGED
    {
        if (flags & NVE_DIRECT_EVENT_FLAG_RETAINED) == 0 {
            return -201;
        }
        return match decode_system_theme_on_theme_changed(bytes) {
            Ok(ev) if ev.snapshot.accent_rgba == 0x1122_3344 => 0,
            _ => -202,
        };
    }
    if service_id == direct_services::NVE_MOD_CLIPBOARD_SERVICE_ID
        && event_id == direct_services::NVE_MOD_CLIPBOARD_EVENT_ON_TEXT_CHANGED
    {
        return match decode_clipboard_on_text_changed(bytes) {
            Ok(ev) => match ev.text.as_deref() {
                None => 10,
                Some("") => 11,
                Some("hello-opt") => 12,
                _ => -204,
            },
            Err(_) => -205,
        };
    }
    -200
}
"#;

const DART_E2E_DRIVER: &str = r#"
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nve_direct_dart_e2e/direct_services_hybrid.generated.dart';
import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';

void expect(bool cond, String msg) {
  if (!cond) {
    throw StateError('assertion failed: $msg');
  }
}

final class _DartThemeHost extends HybridSystemThemeHost {
  ThemeSnapshot _snap = const ThemeSnapshot(
    scheme: ColorScheme.dark,
    highContrast: true,
    motion: MotionPreference.reduced,
    pad: 0,
    accentRgba: 0x11223344,
    fontScale: 1.5,
  );

  @override
  ThemeSnapshot current() => _snap;

  @override
  void setPreferredScheme(ColorScheme scheme) {
    _snap = ThemeSnapshot(
      scheme: scheme,
      highContrast: _snap.highContrast,
      motion: _snap.motion,
      pad: _snap.pad,
      accentRgba: _snap.accentRgba,
      fontScale: _snap.fontScale,
    );
  }
}

final class _DartClipboardHost extends HybridClipboardHost {
  String? _text;
  final Map<String, Uint8List> _blobs = <String, Uint8List>{};

  @override
  String? readText() => _text;

  @override
  void writeText(String text) => _text = text;

  @override
  Uint8List? readBytes(String mime) => _blobs[mime];

  @override
  void writeBytes(String mime, Uint8List data) => _blobs[mime] = Uint8List.fromList(data);

  @override
  void clear() {
    _text = null;
    _blobs.clear();
  }
}

typedef _LastCancelledNative = ffi.Uint64 Function();
typedef _LastCancelledDart = int Function();
typedef _CallHostsNative = ffi.Int32 Function(
  ffi.Pointer<NveModSystemThemeHostOps>,
  ffi.Pointer<NveModClipboardHostOps>,
);
typedef _CallHostsDart = int Function(
  ffi.Pointer<NveModSystemThemeHostOps>,
  ffi.Pointer<NveModClipboardHostOps>,
);

Future<void> main(List<String> args) async {
  final lib = ffi.DynamicLibrary.open(args[0]);
  final lastCancelled = lib.lookupFunction<_LastCancelledNative, _LastCancelledDart>('nve_test_last_cancelled');
  final callHosts = lib.lookupFunction<_CallHostsNative, _CallHostsDart>('nve_test_call_dart_hosts');
  final eventSinkFn = lib.lookup<ffi.NativeFunction<NveDirectEventSinkNative>>('nve_test_verify_event_sink');

  // 1. DirectMath sync + REAL background-thread async fn!
  final math = DirectMathDirectClient.resolve(lib);
  expect(math.add(17, 25) == 42, 'add');
  expect(math.formatLabel('v', -9) == 'v:-9', 'formatLabel');
  expect(math.formatLabel('\uFEFFbom', 2) == '\uFEFFbom:2', 'BOM preserved');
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
    motion: MotionPreference.reduced,
    pad: 0,
    accentRgba: 0x11223344,
    fontScale: 1.5,
  );
  final echoed = math.echoTheme(snap);
  expect(echoed.scheme == ColorScheme.dark && echoed.highContrast && echoed.accentRgba == 0x11223344, 'echoTheme');

  // Background-thread async fn round-trip + error + cancel.
  final asyncRes1 = await math.computeAsync(99);
  expect(asyncRes1 == 'bg:seed=99#1', 'computeAsync #1: $asyncRes1');
  final asyncRes2 = await math.computeAsync(12345);
  expect(asyncRes2 == 'bg:seed=12345#2', 'computeAsync #2: $asyncRes2');
  var asyncErr = false;
  try {
    await math.computeAsync(0);
  } on DirectException catch (e) {
    asyncErr = e.statusCode == ModStatus.invalidArg.code;
  }
  expect(asyncErr, 'computeAsync error');
  math.computeAsyncCancel(88);
  expect(lastCancelled() == 88, 'computeAsyncCancel');

  // 2. WireCodec high-bit u64 round-trip & lone-surrogate rejection.
  final u64W = WireWriter();
  u64W.putU64(-1); // 0xFFFFFFFFFFFFFFFF
  u64W.putU64(-9223372036854775808); // 0x8000000000000000 (1 << 63)
  final u64R = WireReader(u64W.toBytes());
  expect(u64R.readU64() == -1, 'readU64 0xFFFFFFFFFFFFFFFF must wrap signed, not clamp');
  expect(u64R.readU64() == -9223372036854775808, 'readU64 1<<63 must wrap signed');
  u64R.requireEnd();

  var surrogateCaught = false;
  try {
    WireWriter().putStr('\uD800');
  } on WireCodecException {
    surrogateCaught = true;
  }
  expect(surrogateCaught, 'WireWriter.putStr must reject lone UTF-16 surrogates');

  // 3. DirectCounter including Option<ThemeSnapshot> (uint8_t isSome).
  final counter = DirectCounterDirectClient.resolve(lib);
  expect(counter.increment(5) == 5, 'inc 5');
  expect(counter.increment(-2) == 3, 'inc -2');
  expect(counter.getOptionalTag() == null, 'tag initially null');
  counter.setTag('');
  expect(counter.getOptionalTag() == '', 'tag empty string');
  counter.setTag('alpha');
  expect(counter.getOptionalTag() == 'alpha', 'tag alpha');
  counter.setTag(null);
  expect(counter.getOptionalTag() == null, 'tag cleared');
  expect(counter.setTheme(snap) == null, 'setTheme first returns null');
  final prev = counter.setTheme(null);
  expect(prev != null && prev.accentRgba == 0x11223344, 'setTheme returns previous POD');
  counter.dispose();
  counter.dispose();

  // 4. Dart impl = "host" invoked live from Rust Direct*Client!
  final themeReg = SystemThemeHostRegistration(_DartThemeHost());
  final clipReg = ClipboardHostRegistration(_DartClipboardHost());
  try {
    final hostRc = callHosts(themeReg.opsPointer, clipReg.opsPointer);
    expect(hostRc == 0, 'Rust -> Dart host roundtrip failed with rc=$hostRc');
  } finally {
    themeReg.close();
    themeReg.close();
    clipReg.close();
    clipReg.close();
  }

  // 5. Cross-language typed #[event] emission (including Option<String> [0]/[1]/[1, raw...]) decoded by Rust!
  final sink = ffi.Struct.create<NveDirectEventSink>()
    ..sinkCtx = ffi.nullptr
    ..emitFn = eventSinkFn;
  final target = ffi.Struct.create<NveSurfaceToken>()
    ..surfaceId = 1
    ..reloadGen = 1;
  expect(emitSystemThemeOnThemeChanged(sink, target, const SystemThemeOnThemeChangedEvent(snapshot: snap)) == 0, 'emit ThemeSnapshot');
  expect(emitClipboardOnTextChanged(sink, target, const ClipboardOnTextChangedEvent(text: null)) == 10, 'emit OptRawStr None');
  expect(emitClipboardOnTextChanged(sink, target, const ClipboardOnTextChangedEvent(text: '')) == 11, 'emit OptRawStr Some("")');
  expect(emitClipboardOnTextChanged(sink, target, const ClipboardOnTextChangedEvent(text: 'hello-opt')) == 12, 'emit OptRawStr Some("hello-opt")');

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
fn dart_direct_full_spec_passes_strict_analyze_and_runs_bidirectional_e2e() {
    if !common::require_tool("dart") {
        return;
    }
    let dir = temp_test_dir("e2e");
    let lib_dir = dir.join("lib");
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&lib_dir).unwrap();
    std::fs::create_dir_all(&bin_dir).unwrap();
    common::dart::setup_offline_dart_pkg(&dir, "nve_direct_dart_e2e");

    let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("parse direct_services");
    let dart_out = generate_hybrid_target(&spec, HybridTarget::Dart).expect("generate Dart");
    let dart_src = &dart_out.files[0].content;
    assert!(!dart_src.contains("NveHybridDirectMathVTable"));
    assert!(!dart_src.contains("freeBytes"));
    assert!(dart_src.contains("DirectMathDirectClient"));
    assert!(dart_src.contains("DirectAsyncBridge"));
    assert!(dart_src.contains("SystemThemeHostRegistration"));
    dart_out.write_to_dir(&lib_dir).expect("write Dart");

    let driver = bin_dir.join("main.dart");
    std::fs::write(&driver, DART_E2E_DRIVER).unwrap();
    common::dart::analyze(&dir);

    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
    rust_out.write_to_dir(&dir).expect("write Rust");
    let rustc = Rustc::locate();
    let gen_rs = dir.join(&rust_out.files[0].relative_path);
    let rlib = rustc.build_lib(&dir, "direct_services", &gen_rs);
    let cdylib_src = dir.join("provider.rs");
    std::fs::write(&cdylib_src, RUST_CDYLIB_SRC).unwrap();
    let cdylib = dir.join(format!(
        "{}direct_services_dart_provider.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    ));
    rustc.build(
        &dir,
        &["--crate-type=cdylib"],
        &[("direct_services", rlib.as_path())],
        &cdylib_src,
        &cdylib,
    );

    let stdout = common::dart::run(&dir, &driver, &[&cdylib]);
    assert!(stdout.contains("DIRECT_DART_E2E_OK"), "unexpected stdout:\n{stdout}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dart_direct_opt_bool_and_host_cancel_surrogate_edge_cases() {
    if !common::require_tool("dart") {
        return;
    }
    const EDGE_SPEC: &str = r#"
#![nve_hybrid_namespace(name = "dart_edge")]

#[nve_hybrid_module(name = "BoolClient", binding = "direct", impl = "rust", stateless = true)]
pub trait BoolClientSpec {
    fn echo_opt_bool(v: Option<bool>) -> Option<bool>;
    fn fallible_opt_bool(v: Option<bool>) -> Result<Option<bool>, NveModStatus>;
}

#[nve_hybrid_module(name = "EdgeHost", binding = "direct", impl = "host")]
pub trait EdgeHostSpec {
    fn echo_opt_bool(v: Option<bool>) -> Result<Option<bool>, String>;
    fn fail_sync_str() -> Result<String, String>;
    async fn run_async_str(tag: String) -> Result<String, String>;
}
"#;
    const EDGE_RUST_SRC: &str = r#"
use core::ffi::c_void;
use std::sync::Mutex;

use dart_edge::{
    BoolClientHybrid, DirectEdgeHostClient, EdgeHostBackend, NveHybridOptBool,
    NveModEdgeHostHostOps,
};
use nve_abi::{NveModStatus, SurfaceId, SurfaceToken};

struct BoolImpl;
impl BoolClientHybrid for BoolImpl {
    fn echo_opt_bool(v: Option<bool>) -> Option<bool> { v }
    fn fallible_opt_bool(v: Option<bool>) -> Result<Option<bool>, NveModStatus> { Ok(v) }
}
dart_edge::export_bool_client_direct!(BoolImpl);

/// Hostile symbol that returns non-canonical `value = 2` inside `NveHybridOptBool`.
#[unsafe(no_mangle)]
pub extern "C" fn nve_mod_bool_client_hostile_opt_bool() -> NveHybridOptBool {
    NveHybridOptBool { is_some: 1, value: 2 }
}

/// Calls sync `EdgeHost` methods (valid `Option<bool>`, hostile `Option<bool>` byte 2, and
/// lone-surrogate sync `DirectException`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_test_dart_edge_sync(ops: *const NveModEdgeHostHostOps) -> i32 {
    let surface = SurfaceToken::new(SurfaceId::new(1, 1), 1);
    let Some(client) = (unsafe { DirectEdgeHostClient::from_static_ops(ops, surface) }) else {
        return -101;
    };
    if client.echo_opt_bool(None).ok() != Some(None) { return -102; }
    if client.echo_opt_bool(Some(false)).ok() != Some(Some(false)) { return -103; }
    if client.echo_opt_bool(Some(true)).ok() != Some(Some(true)) { return -104; }

    // Hostile non-canonical bool byte `2` inside `NveHybridOptBool` -> Dart host returns InvalidArg.
    let raw = unsafe { &*ops };
    let echo_fn = raw.echo_opt_bool.unwrap();
    let mut out_b: u8 = 0;
    let bad_rc = unsafe {
        echo_fn(
            raw.host_ctx,
            surface,
            NveHybridOptBool { is_some: 1, value: 2 },
            &mut out_b,
            None,
            core::ptr::null_mut(),
        )
    };
    if bad_rc != NveModStatus::InvalidArg.as_i32() {
        return -105;
    }

    // Sync `Result<String, String>` throwing DirectException with lone UTF-16 surrogate must not abort.
    if client.fail_sync_str().is_ok() {
        return -106;
    }
    0
}

static ASYNC_STATUS: Mutex<Option<i32>> = Mutex::new(None);

unsafe extern "C" fn capture_async_done(
    _ctx: *mut c_void,
    _req: u64,
    status: i32,
    _ptr: *const u8,
    _len: usize,
) {
    *ASYNC_STATUS.lock().unwrap() = Some(status);
}

/// Starts async `run_async_str("surrogate")` on the Dart isolate (the Future resolves asynchronously
/// on the Dart event loop) AND invokes `ops.cancel` from a background Rust OS thread!
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_test_dart_edge_start_async_and_bg_cancel(
    ops: *const NveModEdgeHostHostOps,
    cancel_req_id: u64,
) -> i32 {
    *ASYNC_STATUS.lock().unwrap() = None;
    let raw = unsafe { &*ops };
    let surface = SurfaceToken::new(SurfaceId::new(1, 1), 1);
    let run_fn = raw.run_async_str.unwrap();
    let tag = b"surrogate";
    let start_rc = unsafe {
        run_fn(
            raw.host_ctx,
            surface,
            42,
            tag.as_ptr(),
            tag.len(),
            Some(capture_async_done),
            core::ptr::null_mut(),
        )
    };
    if start_rc != 0 {
        return -201;
    }
    // Invoke `ops.cancel` from a REAL background OS thread to verify `NativeCallable.listener`!
    let cancel_fn = raw.cancel.unwrap();
    let ctx_addr = raw.host_ctx as usize;
    let j = std::thread::spawn(move || {
        unsafe { cancel_fn(ctx_addr as *mut c_void, surface, cancel_req_id) };
    });
    if j.join().is_err() {
        return -202;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn nve_test_dart_edge_poll_async_status() -> i32 {
    ASYNC_STATUS.lock().unwrap().unwrap_or(9999)
}
"#;
    const EDGE_DART_DRIVER: &str = r#"
import 'dart:async';
import 'dart:ffi' as ffi;

import 'package:nve_direct_dart_edge/dart_edge_hybrid.generated.dart';
import 'package:nve_host/nve_host.dart';

void expect(bool cond, String msg) {
  if (!cond) throw StateError('assertion failed: $msg');
}

final class _DartEdgeHost extends HybridEdgeHostHost {
  final Completer<int> cancelReceived = Completer<int>();
  int lastRequestId = 0;

  @override
  bool? echoOptBool(bool? v) => v;

  @override
  String failSyncStr() {
    throw const DirectException(-1, 'bad \uD800 surrogate');
  }

  @override
  Future<String> runAsyncStr(String tag, {int requestId = 0}) {
    lastRequestId = requestId;
    return Future<String>.delayed(
      const Duration(milliseconds: 5),
      () => throw const DirectException(-1, 'async \uD800 surrogate'),
    );
  }

  @override
  void cancel(int requestId) {
    if (!cancelReceived.isCompleted) {
      cancelReceived.complete(requestId);
    }
  }
}

typedef _EdgeSyncNative = ffi.Int32 Function(ffi.Pointer<NveModEdgeHostHostOps>);
typedef _EdgeSyncDart = int Function(ffi.Pointer<NveModEdgeHostHostOps>);
typedef _EdgeStartAsyncNative = ffi.Int32 Function(ffi.Pointer<NveModEdgeHostHostOps>, ffi.Uint64);
typedef _EdgeStartAsyncDart = int Function(ffi.Pointer<NveModEdgeHostHostOps>, int);
typedef _PollStatusNative = ffi.Int32 Function();
typedef _PollStatusDart = int Function();

Future<void> main(List<String> args) async {
  final lib = ffi.DynamicLibrary.open(args[0]);
  final callSync = lib.lookupFunction<_EdgeSyncNative, _EdgeSyncDart>('nve_test_dart_edge_sync');
  final startAsync = lib.lookupFunction<_EdgeStartAsyncNative, _EdgeStartAsyncDart>(
    'nve_test_dart_edge_start_async_and_bg_cancel',
  );
  final pollStatus = lib.lookupFunction<_PollStatusNative, _PollStatusDart>(
    'nve_test_dart_edge_poll_async_status',
  );

  // P0-3: Option<bool> client roundtrip (null, false, true) + hostile decodeBoolAbi(2) rejection.
  final client = BoolClientDirectClient.resolve(lib);
  expect(client.echoOptBool(null) == null, 'echoOptBool(null)');
  expect(client.echoOptBool(false) == false, 'echoOptBool(false)');
  expect(client.echoOptBool(true) == true, 'echoOptBool(true)');
  expect(client.fallibleOptBool(null) == null, 'fallibleOptBool(null)');
  expect(client.fallibleOptBool(false) == false, 'fallibleOptBool(false)');
  expect(client.fallibleOptBool(true) == true, 'fallibleOptBool(true)');

  var badBoolCaught = false;
  try {
    decodeBoolAbi(2);
  } on DirectException catch (e) {
    badBoolCaught = e.statusCode == ModStatus.codec.code;
  }
  expect(badBoolCaught, 'decodeBoolAbi(2) throws codec');

  // P0-3 + P1-3: Dart host Option<bool>, sync surrogate error, async surrogate error, AND bg-thread cancel!
  final hostImpl = _DartEdgeHost();
  final reg = EdgeHostHostRegistration(hostImpl);
  try {
    final syncRc = callSync(reg.opsPointer);
    expect(syncRc == 0, 'nve_test_dart_edge_sync failed: $syncRc');

    final asyncStartRc = startAsync(reg.opsPointer, 777);
    expect(asyncStartRc == 0, 'startAsync failed: $asyncStartRc');
    expect(hostImpl.lastRequestId == 42, 'expected requestId 42, got ${hostImpl.lastRequestId}');

    // Wait for background-thread cancel delivered via NativeCallable.listener!
    final gotCancel = await hostImpl.cancelReceived.future.timeout(const Duration(seconds: 5));
    expect(gotCancel == 777, 'expected cancel 777, got $gotCancel');

    // Wait for async Future error with lone surrogate to invoke Rust on_done cleanly (no hang!).
    var st = 9999;
    for (var i = 0; i < 200; i++) {
      st = pollStatus();
      if (st != 9999) break;
      await Future<void>.delayed(const Duration(milliseconds: 5));
    }
    expect(st == -1, 'expected async error status -1 despite lone surrogate, got $st');
  } finally {
    reg.close();
    expect(reg.isClosed, 'expected reg.isClosed after close');
  }

  print('DIRECT_DART_EDGE_OK');
}
"#;

    let dir = temp_test_dir("edge");
    let lib_dir = dir.join("lib");
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&lib_dir).unwrap();
    std::fs::create_dir_all(&bin_dir).unwrap();
    common::dart::setup_offline_dart_pkg(&dir, "nve_direct_dart_edge");

    let spec = parse_hybrid_rust_spec(EDGE_SPEC).expect("parse dart_edge");
    let dart_out = generate_hybrid_target(&spec, HybridTarget::Dart).expect("generate Dart");
    dart_out.write_to_dir(&lib_dir).expect("write Dart");
    let driver = bin_dir.join("main.dart");
    std::fs::write(&driver, EDGE_DART_DRIVER).unwrap();
    common::dart::analyze(&dir);

    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
    rust_out.write_to_dir(&dir).expect("write Rust");
    let rustc = Rustc::locate();
    let gen_rs = dir.join(&rust_out.files[0].relative_path);
    let rlib = rustc.build_lib(&dir, "dart_edge", &gen_rs);
    let cdylib_src = dir.join("provider.rs");
    std::fs::write(&cdylib_src, EDGE_RUST_SRC).unwrap();
    let cdylib = dir.join(format!(
        "{}dart_edge_provider.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    ));
    rustc.build(
        &dir,
        &["--crate-type=cdylib"],
        &[("dart_edge", rlib.as_path())],
        &cdylib_src,
        &cdylib,
    );
    let stdout = common::dart::run(&dir, &driver, &[&cdylib]);
    assert!(stdout.contains("DIRECT_DART_EDGE_OK"), "unexpected stdout:\n{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}
