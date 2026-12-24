//! Real Swift 6 (`-swift-version 6 -strict-concurrency=complete -O -sanitize=address`)
//! bidirectional compile-and-run tests for Direct-First Hybrid FFI (`direct_services.rs`):
//! - Swift 6 -> Rust (`DirectMathDirectClient` stateless, `DirectCounterDirectClient` stateful)
//! - Rust -> Swift 6 (`SystemThemeHostRegistration`, `ClipboardHostRegistration`,
//!   `FileDialogHostRegistration` with `Unmanaged` lifetime, `DispatchQueue.global()` async,
//!   `cancel`, non-canonical `SurfaceToken` canonicalization, and `emitOnThemeChanged`/`emitOnChanged`).

use crate::common;

use std::path::PathBuf;
use std::process::Command;

use crate::common::rustc::Rustc;
use crate::common::swift::{SWIFT_STRICT, build_host_swift, typecheck_generated};
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const DIRECT_SERVICES_SPEC: &str = include_str!("../../../fixtures/direct_services.rs");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_direct_swift_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

const RUST_PROVIDER_SRC: &str = r#"
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicI32, Ordering};

use direct_services::{
    ColorScheme, DialogError, DirectClipboardClient, DirectCounterHybrid,
    DirectFileDialogClient, DirectMathHybrid, DirectSystemThemeClient,
    FileFilter, FilePickerOptions, MotionPreference, NvModClipboardHostOps,
    NvModFileDialogHostOps, NvModSystemThemeHostOps, PickedFile,
    ThemeSnapshot, decode_clipboard_on_changed, decode_system_theme_on_theme_changed,
};
use nativeview_abi::{
    HostServiceId, NvDirectEventSink, NvModStatus, SurfaceId, SurfaceToken,
    NV_DIRECT_EVENT_FLAG_RETAINED,
};

