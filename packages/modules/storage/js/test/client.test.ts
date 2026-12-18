import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  StorageBatch,
  StorageClient,
  StorageMethods,
  type StorageDirectWasmExports,
} from '../index.ts';

class MemoryStorageTransport implements NvServiceTransport {
  private readonly namespaces = new Map<string, Map<string, Uint8Array>>();
  calls = 0;

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== StorageClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    this.calls += 1;
    const r = new _nv.WireReader(request);
    const ns = r.readStr();
    const key = r.readBytes();
    if (!ns || ns.includes('..') || key.length === 0) {
      throw new _nv.DirectError(_nv.ModStatus.InvalidArg, 'invalid arg');
    }
    const keyHex = Array.from(key, (b) => b.toString(16).padStart(2, '0')).join('');
    switch (methodId) {
      case StorageMethods.get: {
        r.requireEnd();
        const found = this.namespaces.get(ns)?.get(keyHex);
        if (!found) return new Uint8Array([0]);
        const out = new Uint8Array(1 + found.length);
        out[0] = 1;
        out.set(found, 1);
        return out;
      }
      case StorageMethods.put: {
        const val = r.readBytes();
        r.requireEnd();
        let map = this.namespaces.get(ns);
        if (!map) {
          map = new Map<string, Uint8Array>();
          this.namespaces.set(ns, map);
        }
        map.set(keyHex, val.slice());
        return new Uint8Array(0);
      }
      case StorageMethods.delete: {
        r.requireEnd();
        const existed = this.namespaces.get(ns)?.delete(keyHex) ?? false;
        const w = new _nv.WireWriter();
        w.putBool(existed);
        return w.toBytes();
      }
      default:
        throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
    }
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

function utf8(s: string): Uint8Array {
  return _nv.encodeUtf8Strict(s);
}

test('StorageClient.fromTransport over mock transport round-trips binary payloads, namespaces, and errors', () => {
  const tx = new MemoryStorageTransport();
  const client = StorageClient.fromTransport(tx);
  const key = utf8('ts:transport:key');
  const val = new Uint8Array([0x00, 0x01, 0x7f, 0x80, 0xfe, 0xff]);

  assert.equal(client.get('app', key), null);
  client.put('app', key, val);
  assert.deepEqual(client.get('app', key), val);
  assert.equal(client.get('other', key), null);
  assert.equal(client.delete('app', key), true);
  assert.equal(client.delete('app', key), false);

  assert.throws(
    () => client.put('app', new Uint8Array(0), val),
    (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg,
  );
  assert.ok(tx.calls >= 6);
});

test('StorageClient.fromWasm executes live Rust DirectStorageEngine + StorageBatch in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_STORAGE_WASM ||
    resolve(
      here,
      '../../example/cxx/ffi/target/wasm32-unknown-unknown/debug/nv_storage_cxx_example.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(`WASM module not built (${wasmPath}); run cargo build --manifest-path packages/modules/storage/example/cxx/ffi/Cargo.toml --target wasm32-unknown-unknown`);
    return;
  }

  const host = new _nv.DirectWasmHost();
  const wasmBytes = readFileSync(wasmPath);
  const wasmMod = await WebAssembly.compile(wasmBytes);
  const instance = await WebAssembly.instantiate(wasmMod, host.imports());
  const client = StorageClient.fromWasm(
    instance.exports as unknown as StorageDirectWasmExports,
    host,
  );

  try {
    const key = utf8('wasm_key');
    const binary = new Uint8Array([0x00, 0xde, 0xad, 0xbe, 0xef, 0x42]);

    assert.equal(client.get('prefs', key), null);
    client.put('prefs', key, binary);
    assert.deepEqual(client.get('prefs', key), binary);
    assert.equal(client.get('other_ns', key), null);

    // Coalesced multi-op StorageBatch with read-your-own-writes and delete.
    const batch = new StorageBatch();
    const kA = utf8('alpha');
    const kB = utf8('beta');
    batch.put('batch_ns', kA, utf8('first'));
    batch.put('batch_ns', kB, utf8('second'));
    const tokReadA = batch.get('batch_ns', kA);
    const tokDelA = batch.delete('batch_ns', kA);
    const tokReadAfter = batch.get('batch_ns', kA);

    const replies = client.submitBatch(batch);
    assert.deepEqual(replies.read(tokReadA), utf8('first'));
    assert.equal(replies.read(tokDelA), true);
    assert.equal(replies.read(tokReadAfter), null);
    assert.deepEqual(client.get('batch_ns', kB), utf8('second'));

    // Validation error from Rust WAL engine propagates InvalidArg.
    assert.throws(
      () => client.put('../escape', key, binary),
      (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg,
    );

    assert.equal(client.delete('prefs', key), true);
    assert.equal(client.delete('prefs', key), false);
    assert.equal(client.get('prefs', key), null);
  } finally {
    client.dispose();
  }
});
