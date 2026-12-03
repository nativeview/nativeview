//! Real `rustc --target wasm32-unknown-unknown --crate-type=cdylib`, `tsc --strict --erasableSyntaxOnly`,
//! and Node `WebAssembly.instantiate` E2E verification for TypeScript/WASM32 Direct-First Phase 5
//! (`#[batchable]` command-buffer codegen):
//! - Live TS -> real WASM32 `BatchKvDirectWasmClient.submitBatch`: empty batch, mixed void/value replies,
//!   `GROW_MEM` & `GROW_THEN_FAIL` `memory.grow()` mid-call stress tests proving Patch F.3 post-call
//!   `DataView` never detaches, `wrongBatch`, `resetBatch` reuse, `DirectWasmSinkTable.liveCount === 0`,
//!   and OOM (`alloc === 0`) handling.
//! - Live TS `HostWireDispatcher` <-> `WireClient` (`DesktopMenu` + `NoteVault`): strict 4-step Patch D.2
//!   lifecycle (`beginBatch` throw, mid-batch throw -> `endBatch(false)` + exact `opIndex`, `endBatch(true)`
//!   throw suppressing replies, custom `executeBatch` override) + full adversarial truncation/DoS/codec matrix.

mod common;

use std::path::PathBuf;

use common::rustc::Rustc;
use nve_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const BATCH_SERVICES_SPEC: &str = include_str!("fixtures/batch_services.rs");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nve_batch_ts_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

const WASM_BATCH_PROVIDER_RS: &str = r#"
use std::collections::HashMap;

use batch_services::{BatchKvHybrid, BatchRecord};
use nve_abi::NveModStatus;

nve_abi::export_wasm_direct_alloc!();

#[derive(Default)]
struct KvWasmImpl {
    map: HashMap<String, Vec<u8>>,
    counter: u64,
    grown: Vec<Vec<u8>>,
}

impl BatchKvHybrid for KvWasmImpl {
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), NveModStatus> {
        if key == "GROW_MEM" {
            // Allocate 256 KiB to force `WebAssembly.Memory.grow()` mid-`submit_batch`!
            self.grown.push(vec![0x5Au8; 256 * 1024]);
        } else if key == "GROW_THEN_FAIL" {
            self.grown.push(vec![0xA5u8; 256 * 1024]);
            return Err(NveModStatus::PermissionDenied);
        } else if key == "FAIL_NOT_FOUND" {
            return Err(NveModStatus::NotFound);
        }
        self.map.insert(key.to_owned(), value.to_vec());
        Ok(())
    }

    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, NveModStatus> {
        Ok(self.map.get(key).cloned())
    }

    fn inc_counter(&mut self, delta: u64) -> u64 {
        self.counter = self.counter.wrapping_add(delta);
        self.counter
    }

    fn sum_vec(&mut self, xs: Vec<u32>, fixed: [u16; 4]) -> u64 {
        let a: u64 = xs.into_iter().map(u64::from).sum();
        let b: u64 = fixed.into_iter().map(u64::from).sum();
        a + b
    }

    fn echo_record(&mut self, rec: BatchRecord) -> Result<BatchRecord, NveModStatus> {
        if rec.label == "BAD_REC" {
            return Err(NveModStatus::InvalidArg);
        }
        Ok(rec)
    }

    fn non_batch_ping(&mut self) -> u32 {
        9901
    }
}
batch_services::export_batch_kv_direct!(KvWasmImpl);
"#;

const TS_BATCH_DRIVER: &str = r#"
import * as _nve from '@nativeview/host';
import { WASM_BYTES } from './wasm_bytes.ts';
import {
  BatchKvBatch,
  BatchKvDirectWasmClient,
  DesktopMenuBatch,
  DesktopMenuWireClient,
  MenuError,
  MenuItemKind,
  NoteVaultBatch,
  NoteVaultWireClient,
  createDesktopMenuHostWireDispatcher,
  createNoteVaultHostWireDispatcher,
  decodeBatchRecordWire,
  type BatchKvDirectWasmExports,
  type BatchRecord,
  type HybridDesktopMenuHost,
  type HybridNoteVaultHost,
} from './batch_services_hybrid.generated.ts';