struct MathImpl;
impl DirectMathHybrid for MathImpl {
    fn add(a: i64, b: i64) -> i64 { a + b }
    fn format_label(prefix: &str, value: i32) -> String { format!("{prefix}:{value}") }
    fn xor_bytes(data: &[u8], key: u8) -> Vec<u8> { data.iter().map(|b| b ^ key).collect() }
    fn checked_div(a: i64, b: i64) -> Result<i64, NvModStatus> {
        if b == 0 { Err(NvModStatus::InvalidArg) } else { Ok(a / b) }
    }
    fn parse_non_empty(raw: Option<String>) -> Result<Option<String>, String> {
        match raw {
            None => Ok(None),
            Some(s) if s == "bad" => Err("bad input".to_owned()),
            Some(s) => Ok(Some(s)),
        }
    }
    fn echo_theme(snapshot: ThemeSnapshot) -> ThemeSnapshot { snapshot }
    fn compute_async(
        _request_id: u64,
        seed: u64,
        done: impl FnOnce(Result<String, NvModStatus>) + Send + 'static,
    ) {
        if seed == 999_001 {
            let _keep = done;
            panic!("swift panic before done");
        }
        if seed == 999_002 {
            done(Ok("swift-before-panic".to_owned()));
            panic!("swift panic after done");
        }
        std::thread::spawn(move || { done(Ok(format!("seed={seed}"))); });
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
    fn increment(&mut self, delta: i32) -> i32 {
        self.count.fetch_add(delta, Ordering::SeqCst) + delta
    }
    fn get_optional_tag(&mut self) -> Result<Option<String>, NvModStatus> {
        Ok(self.tag.lock().unwrap().clone())
    }
    fn set_tag(&mut self, tag: Option<String>) -> Result<(), NvModStatus> {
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

#[derive(Default)]
struct EventCapture {
    theme_events: Vec<(SurfaceToken, ThemeSnapshot, bool)>,
    clip_events: Vec<(SurfaceToken, u64)>,
    clip_text_events: Vec<Option<String>>,
}

unsafe extern "C" fn capture_event_sink(
    ctx: *mut c_void,
    target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let cap = unsafe { &mut *ctx.cast::<Mutex<EventCapture>>() };
    let bytes = if len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(ptr, len) } };
    let mut g = cap.lock().unwrap();
    if service_id == direct_services::NV_MOD_SYSTEM_THEME_SERVICE_ID
        && event_id == direct_services::NV_MOD_SYSTEM_THEME_EVENT_ON_THEME_CHANGED
    {
        if let Ok(ev) = decode_system_theme_on_theme_changed(bytes) {
            g.theme_events.push((target, ev.snapshot, (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0));
            return 0;
        }
        return NvModStatus::Codec.as_i32();
    }
    if service_id == direct_services::NV_MOD_CLIPBOARD_SERVICE_ID
        && event_id == direct_services::NV_MOD_CLIPBOARD_EVENT_ON_CHANGED
    {
        if let Ok(ev) = decode_clipboard_on_changed(bytes) {
            g.clip_events.push((target, ev.sequence));
            return 0;
        }
        return NvModStatus::Codec.as_i32();
    }
    if service_id == direct_services::NV_MOD_CLIPBOARD_SERVICE_ID
        && event_id == direct_services::NV_MOD_CLIPBOARD_EVENT_ON_TEXT_CHANGED
    {
        if let Ok(ev) = direct_services::decode_clipboard_on_text_changed(bytes) {
            g.clip_text_events.push(ev.text);
            return 0;
        }
        return NvModStatus::Codec.as_i32();
    }
    NvModStatus::Unsupported.as_i32()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_test_rust_calls_swift_hosts(
    theme_ops: *const NvModSystemThemeHostOps,
    clip_ops: *const NvModClipboardHostOps,
    dialog_ops: *const NvModFileDialogHostOps,
    push_events_cb: extern "C" fn(NvDirectEventSink),
) -> i32 {
    let surface = SurfaceToken::new(SurfaceId::new(4, 1), 3);
    let theme = unsafe { DirectSystemThemeClient::from_static_ops(theme_ops, surface) }
        .expect("theme client");
    let snap = theme.current().expect("current");
    assert_eq!(snap.scheme, ColorScheme::Dark);
    assert!(snap.high_contrast);
    assert_eq!(snap.motion, MotionPreference::Reduced);
    theme.set_preferred_scheme(ColorScheme::Light).expect("set scheme");
    assert_eq!(theme.current().expect("updated").scheme, ColorScheme::Light);

    let forged = SurfaceToken { surface_id: SurfaceToken::NULL.surface_id, reload_gen: 9 };
    let theme_forged = unsafe { DirectSystemThemeClient::from_static_ops(theme_ops, forged) }
        .expect("forged client");
    assert_eq!(theme_forged.current().expect("forged current").scheme, ColorScheme::Light);

    let clip = unsafe { DirectClipboardClient::from_static_ops(clip_ops, surface) }
        .expect("clip client");
    assert_eq!(clip.read_text().expect("none"), None);
    clip.write_text("").expect("write empty");
    assert_eq!(clip.read_text().expect("empty"), Some(String::new()));
    clip.write_text("swift 🚀").expect("write utf8");
    assert_eq!(clip.read_text().expect("utf8"), Some("swift 🚀".to_owned()));
    clip.write_bytes("image/png", &[0x89, 0x50, 0x4E, 0x47]).expect("write bytes");
    assert_eq!(clip.read_bytes("image/png").expect("read bytes"), Some(vec![0x89, 0x50, 0x4E, 0x47]));
    clip.clear().expect("clear");
    assert_eq!(clip.read_text().expect("cleared"), None);

    let dialog = unsafe { DirectFileDialogClient::from_static_ops(dialog_ops, surface) }
        .expect("dialog client");
    let done = Arc::new(Mutex::new(None));
    let done_c = Arc::clone(&done);
    dialog
        .open_files(
            FilePickerOptions {
                title: Some("Swift Open".to_owned()),
                multiple: true,
                filters: vec![FileFilter { label: "Swift".to_owned(), extensions: vec!["swift".to_owned()] }],
            },
            Box::new(move |res| { *done_c.lock().unwrap() = Some(res); }),
        )
        .expect("open_files");
    for _ in 0..200 {
        if done.lock().unwrap().is_some() { break; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let files = done.lock().unwrap().take().expect("done").expect("ok").expect("some");
    assert_eq!(files, vec![PickedFile { path: "/app/main.swift".to_owned(), name: "main.swift".to_owned(), size_bytes: 512 }]);

    let done_err = Arc::new(Mutex::new(None));
    let done_err_c = Arc::clone(&done_err);
    dialog
        .open_files(
            FilePickerOptions { title: Some("CANCEL".to_owned()), multiple: false, filters: vec![] },
            Box::new(move |res| { *done_err_c.lock().unwrap() = Some(res); }),
        )
        .expect("open_files cancel");
    for _ in 0..200 {
        if done_err.lock().unwrap().is_some() { break; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(done_err.lock().unwrap().take(), Some(Err(DialogError::Cancelled)));

    let cap = Box::new(Mutex::new(EventCapture::default()));
    let sink = NvDirectEventSink {
        sink_ctx: (&*cap as *const Mutex<EventCapture>).cast_mut().cast(),
        emit_fn: Some(capture_event_sink),
    };
    push_events_cb(sink);
    let g = cap.lock().unwrap();
    assert_eq!(g.theme_events.len(), 1);
    assert_eq!(g.theme_events[0].1.scheme, ColorScheme::System);
    assert!(g.theme_events[0].2);
    assert_eq!(g.clip_events.len(), 1);
    assert_eq!(g.clip_events[0].1, 77);
    assert_eq!(
        g.clip_text_events,
        vec![None, Some(String::new()), Some("swift-opt".to_owned())]
    );
    0
}
"#;

const SWIFT_MAIN_SRC: &str = r#"
import CNvAbi
import Dispatch
import Foundation
import NativeViewHost
import NativeViewHostAbi

func check(_ cond: Bool, _ msg: String) {
    if !cond {
        fputs("FAILED: \(msg)\n", stderr)
        exit(1)
    }
}

final class MockThemeHost: SystemThemeProvider, @unchecked Sendable {
    private let lock = NSLock()
    private var snap = ThemeSnapshot(
        scheme: .dark, highContrast: true, motion: .reduced, pad: 0, accentRgba: 0x11223344, fontScale: 1.25
    )
    func current(surface: NvSurfaceToken) throws -> ThemeSnapshot {
        if surface.surface_id == 0 {
            check(surface.reload_gen == 0, "forged surface token must be canonicalized")
        }
        lock.lock(); defer { lock.unlock() }
        return snap
    }
    func setPreferredScheme(surface: NvSurfaceToken, scheme: ColorScheme) throws {
        lock.lock(); defer { lock.unlock() }
        snap.scheme = scheme
    }
}

final class MockClipboardHost: ClipboardProvider, @unchecked Sendable {
    private let lock = NSLock()
    private var text: String? = nil
    private var blobs: [String: [UInt8]] = [:]
    func readText(surface: NvSurfaceToken) throws -> String? {
        lock.lock(); defer { lock.unlock() }
        return text
    }
    func writeText(surface: NvSurfaceToken, text: String) throws {
        lock.lock(); defer { lock.unlock() }
        self.text = text
    }
    func readBytes(surface: NvSurfaceToken, mime: String) throws -> [UInt8]? {
        lock.lock(); defer { lock.unlock() }
        return blobs[mime]
    }
    func writeBytes(surface: NvSurfaceToken, mime: String, data: [UInt8]) throws {
        lock.lock(); defer { lock.unlock() }
        blobs[mime] = data
    }
    func clear(surface: NvSurfaceToken) throws {
        lock.lock(); defer { lock.unlock() }
        text = nil
        blobs.removeAll()
    }
}

final class MockFileDialogHost: FileDialogProvider, @unchecked Sendable {
    func openFiles(
        surface: NvSurfaceToken,
        requestId: UInt64,
        options: FilePickerOptions,
        completion: @escaping @Sendable (Result<[PickedFile]?, DirectError>) -> Void
    ) {
        DispatchQueue.global().async {
            if options.title == "CANCEL" {
                completion(.failure(.status(DialogError.cancelled.rawValue)))
                return
            }
            check(options.multiple && options.filters.count == 1, "options preserved")
            completion(.success([PickedFile(path: "/app/main.swift", name: "main.swift", sizeBytes: 512)]))
        }
    }
    func pickFolder(
        surface: NvSurfaceToken,
        requestId: UInt64,
        title: String?,
        completion: @escaping @Sendable (Result<String?, DirectError>) -> Void
    ) {
        DispatchQueue.global().async {
            completion(.success(nil))
        }
    }
}

let pushEventsFromSwift: @convention(c) (NvDirectEventSink) -> Void = { sink in
    let target = NvSurfaceToken(surface_id: 4, reload_gen: 3)
    let snap = ThemeSnapshot(
        scheme: .system, highContrast: false, motion: .full, pad: 0, accentRgba: 0xAABBCCDD, fontScale: 1.0
    )
    check(SystemThemeHostRegistration.emitOnThemeChanged(sink: sink, target: target, snapshot: snap) == ModStatus.ok.rawValue, "emitOnThemeChanged")
    check(ClipboardHostRegistration.emitOnChanged(sink: sink, target: target, sequence: 77) == ModStatus.ok.rawValue, "emitOnChanged")
    check(ClipboardHostRegistration.emitOnTextChanged(sink: sink, target: target, text: nil) == ModStatus.ok.rawValue, "emitOnTextChanged nil")
    check(ClipboardHostRegistration.emitOnTextChanged(sink: sink, target: target, text: "") == ModStatus.ok.rawValue, "emitOnTextChanged empty")
    check(ClipboardHostRegistration.emitOnTextChanged(sink: sink, target: target, text: "swift-opt") == ModStatus.ok.rawValue, "emitOnTextChanged str")
}

// 1. Swift 6 -> Rust (`impl = "rust"` stateless & stateful).
let math = try DirectMathDirectClient()
check(try math.add(a: 17, b: 25) == 42, "add")
check(try math.formatLabel(prefix: "sw", value: -3) == "sw:-3", "formatLabel")
check(try math.xorBytes(data: [0x10, 0xFF], key: 0xAA) == [0xBA, 0x55], "xorBytes")
// A string argument is its UTF-8 bytes: empty, emoji, embedded NUL, Substring, and a large string.
for s in ["", "account:alice", "é世🚀", "a\0b", String(repeating: "é世🚀", count: 20_000)] {
    check(try math.xorBytes(data: s, key: 0) == Array(s.utf8), "xorBytes(String)")
    check(try math.xorBytes(data: s.dropFirst(), key: 0) == Array(s.dropFirst().utf8), "xorBytes(Substring)")
}
check(try math.checkedDiv(a: 84, b: 2) == 42, "checkedDiv")
var caughtZero = false
do { _ = try math.checkedDiv(a: 1, b: 0) } catch let e as DirectError {
    caughtZero = (e == .status(ModStatus.invalidArg.rawValue))
}
check(caughtZero, "checkedDiv zero")
check(try math.parseNonEmpty(raw: nil) == nil, "parseNonEmpty nil")
check(try math.parseNonEmpty(raw: "") == "", "parseNonEmpty empty")
check(try math.parseNonEmpty(raw: "ok") == "ok", "parseNonEmpty ok")
var caughtBad = false
do { _ = try math.parseNonEmpty(raw: "bad") } catch let e as DirectError {
    caughtBad = (e == .remote("bad input"))
}
check(caughtBad, "parseNonEmpty bad")
let snapIn = ThemeSnapshot(scheme: .dark, highContrast: true, motion: .reduced, pad: 0, accentRgba: 0xCAFEBABE, fontScale: 1.5)
check(try math.echoTheme(snapshot: snapIn) == snapIn, "echoTheme")

let sem = DispatchSemaphore(value: 0)
let box = NSLock()
nonisolated(unsafe) var asyncGot = ""
math.computeAsync(requestId: 1, seed: 808) { res in
    switch res {
    case .success(let val):
        box.lock(); asyncGot = val; box.unlock()
    case .failure(let err):
        check(false, "computeAsync failed: \(err)")
    }
    sem.signal()
}
check(sem.wait(timeout: .now() + 5) == .success, "computeAsync timeout")
check(asyncGot == "seed=808", "computeAsync value")

// Panic-in-async before and after `done`: must invoke completion once with zero double-release under ASan.
nonisolated(unsafe) var panicBeforeCount = 0
nonisolated(unsafe) var panicBeforeErr: DirectError? = nil
math.computeAsync(requestId: 2, seed: 999_001) { res in
    panicBeforeCount += 1
    if case .failure(let e) = res { panicBeforeErr = e }
}
check(panicBeforeCount == 1 && panicBeforeErr == .status(ModStatus.internalError.rawValue), "panic before done")

nonisolated(unsafe) var panicAfterCount = 0
nonisolated(unsafe) var panicAfterVal = ""
math.computeAsync(requestId: 3, seed: 999_002) { res in
    panicAfterCount += 1
    if case .success(let v) = res { panicAfterVal = v }
}
check(panicAfterCount == 1 && panicAfterVal == "swift-before-panic", "panic after done")

// P1-2: Direct `decodeBoolAbi` sanity check.
check((try? decodeBoolAbi(0)) == false, "decodeBoolAbi 0")
check((try? decodeBoolAbi(1)) == true, "decodeBoolAbi 1")
var badBoolCaught = false
do { _ = try decodeBoolAbi(2) } catch let e {
    badBoolCaught = (e == .status(ModStatus.codec.rawValue))
}
check(badBoolCaught, "decodeBoolAbi 2 rejects with codec")

// P0-2: Concurrent race stress between `DirectAsyncBox.takeFromRaw` (x2) and `finishStart` + late call.
for iter in 0..<200 {
    let callLock = NSLock()
    nonisolated(unsafe) var raceCalls = 0
    let raceBox = DirectAsyncBox<String> { _ in
        callLock.lock()
        raceCalls += 1
        callLock.unlock()
    }
    let rawAddr = Int(bitPattern: raceBox.retainRaw())
    let group = DispatchGroup()
    group.enter()
    DispatchQueue.global().async {
        if let ptr = UnsafeMutableRawPointer(bitPattern: rawAddr),
           let claimed = DirectAsyncBox<String>.takeFromRaw(ptr) {
            claimed.resolve(.success("t1-\(iter)"))
        }
        group.leave()
    }
    group.enter()
    DispatchQueue.global().async {
        if let ptr = UnsafeMutableRawPointer(bitPattern: rawAddr),
           let claimed = DirectAsyncBox<String>.takeFromRaw(ptr) {
            claimed.resolve(.success("t2-\(iter)"))
        }
        group.leave()
    }
    raceBox.finishStart(rawCtx: UnsafeMutableRawPointer(bitPattern: rawAddr)!, status: ModStatus.internalError.rawValue)
    group.wait()
    if let ptr = UnsafeMutableRawPointer(bitPattern: rawAddr),
       let late = DirectAsyncBox<String>.takeFromRaw(ptr) {
        late.resolve(.success("late"))
    }
    check(raceCalls == 1, "DirectAsyncBox race iter \(iter) calls=\(raceCalls)")
}

let counter = try DirectCounterDirectClient()
check(try counter.increment(delta: 5) == 5, "inc 5")
check(try counter.increment(delta: -2) == 3, "inc -2")
check(try counter.getOptionalTag() == nil, "tag nil")
try counter.setTag(tag: "gamma")
check(try counter.getOptionalTag() == "gamma", "tag gamma")
check(try counter.setTheme(theme: snapIn) == nil, "setTheme first")
check(try counter.setTheme(theme: nil) == snapIn, "setTheme second")

// 2. Rust -> Swift 6 (`impl = "host"` registrations).
let themeReg = SystemThemeHostRegistration(MockThemeHost())
let clipReg = ClipboardHostRegistration(MockClipboardHost())
let dialogReg = FileDialogHostRegistration(MockFileDialogHost())
let rc = nv_test_rust_calls_swift_hosts(themeReg.opsPointer, clipReg.opsPointer, dialogReg.opsPointer, pushEventsFromSwift)
check(rc == 0, "rust calls swift hosts")

print("DIRECT_SWIFT_E2E_OK")
"#;

#[test]
fn swift6_direct_ffi_compiles_strict_concurrency_and_runs_bidirectional_e2e() {
    if !common::require_tool("swiftc") {
        return;
    }
    let dir = temp_test_dir("e2e");
    let flags = ["-O", "-sanitize=address"];
    let host = build_host_swift(&dir, &flags);

    let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("parse direct_services");
    for target in [HybridTarget::Cpp, HybridTarget::Swift] {
        generate_hybrid_target(&spec, target)
            .expect("generate target")
            .write_to_dir(&dir)
            .expect("write generated");
    }

    let abi_h = dir.join("DirectServicesHybridAbi.generated.h");
    let swift_gen = dir.join("DirectServicesHybridSpec.generated.swift");
    typecheck_generated(&host, &abi_h, &swift_gen);

    let rustc = Rustc::locate();
    let rlib = rustc.build_hybrid_spec_lib(&dir, "direct_services", DIRECT_SERVICES_SPEC);
    let provider_rs = dir.join("provider.rs");
    std::fs::write(&provider_rs, RUST_PROVIDER_SRC).unwrap();
    let staticlib = dir.join("libdirect_swift_provider.a");
    rustc.build(
        &dir,
        &["--crate-type=staticlib"],
        &[("direct_services", rlib.as_path())],
        &provider_rs,
        &staticlib,
    );

    let bridge_h = dir.join("bridge.h");
    std::fs::write(
        &bridge_h,
        "#include \"DirectServicesHybridAbi.generated.h\"\n\
         int32_t nv_test_rust_calls_swift_hosts(\n\
             const NvModSystemThemeHostOps* theme_ops,\n\
             const NvModClipboardHostOps* clip_ops,\n\
             const NvModFileDialogHostOps* dialog_ops,\n\
             void (*push_events_cb)(NvDirectEventSink));\n",
    )
    .unwrap();
    let main_swift = dir.join("main.swift");
    std::fs::write(&main_swift, SWIFT_MAIN_SRC).unwrap();

    let exe = dir.join("swift_direct_e2e");
    let mut cmd = Command::new("swiftc");
    cmd.args(SWIFT_STRICT)
        .args(flags)
        .arg("-import-objc-header")
        .arg(&bridge_h);
    host.search_args(&mut cmd);
    cmd.arg(&main_swift).arg(&swift_gen).arg(&staticlib);
    host.lib_args(&mut cmd);
    cmd.arg("-o").arg(&exe);
    let out = cmd.output().expect("compile Swift 6 direct E2E");
    assert!(
        out.status.success(),
        "Swift 6 direct E2E compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let run = Command::new(&exe).output().expect("run Swift 6 direct E2E");
    assert!(
        run.status.success(),
        "Swift 6 direct E2E failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        String::from_utf8_lossy(&run.stdout).contains("DIRECT_SWIFT_E2E_OK"),
        "missing success marker"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn swift6_fallible_bool_and_opt_bool_reject_non_canonical_abi_bytes() {
    if !common::require_tool("swiftc") {
        return;
    }
    const BOOL_SPEC: &str = r#"
#[nativeview_hybrid_spec(namespace = "bool_edge")]
pub mod ffi {
    #[nv_hybrid_module(name = "BoolEdge", binding = "direct", impl = "rust", stateless = true)]
    pub trait BoolEdgeSpec {
        fn raw_bool(v: bool) -> bool;
        fn fallible_bool(v: bool) -> Result<bool, NvModStatus>;
        fn fallible_opt_bool(v: Option<bool>) -> Result<Option<bool>, NvModStatus>;
    }
}
"#;
    let dir = temp_test_dir("bool_edge");
    let flags = ["-O", "-sanitize=address"];
    let host = build_host_swift(&dir, &flags);
    let spec = parse_hybrid_rust_spec(BOOL_SPEC).expect("parse bool_edge");
    let schema_hash = spec.modules[0].schema_hash(&spec);
    for target in [HybridTarget::Cpp, HybridTarget::Swift] {
        generate_hybrid_target(&spec, target)
            .expect("generate bool_edge")
            .write_to_dir(&dir)
            .expect("write bool_edge");
    }
    let abi_h = dir.join("BoolEdgeHybridAbi.generated.h");
    let swift_gen = dir.join("BoolEdgeHybridSpec.generated.swift");
    typecheck_generated(&host, &abi_h, &swift_gen);

    // Hostile C provider: returns valid 1u8 when v==true, hostile 2u8 when v==false, OkNone when None.
    let c_src = format!(
        "#include \"BoolEdgeHybridAbi.generated.h\"\n\
         uint32_t nv_mod_bool_edge_abi_version(void) {{ return NV_DIRECT_ABI_VERSION; }}\n\
         uint64_t nv_mod_bool_edge_schema_hash(void) {{ return 0x{schema_hash:016X}ULL; }}\n\
         uint8_t nv_mod_bool_edge_raw_bool(uint8_t v) {{ return v ? 1u : 2u; }}\n\
         int32_t nv_mod_bool_edge_fallible_bool(uint8_t v, uint8_t* out_ok) {{\n\
           *out_ok = v ? 1u : 2u;\n\
           return NV_MOD_OK;\n\
         }}\n\
         int32_t nv_mod_bool_edge_fallible_opt_bool(NvHybridOptBool v, uint8_t* out_ok) {{\n\
           if (v.is_some == 0u) return NV_MOD_OK_NONE;\n\
           *out_ok = v.value ? 1u : 2u;\n\
           return NV_MOD_OK;\n\
         }}\n"
    );
    let c_file = dir.join("hostile_bool.c");
    std::fs::write(&c_file, c_src).unwrap();
    let obj = dir.join("hostile_bool.o");
    let host_cxx_inc = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../packages/core/host-cxx/include");
    let cc_out = Command::new("cc")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-c"])
        .arg(format!("-I{}", dir.display()))
        .arg(format!("-I{}", host_cxx_inc.display()))
        .arg(&c_file)
        .arg("-o")
        .arg(&obj)
        .output()
        .expect("compile hostile_bool.c");
    assert!(cc_out.status.success(), "cc failed:\n{}", String::from_utf8_lossy(&cc_out.stderr));

    const MAIN_SWIFT: &str = r#"
import Foundation
import NativeViewHost

func check(_ cond: Bool, _ msg: String) {
    if !cond { fputs("FAILED: \(msg)\n", stderr); exit(1) }
}
func expectCodec(_ msg: String, _ fn: () throws -> Void) {
    do {
        try fn()
        check(false, "\(msg): expected throw")
    } catch let e as DirectError {
        check(e == .status(ModStatus.codec.rawValue), "\(msg): got \(e)")
    } catch {
        check(false, "\(msg): unexpected \(error)")
    }
}

let c = try BoolEdgeDirectClient()
check(try c.rawBool(v: true) == true, "rawBool true")
expectCodec("rawBool hostile 2") { _ = try c.rawBool(v: false) }
check(try c.fallibleBool(v: true) == true, "fallibleBool true")
expectCodec("fallibleBool hostile 2") { _ = try c.fallibleBool(v: false) }
check(try c.fallibleOptBool(v: nil) == nil, "fallibleOptBool nil")
check(try c.fallibleOptBool(v: true) == true, "fallibleOptBool true")
expectCodec("fallibleOptBool hostile 2") { _ = try c.fallibleOptBool(v: false) }
print("DIRECT_SWIFT_BOOL_OK")
"#;
    let main_swift = dir.join("main.swift");
    std::fs::write(&main_swift, MAIN_SWIFT).unwrap();
    let exe = dir.join("swift_bool_edge");
    let mut cmd = Command::new("swiftc");
    cmd.args(SWIFT_STRICT)
        .args(flags)
        .arg("-import-objc-header")
        .arg(&abi_h);
    host.search_args(&mut cmd);
    cmd.arg(&main_swift).arg(&swift_gen).arg(&obj);
    host.lib_args(&mut cmd);
    cmd.arg("-o").arg(&exe);
    let out = cmd.output().expect("compile swift bool edge");
    assert!(
        out.status.success(),
        "swift bool edge compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(&exe).output().expect("run swift bool edge");
    assert!(
        run.status.success() && String::from_utf8_lossy(&run.stdout).contains("DIRECT_SWIFT_BOOL_OK"),
        "swift bool edge run failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
