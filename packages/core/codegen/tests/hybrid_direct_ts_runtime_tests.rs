//! Real `tsc --strict --erasableSyntaxOnly` + Node runtime verification for TypeScript/WASM
//! Direct-First Hybrid FFI (`direct_services.nve.rs`):
//! - Zero non-erasable TS, zero `JSON.parse`/`JSON.stringify`, 53-bit-safe `Key64`
//! - `DirectMathDirectWasmClient` & `DirectCounterDirectWasmClient` over simulated WASM linear memory
//! - `create*HostWireDispatcher` + `*WireClient` round-trip over `DirectByteTransport` verifying
//!   exact zero-waste wire byte lengths (0 B `clear`, 1 B enum, raw UTF-8 `writeText`, 12 B POD `ThemeSnapshot`)
//! - `DirectEventBus` retained snapshot replay (`publishSystemThemeOnThemeChanged`).

mod common;

use std::path::PathBuf;

use nve_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const DIRECT_SERVICES_SPEC: &str = include_str!("fixtures/direct_services.nve.rs");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nve_direct_ts_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

const TS_DIRECT_DRIVER: &str = r#"
import * as _nve from '@nve/host';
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
  NVE_MOD_DIRECT_MATH_SCHEMA_HASH,
  NVE_MOD_DIRECT_COUNTER_SCHEMA_HASH,
  NVE_MOD_SYSTEM_THEME_SERVICE_ID,
  NVE_MOD_SYSTEM_THEME_EVENT_ON_THEME_CHANGED,
  NVE_MOD_CLIPBOARD_SERVICE_ID,
  NVE_MOD_FILE_DIALOG_SERVICE_ID,
  encodeThemeSnapshotWire,
  decodeThemeSnapshotWire,
  type ThemeSnapshot,
  type DirectMathDirectWasmExports,
  type DirectCounterDirectWasmExports,
} from './direct_services_hybrid.generated.ts';

function assert(cond: boolean, msg: string): void {
  if (!cond) throw new Error(`assertion failed: ${msg}`);
}

// 1. Simulated WASM linear memory for DirectMathDirectWasmClient & DirectCounterDirectWasmClient.
const memory = new WebAssembly.Memory({ initial: 1 });
let bump = 64;
const liveAllocs = new Map<number, number>();
function wasmAlloc(len: number): number {
  const p = bump;
  bump += Math.max(len, 8);
  liveAllocs.set(p, len);
  return p;
}
function wasmFree(ptr: number, len: number): void {
  assert(liveAllocs.get(ptr) === len, `mismatched free ptr=${ptr} len=${len}`);
  liveAllocs.delete(ptr);
}

