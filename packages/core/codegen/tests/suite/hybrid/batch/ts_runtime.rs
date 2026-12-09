//! Real `rustc --target wasm32-unknown-unknown --crate-type=cdylib`, `tsc --strict --erasableSyntaxOnly`,
//! and Node `WebAssembly.instantiate` E2E verification for TypeScript/WASM32 Direct-First Phase 5
//! (`#[batchable]` command-buffer codegen):
//! - Live TS -> real WASM32 `BatchKvDirectWasmClient.submitBatch`: empty batch, mixed void/value replies,
//!   `GROW_MEM` & `GROW_THEN_FAIL` `memory.grow()` mid-call stress tests proving Patch F.3 post-call
//!   `DataView` never detaches, `wrongBatch`, `resetBatch` reuse, `DirectWasmHost.liveCount === 0`,
//!   and OOM (`alloc === 0`) handling.

use crate::common;

use std::path::PathBuf;

use crate::common::rustc::Rustc;
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const BATCH_SERVICES_SPEC: &str = include_str!("../../../fixtures/batch_services.rs");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_batch_ts_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

const WASM_BATCH_PROVIDER_RS: &str = r#"
use std::collections::HashMap;

use batch_services::{BatchKvHybrid, BatchRecord};
use nativeview_abi::NvModStatus;

nativeview_abi::export_wasm_direct_alloc!();

#[derive(Default)]
struct KvWasmImpl {
    map: HashMap<String, Vec<u8>>,
    counter: u64,
    grown: Vec<Vec<u8>>,
}

impl BatchKvHybrid for KvWasmImpl {
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), NvModStatus> {
        if key == "GROW_MEM" {
            // Allocate 256 KiB to force `WebAssembly.Memory.grow()` mid-`submit_batch`!
            self.grown.push(vec![0x5Au8; 256 * 1024]);
        } else if key == "GROW_THEN_FAIL" {
            self.grown.push(vec![0xA5u8; 256 * 1024]);
            return Err(NvModStatus::PermissionDenied);
        } else if key == "FAIL_NOT_FOUND" {
            return Err(NvModStatus::NotFound);
        }
        self.map.insert(key.to_owned(), value.to_vec());
        Ok(())
    }

    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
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

    fn echo_record(&mut self, rec: BatchRecord) -> Result<BatchRecord, NvModStatus> {
        if rec.label == "BAD_REC" {
            return Err(NvModStatus::InvalidArg);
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
import * as _nv from '@nativeview/host';
import { WASM_BYTES } from './wasm_bytes.ts';
import {
  BatchKvBatch,
  BatchKvDirectWasmClient,
  type BatchKvDirectWasmExports,
  type BatchRecord,
} from './batch_services_hybrid.generated.ts';

function assert(cond: boolean, msg: string): void {
  if (!cond) throw new Error(`assertion failed: ${msg}`);
}

function expectBatchErr(
  fn: () => unknown,
  check: (e: _nv.BatchError) => boolean,
  msg: string,
): void {
  try {
    fn();
  } catch (e) {
    if (e instanceof _nv.BatchError && check(e)) return;
    throw new Error(`${msg}: unexpected error ${String(e)}`);
  }
  throw new Error(`${msg}: did not throw`);
}

// 1. Live TS -> real WASM32 BatchKvDirectWasmClient.submitBatch
const sinks = new _nv.DirectWasmHost();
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
  (e) => e.code === _nv.ModStatus.PermissionDenied && e.opIndex === 1,
  'GROW_THEN_FAIL at op 1',
);
assert(tUnreached.replyIdx === 0, 'token constructed cleanly');
assert(sinks.liveCount === 0, `expected 0 live sinks, got ${sinks.liveCount}`);

// OOM (nv_hybrid_alloc returning 0) rejected cleanly with InternalError
const oomExports: BatchKvDirectWasmExports = {
  ...exports,
  nv_hybrid_alloc: () => 0,
};
const kvOom = new BatchKvDirectWasmClient(oomExports, new _nv.DirectWasmHost());
b.resetBatch();
b.incCounter(1n);
let oomCaught = false;
try { kvOom.submitBatch(b); } catch (e) { oomCaught = e instanceof _nv.DirectError && e.code === _nv.ModStatus.InternalError; }
assert(oomCaught, 'OOM alloc==0 must throw DirectError(InternalError)');
kv.dispose();
expectBatchErr(
  () => kv.submitBatch(b),
  (e) => e.code === _nv.ModStatus.NullHandle && e.opIndex === null,
  'disposed client',
);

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