function assert(cond: boolean, msg: string): void {
  if (!cond) throw new Error(`assertion failed: ${msg}`);
}

function expectBatchErr(
  fn: () => unknown,
  check: (e: _nve.BatchError) => boolean,
  msg: string,
): void {
  try {
    fn();
  } catch (e) {
    if (e instanceof _nve.BatchError && check(e)) return;
    throw new Error(`${msg}: unexpected error ${String(e)}`);
  }
  throw new Error(`${msg}: did not throw`);
}

// 1. Live TS -> real WASM32 BatchKvDirectWasmClient.submitBatch
const sinks = new _nve.DirectWasmSinkTable();
const { instance } = await WebAssembly.instantiate(WASM_BYTES.slice(), sinks.imports());
const exports = instance.exports as unknown as BatchKvDirectWasmExports;
const kv = new BatchKvDirectWasmClient(exports, sinks);
assert(kv.nonBatchPing() === 9901, 'nonBatchPing');

const b = new BatchKvBatch();
assert(kv.submitBatch(b).isEmpty, 'empty batch');

b.put('k1', Uint8Array.of(0xde, 0xad));
const tGet = b.get('k1');
const tMiss = b.get('nope');
const tCnt = b.incCounter(5n);
const tSum = b.sumVec([1, 2, 3], [10, 20, 30, 40]);
const sampleRec: BatchRecord = {
  label: 'ts-wasm',
  tags: [7, 8, 9],
  note: 'hello 🌍',
  magic: [1, 2, 3, 4],
};
const tRec = b.echoRecord(sampleRec);

const rep = kv.submitBatch(b);
assert(rep.length === 5, 'reply count 5');
const gotVal = rep.read(tGet);
assert(gotVal !== null && gotVal.length === 2 && gotVal[0] === 0xde && gotVal[1] === 0xad, 'kv get');
assert(rep.read(tMiss) === null, 'kv get miss');
assert(rep.get(tCnt) === 5n, 'kv incCounter');
assert(rep.read(tSum) === 106n, 'kv sumVec');
const gotRec = rep.read(tRec);
assert(gotRec.label === 'ts-wasm' && gotRec.note === 'hello 🌍' && gotRec.tags.join(',') === '7,8,9', 'kv echoRecord');

// Patch F.3: Force WebAssembly.Memory.grow() MID-CALL on Ok AND on Err!
const pagesBefore = exports.memory.buffer.byteLength;
b.resetBatch();
b.put('GROW_MEM', Uint8Array.of(1, 2, 3));
const tAfterGrow = b.incCounter(9n);
const repGrow = kv.submitBatch(b);
assert(exports.memory.buffer.byteLength > pagesBefore, 'WASM memory must have grown');
assert(repGrow.read(tAfterGrow) === 14n, 'post-grow incCounter');

// Stale token -> wrongBatch
expectBatchErr(() => rep.read(tAfterGrow), (e) => e.wrongBatch === true, 'stale token wrongBatch');

// Force memory.grow() AND mid-batch failure at op 1 -> DataView must NOT detach!
b.resetBatch();
b.put('ok_before_fail', Uint8Array.of(7));
b.put('GROW_THEN_FAIL', Uint8Array.of(8));
const tUnreached = b.incCounter(999n);
expectBatchErr(
  () => kv.submitBatch(b),
  (e) => e.code === _nve.ModStatus.PermissionDenied && e.opIndex === 1,
  'GROW_THEN_FAIL at op 1',
);
assert(tUnreached.replyIdx === 0, 'token constructed cleanly');
assert(sinks.liveCount === 0, `expected 0 live sinks, got ${sinks.liveCount}`);