const mathExports: DirectMathDirectWasmExports = {
  memory,
  nve_hybrid_alloc: wasmAlloc,
  nve_hybrid_free: wasmFree,
  nve_mod_direct_math_abi_version: () => _nve.NVE_DIRECT_ABI_VERSION,
  nve_mod_direct_math_schema_hash: () => NVE_MOD_DIRECT_MATH_SCHEMA_HASH.toBigInt(),
  nve_mod_direct_math_add: (a, b) => a + b,
  nve_mod_direct_math_format_label: (ptr, len, val, onOk) => {
    const s = new TextDecoder('utf-8', { fatal: true }).decode(new Uint8Array(memory.buffer, ptr, len));
    const encoded = new TextEncoder().encode(`${s}:${val}`);
    const outPtr = bump;
    new Uint8Array(memory.buffer, outPtr, encoded.byteLength).set(encoded);
    onOk(outPtr, encoded.byteLength);
    return _nve.ModStatus.Ok;
  },
  nve_mod_direct_math_xor_bytes: (ptr, len, key, onOk) => {
    const src = new Uint8Array(memory.buffer, ptr, len);
    const outPtr = bump;
    const dst = new Uint8Array(memory.buffer, outPtr, len);
    for (let i = 0; i < len; i += 1) dst[i] = (src[i] ?? 0) ^ key;
    onOk(outPtr, len);
    return _nve.ModStatus.Ok;
  },
  nve_mod_direct_math_checked_div: (a, b, outPtr) => {
    if (b === 0n) return _nve.ModStatus.InvalidArg;
    new DataView(memory.buffer).setBigInt64(outPtr, a / b, true);
    return _nve.ModStatus.Ok;
  },
  nve_mod_direct_math_parse_non_empty: (isSome, ptr, len, onOk, onErr) => {
    if (isSome === 0) return _nve.ModStatus.OkNone;
    const s = new TextDecoder('utf-8', { fatal: true }).decode(new Uint8Array(memory.buffer, ptr, len));
    if (s === 'bad') {
      const e = new TextEncoder().encode('bad input');
      const ep = bump;
      new Uint8Array(memory.buffer, ep, e.byteLength).set(e);
      onErr(ep, e.byteLength);
      return _nve.ModStatus.ErrMessage;
    }
    onOk(ptr, len);
    return _nve.ModStatus.Ok;
  },
  nve_mod_direct_math_echo_theme: (ptr, len, onOk) => {
    const r = new _nve.WireReader(new Uint8Array(memory.buffer, ptr, len).slice());
    const t = decodeThemeSnapshotWire(r);
    r.requireEnd();
    const w = new _nve.WireWriter();
    encodeThemeSnapshotWire(w, t);
    const out = w.toBytes();
    const op = bump;
    new Uint8Array(memory.buffer, op, out.byteLength).set(out);
    onOk(op, out.byteLength);
    return _nve.ModStatus.Ok;
  },
  nve_mod_direct_math_compute_async: (_reqId, seed, onDone) => {
    const out = new TextEncoder().encode(`seed=${seed}`);
    const op = bump;
    new Uint8Array(memory.buffer, op, out.byteLength).set(out);
    onDone(_nve.ModStatus.Ok, op, out.byteLength);
    return _nve.ModStatus.Ok;
  },
};

const math = new DirectMathDirectWasmClient(mathExports);
assert(math.add(100n, -58n) === 42n, 'add');
assert(math.formatLabel('tag', 7) === 'tag:7', 'formatLabel');
const xored = math.xorBytes(new Uint8Array([0x0f, 0xf0]), 0xff);
assert(xored[0] === 0xf0 && xored[1] === 0x0f, 'xorBytes');
assert(math.checkedDiv(84n, 2n) === 42n, 'checkedDiv');
let divZero = false;
try { math.checkedDiv(1n, 0n); } catch (e) { divZero = e instanceof _nve.DirectError && e.code === _nve.ModStatus.InvalidArg; }
assert(divZero, 'checkedDiv 0');
assert(math.parseNonEmpty(null) === null, 'parseNonEmpty null');
assert(math.parseNonEmpty('') === '', 'parseNonEmpty empty');
assert(math.parseNonEmpty('hi') === 'hi', 'parseNonEmpty hi');
let badCaught = false;
try { math.parseNonEmpty('bad'); } catch (e) { badCaught = e instanceof _nve.DirectError && e.message === 'bad input'; }
assert(badCaught, 'parseNonEmpty bad');
const echoed = math.echoTheme({
  scheme: ColorScheme.Dark,
  highContrast: true,
  motion: MotionPreference.Reduced,
  pad: 0,
  accentRgba: 0x11223344,
  fontScale: 1.5,
});
assert(echoed.scheme === ColorScheme.Dark && echoed.accentRgba === 0x11223344, 'echoTheme');
assert((await math.computeAsync(99n)) === 'seed=99', 'computeAsync');
assert(liveAllocs.size === 0, 'zero leaked WASM allocs');

let counterVal = 0;
let counterDestroyed = 0;
const counterExports: DirectCounterDirectWasmExports = {
  memory,
  nve_hybrid_alloc: wasmAlloc,
  nve_hybrid_free: wasmFree,
  nve_mod_direct_counter_abi_version: () => _nve.NVE_DIRECT_ABI_VERSION,
  nve_mod_direct_counter_schema_hash: () => NVE_MOD_DIRECT_COUNTER_SCHEMA_HASH.toBigInt(),
  nve_mod_direct_counter_create: () => 1,
  nve_mod_direct_counter_destroy: () => { counterDestroyed += 1; },
  nve_mod_direct_counter_increment: (_h, d) => { counterVal += d; return counterVal; },
  nve_mod_direct_counter_get_optional_tag: () => _nve.ModStatus.OkNone,
  nve_mod_direct_counter_set_tag: () => _nve.ModStatus.Ok,
  nve_mod_direct_counter_set_theme: (_h, _ptr, _len, _onOk) => _nve.ModStatus.OkNone,
};
const counter = new DirectCounterDirectWasmClient(counterExports);
assert(counter.increment(5) === 5 && counter.increment(3) === 8, 'counter increment');
counter.dispose();
counter.dispose();
assert(counterDestroyed === 1, 'dispose idempotent');

