//! Real `rustc --target wasm32-unknown-unknown --crate-type=cdylib`, `tsc --strict --erasableSyntaxOnly`,
//! and Node `WebAssembly.instantiate` E2E verification for TypeScript/WASM Direct-First Hybrid FFI
//! (`direct_services.rs`).
//!
//! - Compiles real Rust `MathImpl` + `CounterImpl` using `export_direct_*_direct!` +
//!   `nativeview_abi::export_wasm_direct_alloc!()` into a genuine `.wasm` binary and instantiates it with
//!   `DirectWasmHost.imports()` in Node (zero JS mocks!)
//! - Verifies `DirectMathDirectWasmClient` (including `async fn computeAsync`, `computeAsyncCancel`,
//!   `echoTheme` POD struct, `parseNonEmpty` `Option<String>` + `Result<_, String>`, BOM preservation)
//!   and `DirectCounterDirectWasmClient` (including `setTheme(Option<ThemeSnapshot>)`, idempotent dispose)
//! - Verifies `DirectWasmHost.liveCount === 0`, OOM (`alloc === 0`) rejection, 53-bit `checkedUsize`
//!   overflow rejection, lone-surrogate UTF-8 rejection, and `Option<String>` `on_text_changed` event
//!   wire parity (`[0]`, `[1]`, `[1, raw...]`) alongside `DirectByteTransport` + `DirectEventBus`.

mod common;

use std::path::PathBuf;

use common::rustc::Rustc;
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const DIRECT_SERVICES_SPEC: &str = include_str!("fixtures/direct_services.rs");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_direct_ts_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

const WASM_RUST_PROVIDER: &str = r#"
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};

use direct_services::{DirectCounterHybrid, DirectMathHybrid, ThemeSnapshot};
use nativeview_abi::NvModStatus;

nativeview_abi::export_wasm_direct_alloc!();

static LAST_CANCELLED: AtomicU64 = AtomicU64::new(0);

#[link(wasm_import_module = "nv_test")]
unsafe extern "C" {
    fn reenter(value: i32);
}

#[unsafe(no_mangle)]
pub extern "C" fn nv_test_last_cancelled() -> u64 {
    LAST_CANCELLED.load(Ordering::SeqCst)
}