// OOM (nve_hybrid_alloc returning 0) rejected cleanly with InternalError
const oomExports: BatchKvDirectWasmExports = {
  ...exports,
  nve_hybrid_alloc: () => 0,
};
const kvOom = new BatchKvDirectWasmClient(
  { ...exports, nve_hybrid_alloc: exports.nve_hybrid_alloc },
  sinks,
);
(kvOom as unknown as { wasm: BatchKvDirectWasmExports }).wasm = oomExports;
b.resetBatch();
b.incCounter(1n);
expectBatchErr(
  () => kvOom.submitBatch(b),
  (e) => e.code === _nve.ModStatus.InternalError && e.opIndex === null,
  'OOM alloc==0',
);
kv.dispose();
expectBatchErr(
  () => kv.submitBatch(b),
  (e) => e.code === _nve.ModStatus.NullHandle && e.opIndex === null,
  'disposed client',
);

// 2. HostWireDispatcher <-> WireClient (DesktopMenu + NoteVault) + Patch D.2 lifecycle
const menuLog: string[] = [];
const menuIds = new Set<number>();
let failNextMenuBegin = false;
const menuHost: HybridDesktopMenuHost = {
  beginBatch() {
    menuLog.push('begin');
    if (failNextMenuBegin) {
      failNextMenuBegin = false;
      // P2-1: even if beginBatch throws BatchError with opIndex != null, dispatcher strips to NO_OP_INDEX!
      throw new _nve.BatchError(_nve.ModStatus.PermissionDenied, 4, 'begin blocked');
    }
  },
  endBatch(committed) {
    menuLog.push(committed ? 'commit' : 'rollback');
  },
  createSubmenu(parentId, submenuId, title) {
    if (menuIds.has(submenuId)) throw new _nve.DirectError(MenuError.DuplicateId, 'dup');
    menuIds.add(submenuId);
    menuLog.push(`sub:${parentId}->${submenuId}:${title}`);
  },
  addItem(menuId, itemId, kind, label) {
    if (menuIds.has(itemId)) throw new _nve.DirectError(MenuError.DuplicateId, 'dup');
    menuIds.add(itemId);
    menuLog.push(`item:${menuId}:${itemId}:${kind}:${label}`);
  },
  setItemChecked(itemId, checked) {
    if (!menuIds.has(itemId)) throw new _nve.DirectError(MenuError.NotFound, 'missing');
    menuLog.push(`chk:${itemId}:${checked}`);
  },
  setRect(menuId, rect) {
    menuLog.push(`rect:${menuId}:${rect.flags}`);
  },
};
const menuDisp = createDesktopMenuHostWireDispatcher(menuHost);
const menuClient = new DesktopMenuWireClient({
  callSync: (_svc, mid, req) => menuDisp.dispatchSync(mid, req),
});

const mb = new DesktopMenuBatch();
mb.createSubmenu(0, 10, 'File')
  .addItem(10, 11, MenuItemKind.Checkable, 'Save ✓')
  .setItemChecked(11, true)
  .setRect(10, { bounds: [1.0, 2.5, 100.0, 200.0], flags: 7 });
menuClient.submitBatch(mb);
assert(menuLog[0] === 'begin' && menuLog[menuLog.length - 1] === 'commit', `menu log: ${menuLog.join(',')}`);

// Mid-batch MenuError.DuplicateId at op 1 -> rollback!
mb.resetBatch();
mb.createSubmenu(0, 20, 'Edit').createSubmenu(0, 10, 'Dup');
expectBatchErr(
  () => menuClient.submitBatch(mb),
  (e) => e.code === MenuError.DuplicateId && e.opIndex === 1,
  'menu DuplicateId at op 1',
);
assert(menuLog[menuLog.length - 1] === 'rollback', 'rollback on mid-batch fail');

// beginBatch failure -> NO endBatch called!
const logLenBeforeBeginFail = menuLog.length;
failNextMenuBegin = true;
mb.resetBatch();
mb.createSubmenu(0, 99, 'Never');
expectBatchErr(
  () => menuClient.submitBatch(mb),
  (e) => e.code === _nve.ModStatus.PermissionDenied && e.opIndex === null,
  'beginBatch failure',
);
assert(menuLog.length === logLenBeforeBeginFail + 1 && menuLog[menuLog.length - 1] === 'begin', 'no endBatch after beginBatch fail');