// 2. Host wire dispatchers <-> WireClients over DirectByteTransport with exact byte-size assertions.
let currentSnap: ThemeSnapshot = {
  scheme: ColorScheme.Dark,
  highContrast: true,
  motion: MotionPreference.Reduced,
  pad: 0,
  accentRgba: 0x11223344,
  fontScale: 1.5,
};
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
    if (opts.title === 'CANCEL') throw new _nve.DirectError(DialogError.Cancelled, 'cancelled');
    return [{ path: '/a.rs', name: 'a.rs', sizeBytes: 128n }];
  },
  pickFolder: async (title) => (title === null ? null : `/dir/${title}`),
});

const recordedReqLens: number[] = [];
const recordedRespLens: number[] = [];
const transport: _nve.DirectByteTransport = {
  callSync(serviceId, methodId, req) {
    recordedReqLens.push(req.byteLength);
    let resp: Uint8Array;
    if (serviceId === NVE_MOD_SYSTEM_THEME_SERVICE_ID) resp = themeDisp.dispatchSync(methodId, req);
    else if (serviceId === NVE_MOD_CLIPBOARD_SERVICE_ID) resp = clipDisp.dispatchSync(methodId, req);
    else throw new _nve.DirectError(_nve.ModStatus.Unsupported, 'unknown service');
    recordedRespLens.push(resp.byteLength);
    return resp;
  },
  async callAsync(serviceId, methodId, req) {
    if (serviceId === NVE_MOD_FILE_DIALOG_SERVICE_ID) return dialogDisp.dispatchAsync(methodId, req);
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
assert(recordedReqLens.at(-1) === 5, 'writeText("hello") must be raw 5 bytes (zero 4B len prefix)');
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

// 3. Retained DirectEventBus replay + wire codec roundtrip.
const bus = new _nve.DirectEventBus();
const w = new _nve.WireWriter();
encodeThemeSnapshotWire(w, currentSnap);
assert(w.size === 12, 'ThemeSnapshot wire size is 12 bytes');
publishSystemThemeOnThemeChanged(bus, { snapshot: currentSnap });
let replayed = 0;
const unsub = bus.subscribe((svc, evId, retained, payload) => {
  if (svc === NVE_MOD_SYSTEM_THEME_SERVICE_ID && evId === NVE_MOD_SYSTEM_THEME_EVENT_ON_THEME_CHANGED) {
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
fn ts_direct_ffi_passes_strict_erasable_tsc_and_runs_on_node() {
    if !common::require_tool("node") {
        return;
    }
    let dir = temp_test_dir("e2e");
    let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
    let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("parse direct_services");
    let ts_out = generate_hybrid_target(&spec, HybridTarget::TypeScript).expect("generate TS");
    let src = &ts_out.files[0].content;

    for banned in ["export enum ", "constructor(private ", "JSON.parse", "JSON.stringify"] {
        assert!(!src.contains(banned), "generated TS must not contain `{banned}`");
    }
    assert!(src.contains("DirectMathDirectWasmClient"));
    assert!(src.contains("createSystemThemeHostWireDispatcher"));
    assert!(src.contains("createClipboardHostWireDispatcher"));
    assert!(src.contains("createFileDialogHostWireDispatcher"));

    ts_out.write_to_dir(&dir).expect("write generated TS");
    std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
    let driver = dir.join("direct_e2e.ts");
    std::fs::write(&driver, TS_DIRECT_DRIVER).unwrap();
    let tsconfig = dir.join("tsconfig.json");
    std::fs::write(&tsconfig, common::ts::STRICT_TSCONFIG).unwrap();

    common::ts::run_tsc_no_emit(&tsconfig);
    let stdout = common::ts::run_node(&hook, &driver);
    assert!(stdout.contains("DIRECT_TS_E2E_OK"), "unexpected stdout:\n{stdout}");

    let _ = std::fs::remove_dir_all(&dir);
}
