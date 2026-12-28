//! Real TypeScript (`tsc --noEmit --strict --erasableSyntaxOnly` + live `wasm32-unknown-unknown`
//! Rust WASM module running on Node) runtime test exercising EXT-2, EXT-3, EXT-4, and EXT-5.

use crate::common;
use crate::common::rustc::Rustc;
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

use super::{PHASE5_EXT_SPEC, temp_test_dir};

const WASM_RUST_PROVIDER_SRC: &str = r#"
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::NvModStatus;
use phase5_ext::{
    AstNode, DocHandle, Phase5ExtHybrid, push_phase5_ext_on_doc_updated,
    push_phase5_ext_on_last_status,
};

nativeview_abi::export_wasm_direct_alloc!();

static LAST_CANCELLED: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn nv_test_phase5_last_cancelled() -> u64 {
    LAST_CANCELLED.load(Ordering::SeqCst)
}

struct DocEntry {
    title: String,
    root: AstNode,
    revision: u32,
}

pub struct WasmPhase5Service {
    next_id: u64,
    docs: HashMap<u64, DocEntry>,
}

impl Default for WasmPhase5Service {
    fn default() -> Self {
        Self {
            next_id: 1,
            docs: HashMap::new(),
        }
    }
}

fn summarize_ast(node: &AstNode) -> String {
    match node {
        AstNode::Empty => "empty".to_owned(),
        AstNode::Text(s) => format!("text({s})"),
        AstNode::Span(a, b) => format!("span({a},{b})"),
        AstNode::Paragraph { id, children } => {
            let inner: Vec<String> = children.iter().map(summarize_ast).collect();
            format!("p#{id}[{}]", inner.join(","))
        }
        AstNode::Link { href, body } => format!("link({href}=>{})", summarize_ast(body)),
    }
}

impl Phase5ExtHybrid for WasmPhase5Service {
    fn open_doc(&mut self, title: &str, root: AstNode) -> Result<DocHandle, NvModStatus> {
        if title.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.docs.insert(
            id,
            DocEntry {
                title: title.to_owned(),
                root,
                revision: 1,
            },
        );
        Ok(DocHandle(id))
    }

    fn read_doc(&mut self, doc: DocHandle) -> Result<AstNode, NvModStatus> {
        self.docs
            .get(&doc.raw())
            .map(|e| e.root.clone())
            .ok_or(NvModStatus::NullHandle)
    }

    fn update_doc(&mut self, doc: DocHandle, root: AstNode) -> Result<u32, NvModStatus> {
        let Some(entry) = self.docs.get_mut(&doc.raw()) else {
            return Err(NvModStatus::NullHandle);
        };
        entry.root = root.clone();
        entry.revision += 1;
        let rev = entry.revision;
        let _ = push_phase5_ext_on_doc_updated(doc.raw(), rev, root);
        let _ = push_phase5_ext_on_last_status(&format!("doc:{}:rev:{rev}", doc.raw()));
        Ok(rev)
    }

    fn summarize_async(
        &mut self,
        _request_id: u64,
        doc: DocHandle,
        delay_ms: u32,
        done: impl FnOnce(Result<String, NvModStatus>) + Send + 'static,
    ) {
        if delay_ms == 9999 {
            std::mem::forget(done);
            return;
        }
        match self.docs.get(&doc.raw()) {
            Some(e) => done(Ok(format!("{}:r{}:{}", e.title, e.revision, summarize_ast(&e.root)))),
            None => done(Err(NvModStatus::NullHandle)),
        }
    }

    fn summarize_async_cancel(&mut self, request_id: u64) {
        LAST_CANCELLED.store(request_id, Ordering::SeqCst);
    }