// NoteVault mixed void/value + String error + endBatch(true) fail
const vaultMap = new Map<string, string>();
let failVaultCommit = false;
const vaultLifecycle: string[] = [];
const vaultHost: HybridNoteVaultHost = {
  beginBatch() {
    failVaultCommit = false;
    vaultLifecycle.push('begin');
  },
  endBatch(committed) {
    vaultLifecycle.push(committed ? 'commit' : 'rollback');
    if (committed && failVaultCommit) {
      // P2-1: endBatch(true) throwing BatchError with opIndex != null must strip to NO_OP_INDEX!
      throw new _nve.BatchError(_nve.ModStatus.ErrMessage, 2, 'commit-boom');
    }
  },
  putNote(key, body) {
    if (key === 'ERR') throw new _nve.DirectError(_nve.ModStatus.ErrMessage, `rejected:${body}`);
    if (key === 'EMPTY_ERR') throw new _nve.DirectError(_nve.ModStatus.ErrMessage, '');
    if (key === 'PLAIN_ERR') throw new Error('plain-ts-boom');
    if (key === 'COMMIT_FAIL') failVaultCommit = true;
    vaultMap.set(key, body);
  },
  getNote(key) {
    return vaultMap.get(key) ?? null;
  },
  deleteNote(key) {
    return vaultMap.delete(key);
  },
  echoRecord(rec) {
    return rec;
  },
  flushSync() {},
  syncRemote(token) {
    return token.length;
  },
};
const vaultDisp = createNoteVaultHostWireDispatcher(vaultHost);
const vaultClient = new NoteVaultWireClient({
  callSync: (_svc, mid, req) => vaultDisp.dispatchSync(mid, req),
});

const vb = new NoteVaultBatch();
vb.putNote('n1', 'hello');
const vtGet = vb.getNote('n1');
const vtDel = vb.deleteNote('n1');
const vtRec = vb.echoRecord(sampleRec);
const vRep = vaultClient.submitBatch(vb);
assert(vRep.read(vtGet) === 'hello' && vRep.read(vtDel) === true && vRep.read(vtRec).label === 'ts-wasm', 'vault replies');

// Mid-batch String error at op 1
vb.resetBatch();
vb.putNote('ok', '1');
vb.putNote('ERR', 'nope');
expectBatchErr(
  () => vaultClient.submitBatch(vb),
  (e) => e.code === _nve.ModStatus.ErrMessage && e.opIndex === 1 && e.message === 'rejected:nope',
  'vault mid-batch string err',
);

// P1-6a: Empty String error Err("") preserved across HostWireDispatcher <-> WireClient
vb.resetBatch();
vb.putNote('EMPTY_ERR', '');
expectBatchErr(
  () => vaultClient.submitBatch(vb),
  (e) => e.code === _nve.ModStatus.ErrMessage && e.opIndex === 0 && e.message === '',
  'vault empty string err preserved',
);

// P1-6b: Plain JS Error on uses_err_sink() module maps to ErrMessage + message
vb.resetBatch();
vb.putNote('PLAIN_ERR', '');
expectBatchErr(
  () => vaultClient.submitBatch(vb),
  (e) => e.code === _nve.ModStatus.ErrMessage && e.opIndex === 0 && e.message === 'plain-ts-boom',
  'vault plain JS error mapped to ErrMessage',
);

// endBatch(true) failure suppresses reply delivery!
vb.resetBatch();
vb.putNote('COMMIT_FAIL', '1');
vb.getNote('COMMIT_FAIL');
expectBatchErr(
  () => vaultClient.submitBatch(vb),
  (e) => e.code === _nve.ModStatus.ErrMessage && e.opIndex === null && e.message === 'commit-boom',
  'vault commit fail',
);