struct MathImpl;
impl DirectMathHybrid for MathImpl {
    fn add(a: i64, b: i64) -> i64 {
        a + b
    }
    fn format_label(prefix: &str, value: i32) -> String {
        match prefix {
            // `memory.grow` while the call runs: every cached JS view detaches mid-call.
            "grow" => {
                core::arch::wasm32::memory_grow(0, 16);
            }
            // Re-enters JS, which calls back into this module while the outer call's scratch
            // claims and result frame are still open.
            "reenter" => unsafe { reenter(value) },
            _ => {}
        }
        format!("{prefix}:{value}")
    }
    fn xor_bytes(data: &[u8], key: u8) -> Vec<u8> {
        data.iter().map(|b| b ^ key).collect()
    }
    fn checked_div(a: i64, b: i64) -> Result<i64, NvModStatus> {
        if b == 0 {
            Err(NvModStatus::InvalidArg)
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
        done: impl FnOnce(Result<String, NvModStatus>) + Send + 'static,
    ) {
        if seed == 0 {
            done(Err(NvModStatus::InvalidArg));
            return;
        }
        done(Ok(format!("seed={seed}#{request_id}")));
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
"#;

const TS_DIRECT_DRIVER: &str = r#"
import * as _nv from '@nativeview/host';
import { WASM_BYTES } from './wasm_bytes.ts';
import {
  ColorScheme,
  MotionPreference,
  DialogError,
  DirectMathDirectWasmClient,
  DirectCounterDirectWasmClient,
  SystemThemeWireClient,
  ClipboardWireClient,
  FileDialogWireClient,
  createSystemThemeHostWireDispatcher,
  createClipboardHostWireDispatcher,
  createFileDialogHostWireDispatcher,
  decodeSystemThemeOnThemeChangedEvent,
  publishSystemThemeOnThemeChanged,
  encodeClipboardOnTextChangedEvent,
  decodeClipboardOnTextChangedEvent,
  NV_MOD_SYSTEM_THEME_SERVICE_ID,
  NV_MOD_SYSTEM_THEME_EVENT_ON_THEME_CHANGED,
  NV_MOD_CLIPBOARD_SERVICE_ID,
  NV_MOD_FILE_DIALOG_SERVICE_ID,
  encodeThemeSnapshotWire,
  type ThemeSnapshot,
  type DirectMathDirectWasmExports,
  type DirectCounterDirectWasmExports,
} from './direct_services_hybrid.generated.ts';

function assert(cond: boolean, msg: string): void {
  if (!cond) throw new Error(`assertion failed: ${msg}`);
}

// 1. Instantiate REAL compiled wasm32-unknown-unknown Rust binary via DirectWasmHost.
const sinks = new _nv.DirectWasmHost();
let reenterHook = (_v: number): void => {};
const { instance } = await WebAssembly.instantiate(WASM_BYTES.slice(), {
  ...sinks.imports(),
  nv_test: { reenter: (v: number): void => reenterHook(v) },
});
type AllExports = DirectMathDirectWasmExports & DirectCounterDirectWasmExports & { nv_test_last_cancelled(): bigint };
const rawExports = instance.exports as unknown as AllExports;
let allocCount = 0;
const exports: AllExports = {
  ...rawExports,
  nv_hybrid_alloc: (n: number): number => {
    allocCount += 1;
    return rawExports.nv_hybrid_alloc(n);
  },
};

const math = new DirectMathDirectWasmClient(exports, sinks);
assert(math.add(100n, -58n) === 42n, 'wasm add');
assert(math.formatLabel('tag', 7) === 'tag:7', 'wasm formatLabel');
assert(math.formatLabel('\uFEFFbom', 1) === '\uFEFFbom:1', 'wasm BOM preserved');
const xored = math.xorBytes(new Uint8Array([0x0f, 0xf0]), 0xff);
assert(xored[0] === 0xf0 && xored[1] === 0x0f, 'wasm xorBytes');
assert(math.checkedDiv(84n, 2n) === 42n, 'wasm checkedDiv');
let divZero = false;
try { math.checkedDiv(1n, 0n); } catch (e) { divZero = e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg; }
assert(divZero, 'wasm checkedDiv 0');
assert(math.parseNonEmpty(null) === null, 'wasm parseNonEmpty null');
assert(math.parseNonEmpty('') === '', 'wasm parseNonEmpty empty');
assert(math.parseNonEmpty('hi 🚀') === 'hi 🚀', 'wasm parseNonEmpty utf8');
let badCaught = false;
try { math.parseNonEmpty('bad'); } catch (e) { badCaught = e instanceof _nv.DirectError && e.message === 'bad input'; }
assert(badCaught, 'wasm parseNonEmpty bad');

const snap: ThemeSnapshot = {
  scheme: ColorScheme.Dark,
  highContrast: true,
  motion: MotionPreference.Reduced,
  pad: 0,
  accentRgba: 0x11223344,
  fontScale: 1.5,
};
const echoed = math.echoTheme(snap);
assert(
  echoed.scheme === ColorScheme.Dark &&
    echoed.highContrast === true &&
    echoed.motion === MotionPreference.Reduced &&
    echoed.accentRgba === 0x11223344 &&
    echoed.fontScale === 1.5,
  'wasm echoTheme',
);

// Monotonic async request IDs + error + cancel against real wasm32.
assert((await math.computeAsync(99n)) === 'seed=99#1', 'wasm computeAsync #1');
assert((await math.computeAsync(100n)) === 'seed=100#2', 'wasm computeAsync #2');
let asyncErr = false;
try { await math.computeAsync(0n); } catch (e) { asyncErr = e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg; }
assert(asyncErr, 'wasm computeAsync err');
math.computeAsyncCancel(77n);
assert(exports.nv_test_last_cancelled() === 77n, 'wasm computeAsyncCancel');

const counter = new DirectCounterDirectWasmClient(exports, sinks);
assert(counter.increment(5) === 5 && counter.increment(3) === 8, 'wasm counter increment');
assert(counter.getOptionalTag() === null, 'wasm counter tag null');
counter.setTag('');
assert(counter.getOptionalTag() === '', 'wasm counter tag empty');
counter.setTag('alpha');
assert(counter.getOptionalTag() === 'alpha', 'wasm counter tag alpha');
counter.setTag(null);
assert(counter.getOptionalTag() === null, 'wasm counter tag cleared');
assert(counter.setTheme(snap) === null, 'wasm setTheme first returns null');
const prevTheme = counter.setTheme(null);
assert(prevTheme !== null && prevTheme.accentRgba === 0x11223344, 'wasm setTheme returns previous POD');
counter.dispose();
counter.dispose();
let disposedCaught = false;
try { counter.increment(1); } catch (e) { disposedCaught = e instanceof _nv.DirectError && e.code === _nv.ModStatus.NullHandle; }
assert(disposedCaught, 'disposed counter throws NullHandle');
assert(sinks.liveCount === 0, `expected 0 live sinks, got ${sinks.liveCount}`);

// 1b. DirectWasmHost: scratch arguments, in-import result frames, cached views.
const allocsBefore = allocCount;
for (let i = 0; i < 100; i += 1) {
  assert(math.formatLabel('k', i) === `k:${i}`, 'scratch formatLabel');
  assert(math.xorBytes(new Uint8Array([1, 2, 3]), 1)[2] === 2, 'scratch xorBytes');
  assert(math.checkedDiv(10n, 2n) === 5n, 'scratch out slot');
  assert(math.parseNonEmpty('x') === 'x' && math.echoTheme(snap).fontScale === 1.5, 'scratch frames');
}
assert(allocCount === allocsBefore, `scratch path must not call nv_hybrid_alloc (got ${allocCount - allocsBefore})`);
assert(math.formatLabel('', 0) === ':0', 'empty string arg');
assert(math.xorBytes(new Uint8Array(0), 1).byteLength === 0, 'empty bytes arg and result');
const asciiNearScratch = 'a'.repeat(_nv.WASM_SCRATCH_BYTES - 64);
assert(math.formatLabel(asciiNearScratch, 1) === `${asciiNearScratch}:1`, 'ascii fits scratch via encodeInto');
assert(allocCount === allocsBefore, 'ascii within scratch must not spill');
const bigUtf8 = 'é🚀'.repeat(20_000);
assert(math.formatLabel(bigUtf8, 2) === `${bigUtf8}:2`, 'string larger than scratch spills');
assert(allocCount === allocsBefore + 1, `one spill allocation expected, got ${allocCount - allocsBefore}`);
const bigBytes = new Uint8Array(_nv.WASM_SCRATCH_BYTES * 2).fill(3);
assert(math.xorBytes(bigBytes, 1)[bigBytes.length - 1] === 2, 'bytes larger than scratch spill');
let loneCaught = false;
try { math.formatLabel('a\uDC00b', 1); } catch (e) { loneCaught = e instanceof _nv.BinCodecError; }
assert(loneCaught, 'lone surrogate argument must be rejected');
assert(math.parseNonEmpty('after-error') === 'after-error', 'scratch and frames recover after a throw');
const borrowedPtr = rawExports.nv_hybrid_alloc(4);
const borrowed = new Uint8Array(exports.memory.buffer, borrowedPtr, 4);
borrowed.set([1, 2, 3, 4]);
const allocsBorrowed = allocCount;
const xb = math.xorBytes(borrowed, 0xff);
assert(xb[0] === 0xfe && xb[3] === 0xfb, 'borrowed wasm-memory bytes argument');
assert(allocCount === allocsBorrowed, 'borrowed input must not allocate');
rawExports.nv_hybrid_free(borrowedPtr, 4);
const pagesBefore = exports.memory.buffer.byteLength;
assert(math.formatLabel('grow', 5) === 'grow:5', 'result decoded after memory.grow mid-call');
assert(exports.memory.buffer.byteLength > pagesBefore, 'memory grew');
assert(math.checkedDiv(84n, 2n) === 42n && math.echoTheme(snap).accentRgba === 0x11223344, 'views refreshed after grow');
const nested: unknown[] = [];
reenterHook = (v: number): void => {
  nested.push(math.formatLabel('inner', v), math.checkedDiv(9n, 3n), math.parseNonEmpty(null), math.xorBytes(new Uint8Array([7]), 7)[0]);
  try { math.parseNonEmpty('bad'); } catch (e) { nested.push(e instanceof _nv.DirectError ? e.message : 'wrong'); }
};
assert(math.formatLabel('reenter', 7) === 'reenter:7', 'outer result intact after nested calls');
assert(
  nested.length === 5 && nested[0] === 'inner:7' && nested[1] === 3n && nested[2] === null && nested[3] === 0 && nested[4] === 'bad input',
  `nested calls inside an open frame: ${String(nested)}`,
);
assert(sinks.liveCount === 0, `expected 0 open frames after nesting, got ${sinks.liveCount}`);

// 2. Hardening checks: OOM alloc === 0, 53-bit checkedUsize, lone surrogate rejection, Option<String> event parity.
const oomExports: DirectMathDirectWasmExports = {
  ...exports,
  nv_hybrid_alloc: () => 0,
};
const oomMath = new DirectMathDirectWasmClient(oomExports, new _nv.DirectWasmHost());
let oomCaught = false;
try { oomMath.formatLabel('oom', 1); } catch (e) { oomCaught = e instanceof _nv.DirectError && e.code === _nv.ModStatus.InternalError; }
assert(oomCaught, 'OOM alloc === 0 must throw DirectError(InternalError)');

let usizeOverflow = false;
try { _nv.checkedUsize(BigInt(Number.MAX_SAFE_INTEGER) + 1n); } catch (e) { usizeOverflow = e instanceof _nv.WireCodecError && e.kind === 'lenOverflow'; }
assert(usizeOverflow, 'checkedUsize must reject > MAX_SAFE_INTEGER');

let surrogateCaught = false;
try { _nv.encodeUtf8Strict('\uD800'); } catch { surrogateCaught = true; }
assert(surrogateCaught, 'lone UTF-16 surrogate must be rejected');

const evNone = encodeClipboardOnTextChangedEvent({ text: null });
assert(evNone.byteLength === 1 && evNone[0] === 0, 'OptRawStr None must be [0]');
assert(decodeClipboardOnTextChangedEvent(evNone).text === null, 'OptRawStr None decode');
const evEmpty = encodeClipboardOnTextChangedEvent({ text: '' });
assert(evEmpty.byteLength === 1 && evEmpty[0] === 1, 'OptRawStr Some("") must be [1]');
assert(decodeClipboardOnTextChangedEvent(evEmpty).text === '', 'OptRawStr Some("") decode');
const evHi = encodeClipboardOnTextChangedEvent({ text: 'hi' });
assert(evHi.byteLength === 3 && evHi[0] === 1 && evHi[1] === 0x68 && evHi[2] === 0x69, 'OptRawStr Some("hi") must be [1, h, i]');
assert(decodeClipboardOnTextChangedEvent(evHi).text === 'hi', 'OptRawStr Some("hi") decode');

// 3. Host wire dispatchers <-> WireClients over DirectByteTransport with exact byte-size assertions.
let currentSnap: ThemeSnapshot = { ...snap };
let clipText: string | null = null;
const clipBlobs = new Map<string, Uint8Array>();

const themeDisp = createSystemThemeHostWireDispatcher({
  current: () => currentSnap,
  setPreferredScheme: (s) => { currentSnap = { ...currentSnap, scheme: s }; },
});
const clipDisp = createClipboardHostWireDispatcher({
  readText: () => clipText,
  writeText: (t) => { clipText = t; },
  readBytes: (m) => clipBlobs.get(m) ?? null,
  writeBytes: (m, d) => { clipBlobs.set(m, d.slice()); },
  clear: () => { clipText = null; clipBlobs.clear(); },
});
const dialogDisp = createFileDialogHostWireDispatcher({
  openFiles: async (opts) => {
    if (opts.title === 'CANCEL') throw new _nv.DirectError(DialogError.Cancelled, 'cancelled');
    return [{ path: '/a.rs', name: 'a.rs', sizeBytes: 128n }];
  },
  pickFolder: async (title) => (title === null ? null : `/dir/${title}`),
});

const recordedReqLens: number[] = [];
const recordedRespLens: number[] = [];
const transport: _nv.DirectByteTransport = {
  callSync(serviceId, methodId, req) {
    recordedReqLens.push(req.byteLength);
    let resp: Uint8Array;
    if (serviceId === NV_MOD_SYSTEM_THEME_SERVICE_ID) resp = themeDisp.dispatchSync(methodId, req);
    else if (serviceId === NV_MOD_CLIPBOARD_SERVICE_ID) resp = clipDisp.dispatchSync(methodId, req);
    else throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    recordedRespLens.push(resp.byteLength);
    return resp;
  },
  async callAsync(serviceId, methodId, req) {
    if (serviceId === NV_MOD_FILE_DIALOG_SERVICE_ID) return dialogDisp.dispatchAsync(methodId, req);
    return this.callSync(serviceId, methodId, req);
  },
};

const themeClient = new SystemThemeWireClient(transport);
const gotSnap = themeClient.current();
assert(gotSnap.scheme === ColorScheme.Dark && gotSnap.accentRgba === 0x11223344, 'theme current');
assert(recordedReqLens.at(-1) === 0, 'current() request must be 0 bytes');
assert(recordedRespLens.at(-1) === 12, 'ThemeSnapshot reply must be 12 bytes');

themeClient.setPreferredScheme(ColorScheme.Light);
assert(recordedReqLens.at(-1) === 1, 'setPreferredScheme(u8) request must be 1 byte');
assert(themeClient.current().scheme === ColorScheme.Light, 'scheme updated');

const clipClient = new ClipboardWireClient(transport);
assert(clipClient.readText() === null, 'clip initially null');
assert(recordedRespLens.at(-1) === 1, 'Option::None reply must be 1 byte');
clipClient.writeText('hello');
assert(recordedReqLens.at(-1) === 5, 'writeText("hello") must be raw 5 bytes');
assert(clipClient.readText() === 'hello', 'clip readText');
assert(recordedRespLens.at(-1) === 6, 'Option::Some("hello") reply must be 1+5 = 6 bytes');
clipClient.writeText('');
assert(clipClient.readText() === '', 'Some("") preserved distinct from null');
clipClient.clear();
assert(recordedReqLens.at(-1) === 0, 'clear() must be 0 bytes');
assert(clipClient.readText() === null, 'cleared');

const dialogClient = new FileDialogWireClient(transport);
const files = await dialogClient.openFiles({
  title: 'Open',
  multiple: true,
  filters: [{ label: 'Rust', extensions: ['rs'] }],
});
assert(files !== null && files.length === 1 && files[0]?.sizeBytes === 128n, 'async openFiles');
assert((await dialogClient.pickFolder(null)) === null, 'async pickFolder null');
assert((await dialogClient.pickFolder('work')) === '/dir/work', 'async pickFolder some');

// 4. Retained DirectEventBus replay + wire codec roundtrip.
const bus = new _nv.DirectEventBus();
const w = new _nv.WireWriter();
encodeThemeSnapshotWire(w, currentSnap);
assert(w.size === 12, 'ThemeSnapshot wire size is 12 bytes');
publishSystemThemeOnThemeChanged(bus, { snapshot: currentSnap });
let replayed = 0;
const unsub = bus.subscribe((svc, evId, retained, payload) => {
  if (svc === NV_MOD_SYSTEM_THEME_SERVICE_ID && evId === NV_MOD_SYSTEM_THEME_EVENT_ON_THEME_CHANGED) {
    assert(retained, 'retained flag preserved');
    const decoded = decodeSystemThemeOnThemeChangedEvent(payload);
    assert(decoded.snapshot.scheme === ColorScheme.Light, 'replayed snapshot scheme');
    replayed += 1;
  }
});
assert(replayed === 1, 'late subscriber receives retained snapshot');
unsub();

console.log('DIRECT_TS_E2E_OK');
"#;

#[test]
fn ts_direct_ffi_passes_strict_erasable_tsc_and_runs_real_wasm32_on_node() {
    if !common::require_tool("node") {
        return;
    }
    let Some(wasm_rustc) = Rustc::locate_wasm32() else {
        panic!("wasm32-unknown-unknown target must be installed to run real WASM direct-FFI E2E");
    };
    let dir = temp_test_dir("e2e");
    let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
    let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("parse direct_services");
    let ts_out = generate_hybrid_target(&spec, HybridTarget::TypeScript).expect("generate TS");
    let src = &ts_out.files[0].content;

    for banned in [
        "export enum ",
        "constructor(private ",
        "JSON.parse",
        "JSON.stringify",
        "new TextDecoder(",
    ] {
        assert!(!src.contains(banned), "generated TS must not contain `{banned}`");
    }
    ts_out.write_to_dir(&dir).expect("write TS");

    // Compile real Rust generated module + provider into a genuine wasm32-unknown-unknown cdylib.
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
    rust_out.write_to_dir(&dir).expect("write Rust");
    let gen_rs = dir.join(&rust_out.files[0].relative_path);
    let gen_rlib = dir.join("libdirect_services.rlib");
    wasm_rustc.build(
        &dir,
        &[
            "--target=wasm32-unknown-unknown",
            "--crate-type=lib",
            "--crate-name=direct_services",
        ],
        &[],
        &gen_rs,
        &gen_rlib,
    );
    let provider_rs = dir.join("provider.rs");
    std::fs::write(&provider_rs, WASM_RUST_PROVIDER).expect("write wasm provider");
    let wasm_bin = dir.join("direct_services_provider.wasm");
    wasm_rustc.build(
        &dir,
        &[
            "--target=wasm32-unknown-unknown",
            "--crate-type=cdylib",
        ],
        &[("direct_services", gen_rlib.as_path())],
        &provider_rs,
        &wasm_bin,
    );

    let wasm_raw = std::fs::read(&wasm_bin).expect("read compiled wasm binary");
    let b64 = encode_base64(&wasm_raw);
    std::fs::write(
        dir.join("wasm_bytes.ts"),
        format!("export const WASM_BYTES: Uint8Array = Uint8Array.from(atob('{b64}'), (c) => c.charCodeAt(0));\n"),
    )
    .expect("write wasm_bytes.ts");

    std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").expect("write package.json");
    let driver = dir.join("driver.ts");
    std::fs::write(&driver, TS_DIRECT_DRIVER).expect("write driver");
    let tsconfig = dir.join("tsconfig.json");
    std::fs::write(&tsconfig, common::ts::STRICT_TSCONFIG).expect("write tsconfig");
    common::ts::run_tsc_no_emit(&tsconfig);

    let stdout = common::ts::run_node(&hook, &driver);
    assert!(
        stdout.contains("DIRECT_TS_E2E_OK"),
        "unexpected node stdout:\n{stdout}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ts_wasm_fallible_usize_avoids_4byte_uninit_read_and_normalizes_unsigned() {
    if !common::require_tool("node") {
        return;
    }
    let Some(wasm_rustc) = Rustc::locate_wasm32() else {
        panic!("wasm32-unknown-unknown target must be installed to run WASM usize regression test");
    };
    const USIZE_SPEC: &str = r#"
#[nativeview_hybrid_spec(namespace = "usize_edge")]
pub mod ffi {
    #[nv_hybrid_module(name = "UsizeEdge", binding = "direct", impl = "rust", stateless = true)]
    pub trait UsizeEdgeSpec {
        fn ok_usize(v: usize) -> Result<usize, NvModStatus>;
        fn opt_usize(v: Option<usize>) -> Result<Option<usize>, String>;
        fn raw_usize(v: usize) -> usize;
        fn raw_u32(v: u32) -> u32;
        fn raw_u64(v: u64) -> u64;
    }
}
"#;
    const USIZE_PROVIDER_RS: &str = r#"
use usize_edge::UsizeEdgeHybrid;
use nativeview_abi::NvModStatus;

nativeview_abi::export_wasm_direct_alloc!();

struct Impl;
impl UsizeEdgeHybrid for Impl {
    fn ok_usize(v: usize) -> Result<usize, NvModStatus> {
        if v == 0 { Err(NvModStatus::InvalidArg) } else { Ok(v) }
    }
    fn opt_usize(v: Option<usize>) -> Result<Option<usize>, String> {
        match v {
            None => Ok(None),
            Some(999) => Err("bad-usize".to_owned()),
            Some(n) => Ok(Some(n)),
        }
    }
    fn raw_usize(v: usize) -> usize { v }
    fn raw_u32(v: u32) -> u32 { v }
    fn raw_u64(v: u64) -> u64 { v }
}
usize_edge::export_usize_edge_direct!(Impl);
"#;
    const USIZE_DRIVER_TS: &str = r#"
import * as _nv from '@nativeview/host';
import { WASM_BYTES } from './wasm_bytes.ts';
import {
  UsizeEdgeDirectWasmClient,
  type UsizeEdgeDirectWasmExports,
} from './usize_edge_hybrid.generated.ts';

function assert(cond: boolean, msg: string): void {
  if (!cond) throw new Error(`assertion failed: ${msg}`);
}

const sinks = new _nv.DirectWasmHost();
const { instance } = await WebAssembly.instantiate(WASM_BYTES.slice(), sinks.imports());
const exports = instance.exports as unknown as UsizeEdgeDirectWasmExports;

// Poison freed 8-byte allocator slots with 0xAA to catch any 4-byte write / 8-byte read mismatch!
for (let i = 0; i < 64; i += 1) {
  const ptr = exports.nv_hybrid_alloc(8);
  assert(ptr !== 0, 'poison alloc');
  new Uint8Array(exports.memory.buffer, ptr, 8).fill(0xaa);
  exports.nv_hybrid_free(ptr, 8);
}

const edge = new UsizeEdgeDirectWasmClient(exports, sinks);
assert(edge.okUsize(42) === 42, `okUsize(42) got ${edge.okUsize(42)}`);
assert(edge.okUsize(0x80000001) === 0x80000001, 'okUsize high-bit u32');
let errCaught = false;
try { edge.okUsize(0); } catch (e) { errCaught = e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg; }
assert(errCaught, 'okUsize(0) -> InvalidArg');

assert(edge.optUsize(null) === null, 'optUsize(null)');
assert(edge.optUsize(0x12345678) === 0x12345678, 'optUsize(0x12345678)');
assert(edge.optUsize(0x80000005) === 0x80000005, 'optUsize high-bit u32');
let strErr = false;
try { edge.optUsize(999); } catch (e) { strErr = e instanceof _nv.DirectError && e.message === 'bad-usize'; }
assert(strErr, 'optUsize(999) -> String err');

// Unsigned direct WASM return normalization (WASM i32/i64 -> JS unsigned).
assert(edge.rawUsize(0x80000001) === 0x80000001, 'rawUsize unsigned');
assert(edge.rawU32(0xfffffffe) === 0xfffffffe, 'rawU32 unsigned');
assert(edge.rawU64(0xfffffffffffffffen) === 0xfffffffffffffffen, 'rawU64 unsigned');
assert(sinks.liveCount === 0, `expected 0 live sinks, got ${sinks.liveCount}`);

console.log('DIRECT_TS_USIZE_OK');
"#;

    let dir = temp_test_dir("usize_edge");
    let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
    let spec = parse_hybrid_rust_spec(USIZE_SPEC).expect("parse usize_edge");
    let ts_out = generate_hybrid_target(&spec, HybridTarget::TypeScript).expect("generate TS");
    ts_out.write_to_dir(&dir).expect("write TS");
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
    rust_out.write_to_dir(&dir).expect("write Rust");

    let gen_rs = dir.join(&rust_out.files[0].relative_path);
    let gen_rlib = dir.join("libusize_edge.rlib");
    wasm_rustc.build(
        &dir,
        &["--target=wasm32-unknown-unknown", "--crate-type=lib", "--crate-name=usize_edge"],
        &[],
        &gen_rs,
        &gen_rlib,
    );
    let provider_rs = dir.join("provider.rs");
    std::fs::write(&provider_rs, USIZE_PROVIDER_RS).expect("write provider");
    let wasm_bin = dir.join("usize_edge.wasm");
    wasm_rustc.build(
        &dir,
        &["--target=wasm32-unknown-unknown", "--crate-type=cdylib"],
        &[("usize_edge", gen_rlib.as_path())],
        &provider_rs,
        &wasm_bin,
    );
    let b64 = encode_base64(&std::fs::read(&wasm_bin).expect("read wasm"));
    std::fs::write(
        dir.join("wasm_bytes.ts"),
        format!("export const WASM_BYTES: Uint8Array = Uint8Array.from(atob('{b64}'), (c) => c.charCodeAt(0));\n"),
    )
    .expect("write wasm_bytes.ts");
    std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").expect("write package.json");
    let driver = dir.join("driver.ts");
    std::fs::write(&driver, USIZE_DRIVER_TS).expect("write driver");
    let tsconfig = dir.join("tsconfig.json");
    std::fs::write(&tsconfig, common::ts::STRICT_TSCONFIG).expect("write tsconfig");
    common::ts::run_tsc_no_emit(&tsconfig);
    let stdout = common::ts::run_node(&hook, &driver);
    assert!(stdout.contains("DIRECT_TS_USIZE_OK"), "unexpected stdout:\n{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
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