    fn close_doc(&mut self, doc: DocHandle) -> Result<(), NvModStatus> {
        if self.docs.remove(&doc.raw()).is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn live_handle_count(&mut self) -> u32 {
        self.docs.len() as u32
    }
}

phase5_ext::export_phase5_ext_direct!(WasmPhase5Service);
"#;

const TS_DRIVER_SRC: &str = r#"
import * as _nv from '@nativeview/host';
import {
  Phase5ExtClient,
  decodeAstNodeWire,
  type AstNode,
  type Phase5ExtDirectWasmExports,
  type Phase5ExtOnDocUpdatedEvent,
  type Phase5ExtOnLastStatusEvent,
} from './phase5_ext_hybrid.generated.ts';

function assert(cond: unknown, msg: string): asserts cond {
  if (!cond) throw new Error(`FAIL: ${msg}`);
}

function deepEqual(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

async function main(): Promise<void> {
  const fsMod = (await import('node:fs' as string)) as {
    readFileSync(path: string): Uint8Array;
  };
  const wasmBytes = fsMod.readFileSync(new URL('./phase5_ext.wasm', import.meta.url).pathname);
  const host = new _nv.DirectWasmHost();
  const { instance } = await WebAssembly.instantiate(wasmBytes.slice(), host.imports());
  const exports = instance.exports as unknown as Phase5ExtDirectWasmExports & {
    nv_test_phase5_last_cancelled(): bigint;
  };
  const client = Phase5ExtClient.fromWasm(exports, host);

  // 1. EXT-5: Nested + recursive discriminated union (all 5 variants).
  const root: AstNode = {
    tag: 'Paragraph',
    id: 7,
    children: [
      { tag: 'Empty' },
      { tag: 'Text', value: 'ts-hello' },
      { tag: 'Span', v0: 10, v1: 20 },
      {
        tag: 'Link',
        href: 'https://nativeview.org',
        body: { tag: 'Link', href: 'inner', body: { tag: 'Text', value: 'leaf' } },
      },
    ],
  };

  // 2. EXT-3: Subscribe to push events via AsyncIterable BEFORE mutating.
  const updController = new AbortController();
  const statusController = new AbortController();
  const receivedUpdates: Phase5ExtOnDocUpdatedEvent[] = [];
  const receivedStatuses: Phase5ExtOnLastStatusEvent[] = [];

  const p1 = (async () => {
    for await (const ev of client.docUpdated(updController.signal)) {
      receivedUpdates.push(ev);
      updController.abort();
      break;
    }
  })();
  const p2 = (async () => {
    for await (const ev of client.lastStatus(statusController.signal)) {
      receivedStatuses.push(ev);
      statusController.abort();
      break;
    }
  })();
  await Promise.resolve();

  // 3. EXT-4 + EXT-5 + EXT-3 + EXT-2 full lifecycle.
  const doc = client.openDoc('ts-doc', root);
  assert(client.liveHandleCount() === 1, '1 live handle');
  const readBack = client.readDoc(doc);
  assert(deepEqual(readBack, root), 'recursive AstNode round-trip');

  const nextAst: AstNode = { tag: 'Span', v0: 3, v1: 9 };
  const rev = client.updateDoc(doc, nextAst);
  assert(rev === 2, 'revision 2');
  await Promise.all([p1, p2]);
  assert(receivedUpdates.length === 1 && receivedUpdates[0]?.revision === 2, 'EXT-3 onDocUpdated received');
  assert(deepEqual(receivedUpdates[0]?.node, nextAst), 'EXT-3 AstNode event payload matched');
  assert(receivedStatuses[0]?.status === 'doc:1:rev:2', 'EXT-3 retained onLastStatus received');

  // EXT-2: async summarizeAsync over live WASM + cancellation.
  const summary = await client.summarizeAsync(doc, 0);
  assert(summary === 'ts-doc:r2:span(3,9)', `EXT-2 async summarize matched: ${summary}`);

  const abortCtrl = new AbortController();
  const pending = client.summarizeAsync(doc, 9999, { signal: abortCtrl.signal });
  abortCtrl.abort();
  let cancelled = false;
  try {
    await pending;
  } catch (e: unknown) {
    cancelled = e instanceof _nv.DirectError && e.code === _nv.ModStatus.Cancelled;
  }
  assert(cancelled && exports.nv_test_phase5_last_cancelled() !== 0n, 'EXT-2 async cancel reached Rust WASM');

  // EXT-4: explicit close() -> double-close + use-after-close throw NullHandle.
  doc.close();
  assert(client.liveHandleCount() === 0, '0 live handles after close()');

  let doubleClosed = false;
  try {
    doc.close();
  } catch (e: unknown) {
    doubleClosed = e instanceof _nv.DirectError && e.code === _nv.ModStatus.NullHandle;
  }
  assert(doubleClosed, 'double close throws NullHandle');

  let useAfterClosed = false;
  try {
    client.readDoc(doc);
  } catch (e: unknown) {
    useAfterClosed = e instanceof _nv.DirectError && e.code === _nv.ModStatus.NullHandle;
  }
  assert(useAfterClosed, 'use-after-close throws NullHandle');

  // EXT-4: Symbol.dispose closes handle automatically and is idempotent on already-closed handle.
  const disposeSym =
    (Symbol as { readonly dispose?: symbol }).dispose ?? Symbol.for('Symbol.dispose');
  const doc2 = client.openDoc('dispose-doc', { tag: 'Empty' });
  assert(client.liveHandleCount() === 1, '1 live handle before Symbol.dispose');
  (doc2 as unknown as Record<symbol, () => void>)[disposeSym]!();
  assert(client.liveHandleCount() === 0, 'Symbol.dispose auto-closed handle in Rust WASM');

  // EXT-4: explicit client.closeDoc(h) + double close.
  const doc3 = client.openDoc('explicit', { tag: 'Empty' });
  client.closeDoc(doc3);
  let doubleClientClose = false;
  try {
    client.closeDoc(doc3);
  } catch (e: unknown) {
    doubleClientClose = e instanceof _nv.DirectError && e.code === _nv.ModStatus.NullHandle;
  }
  assert(doubleClientClose, 'double client.closeDoc throws NullHandle');

  // 4. Malformed-wire rejection (unknown tag, truncated, trailing bytes, depth > 64).
  function expectMalformed(name: string, fn: () => void): void {
    let threw = false;
    try {
      fn();
    } catch {
      threw = true;
    }
    assert(threw, `malformed wire not rejected: ${name}`);
  }
  expectMalformed('unknown tag', () => decodeAstNodeWire(new _nv.WireReader(new Uint8Array([0xff]))));
  expectMalformed('truncated Text', () => decodeAstNodeWire(new _nv.WireReader(new Uint8Array([1]))));
  expectMalformed('trailing bytes', () => {
    const r = new _nv.WireReader(new Uint8Array([0, 0xaa]));
    decodeAstNodeWire(r);
    r.requireEnd();
  });
  expectMalformed('depth > 64', () => {
    const w = new _nv.WireWriter();
    for (let i = 0; i < 80; i += 1) {
      w.putU8(4);
      w.putStr('x');
    }
    w.putU8(0);
    decodeAstNodeWire(new _nv.WireReader(w.toBytes()));
  });

  client.dispose();
  assert(host.liveCount === 0, 'zero leaked WASM async handles');
  console.log('PHASE5_EXT_TS_OK');
}

main().catch((err) => {
  console.error(err);
  throw err;
});
"#;

#[test]
fn ts_wasm_ext2_ext3_ext4_ext5_real_runtime() {
    let Some(rustc_wasm) = Rustc::locate_wasm32() else {
        nativeview_test_support::skip("wasm32", "wasm32-unknown-unknown target not installed");
        return;
    };
    if !common::require_tool("node") {
        return;
    }
    let dir = temp_test_dir("ts");
    let spec = parse_hybrid_rust_spec(PHASE5_EXT_SPEC).expect("parse phase5_ext");
    generate_hybrid_target(&spec, HybridTarget::TypeScript)
        .expect("generate TS")
        .write_to_dir(&dir)
        .expect("write TS");

    let rlib = rustc_wasm.build_hybrid_spec_lib_with_args(
        &dir,
        "phase5_ext",
        PHASE5_EXT_SPEC,
        &["--target=wasm32-unknown-unknown"],
        "",
    );
    let provider_rs = dir.join("provider.rs");
    std::fs::write(&provider_rs, WASM_RUST_PROVIDER_SRC).expect("write provider");
    let wasm = dir.join("phase5_ext.wasm");
    rustc_wasm.build(
        &dir,
        &["--crate-type=cdylib", "--target=wasm32-unknown-unknown"],
        &[("phase5_ext", rlib.as_path())],
        &provider_rs,
        &wasm,
    );

    let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
    let driver_ts = dir.join("driver.ts");
    std::fs::write(&driver_ts, TS_DRIVER_SRC).expect("write driver.ts");
    let tsconfig = dir.join("tsconfig.json");
    std::fs::write(&tsconfig, common::ts::STRICT_TSCONFIG).expect("write tsconfig.json");

    common::ts::run_tsc_no_emit(&tsconfig);
    let stdout = common::ts::run_node(&hook, &driver_ts);
    assert!(
        stdout.contains("PHASE5_EXT_TS_OK"),
        "TS WASM phase5_ext missing marker:\n{stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