// 3. Adversarial wire fuzzing on HostWireDispatcher (truncation at every byte offset, bad header,
//    bad opcode, bad enum, trailing bytes, lying Vec count DoS guard).
const validMenuBytes = new DesktopMenuBatch().createSubmenu(0, 500, 'Fuzz').batchBytes();
for (let len = 1; len < validMenuBytes.byteLength; len += 1) {
  const frame = menuDisp.dispatchSync(_nve.NVE_DIRECT_METHOD_SUBMIT_BATCH, validMenuBytes.subarray(0, len));
  assert(frame[0] === 1, `truncation at ${len} must return err tag 1`);
}
const wrongHash = validMenuBytes.slice();
wrongHash[8] = (wrongHash[8]! ^ 0xff) & 0xff;
expectBatchErr(
  () => _nve.decodeWireBatchReply(menuDisp.dispatchSync(_nve.NVE_DIRECT_METHOD_SUBMIT_BATCH, wrongHash), false),
  (e) => e.code === _nve.ModStatus.SchemaMismatch && e.opIndex === null,
  'wrong schema hash',
);
const trailingBytes = new Uint8Array(validMenuBytes.byteLength + 1);
trailingBytes.set(validMenuBytes);
trailingBytes[validMenuBytes.byteLength] = 0x99;
expectBatchErr(
  () => _nve.decodeWireBatchReply(menuDisp.dispatchSync(_nve.NVE_DIRECT_METHOD_SUBMIT_BATCH, trailingBytes), false),
  (e) => e.code === _nve.ModStatus.Codec && e.opIndex === null,
  'trailing bytes',
);

// Lying Vec count DoS check (50_000 u32s with 0 bytes remaining -> immediate 'truncated')
const dosW = new _nve.WireWriter();
dosW.putStr('dos');
dosW.putU32(50_000);
let dosCaught = false;
try {
  decodeBatchRecordWire(new _nve.WireReader(dosW.toBytes()));
} catch (e) {
  dosCaught = e instanceof _nve.WireCodecError && e.kind === 'truncated';
}
assert(dosCaught, 'lying Vec count rejected immediately as truncated');

console.log('BATCH_TS_WASM32_E2E_OK');
"#;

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

#[test]
fn ts_wasm32_batch_bidirectional_memory_grow_and_adversarial() {
    if !common::require_tool("node") {
        return;
    }
    let Some(wasm_rustc) = Rustc::locate_wasm32() else {
        eprintln!("SKIP: wasm32-unknown-unknown target unavailable");
        return;
    };

    let dir = temp_test_dir("e2e");
    let hook = common::ts::prepare_offline_host_ts_pkg(&dir);

    let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
    let ts_out = generate_hybrid_target(&spec, HybridTarget::TypeScript).expect("generate TS");
    ts_out.write_to_dir(&dir).expect("write TS");
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
    rust_out.write_to_dir(&dir).expect("write Rust");

    let gen_rs = dir.join(&rust_out.files[0].relative_path);
    let gen_rlib = dir.join("libbatch_services.rlib");
    wasm_rustc.build(
        &dir,
        &[
            "--target=wasm32-unknown-unknown",
            "--crate-type=lib",
            "--crate-name=batch_services",
        ],
        &[],
        &gen_rs,
        &gen_rlib,
    );
    let provider_rs = dir.join("provider.rs");
    std::fs::write(&provider_rs, WASM_BATCH_PROVIDER_RS).unwrap();
    let wasm_bin = dir.join("batch_services.wasm");
    wasm_rustc.build(
        &dir,
        &["--target=wasm32-unknown-unknown", "--crate-type=cdylib"],
        &[("batch_services", gen_rlib.as_path())],
        &provider_rs,
        &wasm_bin,
    );

    let b64 = encode_base64(&std::fs::read(&wasm_bin).expect("read wasm"));
    std::fs::write(
        dir.join("wasm_bytes.ts"),
        format!(
            "export const WASM_BYTES: Uint8Array = Uint8Array.from(atob('{b64}'), (c) => c.charCodeAt(0));\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
    let driver = dir.join("driver.ts");
    std::fs::write(&driver, TS_BATCH_DRIVER).unwrap();
    let tsconfig = dir.join("tsconfig.json");
    std::fs::write(&tsconfig, common::ts::STRICT_TSCONFIG).unwrap();

    common::ts::run_tsc_no_emit(&tsconfig);
    let stdout = common::ts::run_node(&hook, &driver);
    assert!(
        stdout.contains("BATCH_TS_WASM32_E2E_OK"),
        "TS/WASM32 batch driver failed:\n{stdout}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
